//! What a watcher keeps of the messages it sees: the last few per topic, for a bounded number
//! of topics, each payload cut to a size. Memory stays flat however busy the broker is.

use std::collections::{HashMap, VecDeque};

use serde::Serialize;

use crate::topic;

/// How much a [`Store`] keeps.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Messages kept per topic (the newest).
    pub per_topic: usize,
    /// Topics kept; past this the one seen longest ago goes.
    pub max_topics: usize,
    /// Bytes of each payload kept.
    pub max_payload: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_topic: 20,
            max_topics: 2_000,
            max_payload: 64 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
struct Message {
    at_ms: u64,
    payload: Vec<u8>,
    size: usize,
    retained: bool,
    qos: u8,
}

#[derive(Clone, Debug, Default)]
struct Entry {
    count: u64,
    first_ms: u64,
    last_ms: u64,
    messages: VecDeque<Message>,
}

/// Messages by topic, capped by [`Limits`].
#[derive(Debug)]
pub struct Store {
    limits: Limits,
    topics: HashMap<String, Entry>,
    total: u64,
    dropped_topics: u64,
}

/// What to put in a [`Snapshot`].
#[derive(Clone, Debug)]
pub struct Query {
    /// Only topics with a message at or after this time (Unix ms).
    pub since_ms: Option<u64>,
    /// Only topics matching this MQTT filter (`+`, `#`).
    pub filter: Option<String>,
    /// Only topics containing this text (any case).
    pub contains: Option<String>,
    /// Characters of each payload shown.
    pub payload_cap: usize,
    /// Messages shown per topic, newest first.
    pub history: usize,
    /// Topics shown at most (the most recently seen).
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            since_ms: None,
            filter: None,
            contains: None,
            payload_cap: 4_096,
            history: 1,
            limit: 2_000,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MessageView {
    pub at_ms: u64,
    /// The payload's size as sent.
    pub size: usize,
    /// Cut to the store's or the query's cap.
    pub truncated: bool,
    pub retained: bool,
    pub qos: u8,
    /// The payload as UTF-8 text, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Pretty-printed, when the whole payload is JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json: Option<String>,
    /// The first bytes in hex, when it isn't text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hex: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TopicView {
    pub topic: String,
    pub count: u64,
    pub first_at_ms: u64,
    pub last_at_ms: u64,
    /// Newest first.
    pub messages: Vec<MessageView>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Snapshot {
    pub topics: Vec<TopicView>,
    /// Topics the store holds, before the query's filters.
    pub topics_seen: usize,
    /// Messages seen since the store was made.
    pub messages_seen: u64,
    /// Topics forgotten to stay under the topic cap.
    pub dropped_topics: u64,
}

impl Store {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            topics: HashMap::new(),
            total: 0,
            dropped_topics: 0,
        }
    }

    pub fn push(&mut self, topic: &str, payload: &[u8], retained: bool, qos: u8, at_ms: u64) {
        self.total += 1;
        if !self.topics.contains_key(topic) && self.topics.len() >= self.limits.max_topics.max(1) {
            if let Some(oldest) = self.topics.iter().min_by_key(|(_, e)| e.last_ms).map(|(k, _)| k.clone()) {
                self.topics.remove(&oldest);
                self.dropped_topics += 1;
            }
        }
        let e = self.topics.entry(topic.to_string()).or_default();
        if e.count == 0 {
            e.first_ms = at_ms;
        }
        e.count += 1;
        e.last_ms = e.last_ms.max(at_ms);
        let keep = payload.len().min(self.limits.max_payload);
        e.messages.push_front(Message {
            at_ms,
            payload: payload[..keep].to_vec(),
            size: payload.len(),
            retained,
            qos,
        });
        e.messages.truncate(self.limits.per_topic.max(1));
    }

    pub fn clear(&mut self) {
        self.topics.clear();
        self.total = 0;
        self.dropped_topics = 0;
    }

    pub fn snapshot(&self, q: &Query) -> Snapshot {
        let needle = q.contains.as_deref().map(str::to_lowercase).filter(|n| !n.is_empty());
        let mut picked: Vec<(&String, &Entry)> = self
            .topics
            .iter()
            .filter(|(_, e)| q.since_ms.is_none_or(|s| e.last_ms >= s))
            .filter(|(t, _)| q.filter.as_deref().is_none_or(|f| topic::matches(f, t)))
            .filter(|(t, _)| needle.as_deref().is_none_or(|n| t.to_lowercase().contains(n)))
            .collect();
        picked.sort_by(|a, b| b.1.last_ms.cmp(&a.1.last_ms).then_with(|| a.0.cmp(b.0)));
        picked.truncate(q.limit);
        let mut topics: Vec<TopicView> = picked
            .into_iter()
            .map(|(t, e)| TopicView {
                topic: t.clone(),
                count: e.count,
                first_at_ms: e.first_ms,
                last_at_ms: e.last_ms,
                messages: e
                    .messages
                    .iter()
                    .filter(|m| q.since_ms.is_none_or(|s| m.at_ms >= s))
                    .take(q.history.max(1))
                    .map(|m| view(m, q.payload_cap))
                    .collect(),
            })
            .collect();
        topics.sort_by(|a, b| a.topic.cmp(&b.topic));
        Snapshot {
            topics,
            topics_seen: self.topics.len(),
            messages_seen: self.total,
            dropped_topics: self.dropped_topics,
        }
    }
}

