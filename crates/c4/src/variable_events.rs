//! Watching variables change (what Composer's Variables view updates live).
//!
//! Director pushes every change as an `OnVariableChanged` event once events are enabled, so
//! this keeps the last few per device in a ring buffer for as long as a connection lives. It
//! answers "what changed, in what order" after a command; a variable's current value is a
//! `GetVariablesByDevice` read. It sends nothing.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

/// Variable changes, per device, oldest first.
#[derive(Clone, Default)]
pub struct VariableLog {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    seq: u64,
    changes: BTreeMap<u32, VecDeque<VariableChange>>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct VariableChange {
    /// Counts changes seen since openComposer connected; orders changes across devices.
    pub seq: u64,
    pub device: u32,
    pub variable: u32,
    pub value: String,
    /// When openComposer received it, to time it against a command.
    #[serde(skip)]
    pub at: std::time::Instant,
}

const KEEP_PER_DEVICE: usize = 500;

impl VariableLog {
    pub fn push(&self, device: u32, variable: u32, value: String) {
        let mut g = self.inner.lock().unwrap();
        g.seq += 1;
        let seq = g.seq;
        let q = g.changes.entry(device).or_default();
        q.push_back(VariableChange { seq, device, variable, value, at: std::time::Instant::now() });
        while q.len() > KEEP_PER_DEVICE {
            q.pop_front();
        }
    }

    /// The sequence number of the newest change seen so far (0 if none).
    pub fn mark(&self) -> u64 {
        self.inner.lock().unwrap().seq
    }

    /// Changes of the given devices (every device when empty), in the order they happened.
    pub fn changes(&self, devices: &[u32]) -> Vec<VariableChange> {
        self.snapshot(devices).0
    }

    /// [`Self::changes`] and the newest `seq` seen, read together so a caller that resumes
    /// after that `seq` misses nothing that arrived between the two.
    pub fn snapshot(&self, devices: &[u32]) -> (Vec<VariableChange>, u64) {
        let g = self.inner.lock().unwrap();
        let mut out: Vec<VariableChange> = g
            .changes
            .iter()
            .filter(|(d, _)| devices.is_empty() || devices.contains(d))
            .flat_map(|(_, q)| q.iter().cloned())
            .collect();
        out.sort_by_key(|c| c.seq);
        (out, g.seq)
    }
}

/// `(device, variable, value)` from an `OnVariableChanged` event; `None` for any other.
pub fn parse_variable_changed(raw: &str) -> Option<(u32, u32, String)> {
    let doc = roxmltree::Document::parse(raw).ok()?;
    let root = doc.root_element();
    if root.attribute("name") != Some("OnVariableChanged") {
        return None;
    }
    let param = |name: &str| root.children().find(|n| n.has_tag_name("param") && n.attribute("name") == Some(name));
    let device = param("iddevice")?.text()?.trim().parse().ok()?;
    let variable = param("idvariable")?.text()?.trim().parse().ok()?;
    let value = param("value").and_then(|p| p.text()).unwrap_or_default().to_string();
    Some((device, variable, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_changed_event() {
        let raw = r#"<c4soap async="1" name="OnVariableChanged" result="0"><param name="iddevice" type="ulong">268</param><param name="idvariable" type="ulong">1007</param><param name="type" type="ulong">1</param><param name="value" type="string">Playing &amp; more</param></c4soap>"#;
        assert_eq!(parse_variable_changed(raw), Some((268, 1007, "Playing & more".into())));
        let empty = r#"<c4soap async="1" name="OnVariableChanged" result="0"><param name="iddevice" type="ulong">1</param><param name="idvariable" type="ulong">2</param><param name="type" type="ulong">1</param><param name="value" type="string"></param></c4soap>"#;
        assert_eq!(parse_variable_changed(empty), Some((1, 2, String::new())), "an emptied variable is a change too");
        let other = r#"<c4soap async="1" name="OnAlive" result="0"><param name="status" type="string">Idle</param></c4soap>"#;
        assert_eq!(parse_variable_changed(other), None);
    }

    #[test]
    fn orders_across_devices_and_keeps_last_500() {
        let log = VariableLog::default();
        log.push(2, 1, "a".into());
        log.push(1, 1, "b".into());
        log.push(2, 1, "c".into());
        let all: Vec<_> = log.changes(&[]).into_iter().map(|c| c.value).collect();
        assert_eq!(all, ["a", "b", "c"]);
        assert_eq!(log.changes(&[1]).len(), 1);
        for i in 0..600 {
            log.push(3, 1, format!("v{i}"));
        }
        let three = log.changes(&[3]);
        assert_eq!(three.len(), 500);
        assert_eq!(three[0].value, "v100");
        assert_eq!(log.mark(), 603);
    }
}