fn view(m: &Message, cap: usize) -> MessageView {
    let cut = m.payload.len() < m.size;
    let mut v = MessageView {
        at_ms: m.at_ms,
        size: m.size,
        truncated: cut,
        retained: m.retained,
        qos: m.qos,
        text: None,
        json: None,
        hex: None,
    };
    match std::str::from_utf8(&m.payload) {
        Ok(s) => {
            if !cut && let Ok(j) = serde_json::from_str::<serde_json::Value>(s) {
                if j.is_object() || j.is_array() {
                    let pretty = serde_json::to_string_pretty(&j).unwrap_or_default();
                    let (p, c) = clip(&pretty, cap);
                    v.json = Some(p);
                    v.truncated |= c;
                }
            }
            let (t, c) = clip(s, cap);
            v.text = Some(t);
            v.truncated |= c;
        }
        Err(_) => {
            let n = m.payload.len().min(cap / 2).min(256);
            v.hex = Some(m.payload[..n].iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
            v.truncated |= n < m.size;
        }
    }
    v
}

/// At most `cap` characters, cut on a character boundary; whether it was cut.
fn clip(s: &str, cap: usize) -> (String, bool) {
    match s.char_indices().nth(cap) {
        Some((i, _)) => (s[..i].to_string(), true),
        None => (s.to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Store {
        Store::new(Limits {
            per_topic: 3,
            max_topics: 2,
            max_payload: 8,
        })
    }

    #[test]
    fn keeps_the_newest_per_topic() {
        let mut s = small();
        for i in 0..5u64 {
            s.push("a", format!("{i}").as_bytes(), false, 0, 100 + i);
        }
        let snap = s.snapshot(&Query {
            history: 10,
            ..Default::default()
        });
        let t = &snap.topics[0];
        assert_eq!(t.count, 5);
        assert_eq!(t.messages.len(), 3);
        assert_eq!(t.messages[0].text.as_deref(), Some("4"));
        assert_eq!(t.first_at_ms, 100);
        assert_eq!(t.last_at_ms, 104);
        assert_eq!(snap.messages_seen, 5);
    }

    #[test]
    fn forgets_the_topic_seen_longest_ago() {
        let mut s = small();
        s.push("old", b"1", false, 0, 1);
        s.push("mid", b"1", false, 0, 2);
        s.push("old", b"2", false, 0, 3);
        s.push("new", b"1", false, 0, 4);
        let snap = s.snapshot(&Query::default());
        let names: Vec<&str> = snap.topics.iter().map(|t| t.topic.as_str()).collect();
        assert_eq!(names, ["new", "old"]);
        assert_eq!(snap.dropped_topics, 1);
    }

    #[test]
    fn payloads_are_capped_and_json_is_pretty() {
        let mut s = Store::new(Limits::default());
        s.push("j", br#"{"a":1,"b":[true]}"#, true, 1, 5);
        s.push("big", &[b'x'; 100], false, 0, 5);
        s.push("bin", &[0xff, 0x00, 0x10], false, 0, 5);
        let snap = s.snapshot(&Query {
            payload_cap: 10,
            ..Default::default()
        });
        let by = |n: &str| snap.topics.iter().find(|t| t.topic == n).unwrap().messages[0].clone();
        let jm = by("j");
        assert!(jm.retained);
        assert!(jm.json.as_deref().unwrap().starts_with("{\n"));
        let big = by("big");
        assert_eq!(big.text.as_deref().unwrap().len(), 10);
        assert!(big.truncated);
        assert_eq!(big.size, 100);
        assert_eq!(by("bin").hex.as_deref(), Some("ff 00 10"));
        // Kept bytes are capped by the store too.
        let mut t = small();
        t.push("x", b"0123456789", false, 0, 1);
        let m = &t.snapshot(&Query::default()).topics[0].messages[0];
        assert_eq!((m.text.as_deref(), m.size, m.truncated), (Some("01234567"), 10, true));
    }

    #[test]
    fn queries_filter_by_time_filter_and_text() {
        let mut s = Store::new(Limits::default());
        s.push("home/kitchen/light", b"on", false, 0, 10);
        s.push("home/den/light", b"off", false, 0, 20);
        s.push("sys/uptime", b"5", false, 0, 30);
        let names = |q: Query| s.snapshot(&q).topics.into_iter().map(|t| t.topic).collect::<Vec<_>>();
        assert_eq!(
            names(Query {
                since_ms: Some(20),
                ..Default::default()
            }),
            ["home/den/light", "sys/uptime"]
        );
        assert_eq!(
            names(Query {
                filter: Some("home/+/light".into()),
                ..Default::default()
            }),
            ["home/den/light", "home/kitchen/light"]
        );
        assert_eq!(
            names(Query {
                contains: Some("KITCHEN".into()),
                ..Default::default()
            }),
            ["home/kitchen/light"]
        );
        assert_eq!(
            names(Query {
                limit: 1,
                ..Default::default()
            }),
            ["sys/uptime"]
        );
    }

    #[test]
    fn clip_respects_characters() {
        assert_eq!(clip("héllo", 2), ("hé".to_string(), true));
        assert_eq!(clip("hi", 5), ("hi".to_string(), false));
    }
}
