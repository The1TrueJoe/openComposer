//! Health and change events as one typed stream a program can subscribe to: a controller going
//! online or offline, Doctor results, Zigbee mesh changes, the system manager's services, low
//! batteries, driver errors and finished changes. Each is published where openComposer already
//! learns it (a connection opening or dropping, a Doctor run, a Zigbee or services read, a
//! driver's Lua output, an approval finishing), so nothing here polls a controller.
//!
//! What it is not: the window's own events (`App::emit`), which stay as they are.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::broadcast;

use crate::approvals::{Approval, Status};
use crate::zigbee_status::{Overview, Summary};

/// Events kept for a subscriber that reconnects and asks for what it missed.
const RECENT: usize = 256;
/// The same driver error again within this long isn't repeated.
const REPEAT: Duration = Duration::from_secs(60);

/// One event, numbered in the order it was published.
#[derive(Clone, Debug, Serialize)]
pub struct Stamped {
    pub seq: u64,
    pub at: DateTime<Utc>,
    /// The site (saved Director) id.
    pub site: String,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// A connection to the site's Director opened.
    Online { name: String, version: String },
    /// The connection dropped, or connecting failed.
    Offline { error: Option<String> },
    /// A Doctor run finished; `checks` are the ones it ran.
    Doctor {
        overall: c4_doctor::Status,
        checks: Vec<c4_doctor::Check>,
    },
    /// Zigbee nodes that appeared, went on or offline or changed health since the last read
    /// (every node, the first time).
    Zigbee {
        summary: Summary,
        changes: Vec<NodeChange>,
    },
    /// System manager services whose state changed since the last read (every one, the first
    /// time).
    Services { changes: Vec<ServiceChange> },
    /// A Zigbee node's battery reached the low mark, or came back above it.
    Battery {
        node: String,
        name: String,
        level: u64,
        low: bool,
    },
    /// A driver printed what looks like a Lua error (only drivers whose Lua output Director
    /// sends).
    DriverError { device: u32, text: String },
    /// An approved change finished: applied, or failed part way.
    Change {
        approval: String,
        status: Status,
        source: String,
        descriptions: Vec<String>,
        error: Option<String>,
    },
}

impl Event {
    /// The `kind` the event is tagged with.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Online { .. } => "online",
            Self::Offline { .. } => "offline",
            Self::Doctor { .. } => "doctor",
            Self::Zigbee { .. } => "zigbee",
            Self::Services { .. } => "services",
            Self::Battery { .. } => "battery",
            Self::DriverError { .. } => "driver_error",
            Self::Change { .. } => "change",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct NodeState {
    pub online: bool,
    pub health: c4_zigbee::Health,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NodeChange {
    /// The node's EUI-64.
    pub node: String,
    /// The project device bound to it, else its product id.
    pub name: String,
    /// None: not seen on an earlier read.
    pub was: Option<NodeState>,
    pub now: NodeState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServiceChange {
    pub service: String,
    /// The system manager's word (`enabled`, `disabled`). None: not seen before.
    pub was: Option<String>,
    /// None: no longer listed.
    pub now: Option<String>,
}

/// What was last seen per site, to publish only what changed.
#[derive(Default)]
struct Seen {
    online: Option<bool>,
    /// Bumped per connection, so a dropped connection's late news doesn't mark a newer one offline.
    connection: u64,
    services: Option<BTreeMap<String, String>>,
    /// Per Zigbee server, per node.
    nodes: BTreeMap<u32, BTreeMap<String, NodeState>>,
    low_battery: BTreeSet<String>,
    driver_errors: HashMap<(u32, String), Instant>,
}

pub struct Events {
    tx: broadcast::Sender<Stamped>,
    recent: Mutex<(u64, VecDeque<Stamped>)>,
    seen: Mutex<HashMap<String, Seen>>,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(RECENT).0,
            recent: Default::default(),
            seen: Default::default(),
        }
    }
}

impl Events {
    /// Every event from now on. A subscriber that falls more than a few hundred behind skips
    /// ahead; [`Self::since`] has what it missed while that's still kept.
    pub fn subscribe(&self) -> broadcast::Receiver<Stamped> {
        self.tx.subscribe()
    }

    /// The kept events numbered after `seq`, oldest first.
    pub fn since(&self, seq: u64) -> Vec<Stamped> {
        self.recent
            .lock()
            .unwrap()
            .1
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect()
    }

    fn publish(&self, site: &str, event: Event) {
        let mut r = self.recent.lock().unwrap();
        r.0 += 1;
        let e = Stamped {
            seq: r.0,
            at: Utc::now(),
            site: site.into(),
            event,
        };
        r.1.push_back(e.clone());
        while r.1.len() > RECENT {
            r.1.pop_front();
        }
        // Sent under the lock, so subscribers see the same order as `since`.
        let _ = self.tx.send(e);
    }

    fn with_seen<T>(&self, site: &str, f: impl FnOnce(&mut Seen) -> T) -> T {
        f(self
            .seen
            .lock()
            .unwrap()
            .entry(site.to_string())
            .or_default())
    }

    /// A connection opened. Returns its number, for [`Self::dropped`].
    pub(crate) fn online(&self, site: &str, info: &c4_director::DirectorInfo) -> u64 {
        let n = self.with_seen(site, |s| {
            s.online = Some(true);
            s.connection += 1;
            s.connection
        });
        self.publish(
            site,
            Event::Online {
                name: info.name.clone(),
                version: info.version.clone(),
            },
        );
        n
    }

    /// Connecting failed, or the connection is gone.
    pub(crate) fn offline(&self, site: &str, error: Option<String>) {
        if self.with_seen(site, |s| s.online.replace(false) != Some(false)) {
            self.publish(site, Event::Offline { error });
        }
    }

    /// Connection `n` closed; ignored when a newer one has opened since.
    fn dropped(&self, site: &str, n: u64) {
        if self.with_seen(site, |s| s.connection == n) {
            self.offline(site, None);
        }
    }

    pub(crate) fn doctor(&self, site: &str, checks: &[c4_doctor::Check]) {
        self.publish(
            site,
            Event::Doctor {
                overall: c4_doctor::overall(checks),
                checks: checks.to_vec(),
            },
        );
    }

    pub(crate) fn services(&self, site: &str, now: &[c4_sysman::sysinfo::Service]) {
        let changes = self.with_seen(site, |s| {
            let before = s.services.take().unwrap_or_default();
            let changes = service_changes(&before, now);
            s.services = Some(
                now.iter()
                    .map(|x| (x.name.clone(), x.state.clone()))
                    .collect(),
            );
            changes
        });
        if !changes.is_empty() {
            self.publish(site, Event::Services { changes });
        }
    }

    pub(crate) fn zigbee(&self, site: &str, o: &Overview) {
        let (changes, batteries) = self.with_seen(site, |s| {
            let mut changes = Vec::new();
            let mut batteries = Vec::new();
            for m in &o.meshes {
                // A mesh whose nodes didn't answer says nothing about them.
                if m.errors.iter().any(|e| e.starts_with("nodes:")) {
                    continue;
                }
                let now: BTreeMap<String, NodeState> = m
                    .nodes
                    .iter()
                    .map(|n| {
                        (
                            n.eui.clone(),
                            NodeState {
                                online: n.online,
                                health: n.health,
                            },
                        )
                    })
                    .collect();
                let before = s.nodes.insert(m.server, now.clone()).unwrap_or_default();
                for (eui, was, state) in node_changes(&before, &now) {
                    changes.push(NodeChange {
                        name: node_name(m, &eui),
                        node: eui,
                        was,
                        now: state,
                    });
                }
                for n in &m.nodes {
                    let Some(level) = n.battery else { continue };
                    let low = level <= c4_zigbee::LOW_BATTERY;
                    let changed = if low {
                        s.low_battery.insert(n.eui.clone())
                    } else {
                        s.low_battery.remove(&n.eui)
                    };
                    if changed {
                        batteries.push(Event::Battery {
                            node: n.eui.clone(),
                            name: node_name(m, &n.eui),
                            level,
                            low,
                        });
                    }
                }
            }
            (changes, batteries)
        });
        if !changes.is_empty() {
            self.publish(
                site,
                Event::Zigbee {
                    summary: o.summary.clone(),
                    changes,
                },
            );
        }
        for b in batteries {
            self.publish(site, b);
        }
    }

    pub(crate) fn driver_error(&self, site: &str, device: u32, text: &str) {
        let fresh = self.with_seen(site, |s| {
            let now = Instant::now();
            s.driver_errors
                .retain(|_, at| now.duration_since(*at) < REPEAT);
            s.driver_errors
                .insert((device, text.to_string()), now)
                .is_none()
        });
        if fresh {
            self.publish(
                site,
                Event::DriverError {
                    device,
                    text: text.to_string(),
                },
            );
        }
    }

    /// An approval's status changed; published once it has applied or failed.
    pub(crate) fn change(&self, a: &Approval) {
        if matches!(a.status, Status::Applied | Status::Failed) {
            self.publish(
                &a.director_id,
                Event::Change {
                    approval: a.id.clone(),
                    status: a.status,
                    source: a.source.clone(),
                    descriptions: a.descriptions.clone(),
                    error: a.error.clone(),
                },
            );
        }
    }
}

/// Follow connection `n` to `site`: driver errors from its Lua output while it lasts, then
/// offline when it drops. Reads only what Director already pushes.
pub(crate) async fn follow(
    events: std::sync::Arc<Events>,
    site: String,
    n: u64,
    mut rx: broadcast::Receiver<control4_soap::soap::Event>,
) {
    use broadcast::error::RecvError;
    loop {
        match rx.recv().await {
            Ok(e) if e.name == "Disconnected" => break,
            Ok(e) if e.name == "OnDataToUI" => {
                let Some((device, _, text)) = c4_director::lua_output::parse_lua_output(&e.raw)
                else {
                    continue;
                };
                if !lua_error(&text) {
                    continue;
                }
                // Lua output can quote the Zigbee mesh keys.
                events.driver_error(&site, device, &c4_zigbee::redact_text(&text));
            }
            Ok(_) | Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => break,
        }
    }
    events.dropped(&site, n);
}

/// Whether a Lua output line reads as an error: Lua's own runtime messages, a traceback, or a
/// driver's error-level print. ponytail: a text match; Director marks no level on Lua output.
fn lua_error(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    [
        "attempt to ",
        "stack traceback",
        "error:",
        "[error]",
        "lua error",
    ]
    .iter()
    .any(|p| t.contains(p))
}

fn node_name(m: &c4_zigbee::Mesh, eui: &str) -> String {
    m.nodes
        .iter()
        .find(|n| n.eui == eui)
        .map(|n| {
            n.device
                .as_ref()
                .map(|d| d.name.clone())
                .unwrap_or_else(|| n.product.clone())
        })
        .unwrap_or_default()
}

fn node_changes(
    before: &BTreeMap<String, NodeState>,
    now: &BTreeMap<String, NodeState>,
) -> Vec<(String, Option<NodeState>, NodeState)> {
    now.iter()
        .filter(|(eui, state)| before.get(*eui) != Some(state))
        .map(|(eui, state)| (eui.clone(), before.get(eui).copied(), *state))
        .collect()
}

fn service_changes(
    before: &BTreeMap<String, String>,
    now: &[c4_sysman::sysinfo::Service],
) -> Vec<ServiceChange> {
    let mut out: Vec<ServiceChange> = now
        .iter()
        .filter(|s| before.get(&s.name) != Some(&s.state))
        .map(|s| ServiceChange {
            service: s.name.clone(),
            was: before.get(&s.name).cloned(),
            now: Some(s.state.clone()),
        })
        .collect();
    for (name, state) in before {
        if !now.iter().any(|s| &s.name == name) {
            out.push(ServiceChange {
                service: name.clone(),
                was: Some(state.clone()),
                now: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_sysman::sysinfo::Service;
    use c4_zigbee::Health;

    fn svc(name: &str, state: &str) -> Service {
        Service {
            name: name.into(),
            enabled: state == "enabled",
            state: state.into(),
        }
    }

    #[test]
    fn services_report_what_changed() {
        let ev = Events::default();
        ev.services("a", &[svc("crond", "enabled"), svc("ntpd", "enabled")]);
        ev.services("a", &[svc("crond", "enabled"), svc("ntpd", "enabled")]);
        ev.services("a", &[svc("crond", "disabled")]);
        let got = ev.since(0);
        assert_eq!(got.len(), 2);
        let Event::Services { changes } = &got[0].event else {
            panic!()
        };
        assert_eq!(changes.len(), 2);
        assert!(changes.iter().all(|c| c.was.is_none()));
        let Event::Services { changes } = &got[1].event else {
            panic!()
        };
        assert_eq!(
            changes,
            &[
                ServiceChange {
                    service: "crond".into(),
                    was: Some("enabled".into()),
                    now: Some("disabled".into())
                },
                ServiceChange {
                    service: "ntpd".into(),
                    was: Some("enabled".into()),
                    now: None
                },
            ]
        );
    }

    #[test]
    fn nodes_report_what_changed() {
        let on = NodeState {
            online: true,
            health: Health::Healthy,
        };
        let off = NodeState {
            online: false,
            health: Health::Critical,
        };
        let before: BTreeMap<String, NodeState> =
            [("a".to_string(), on), ("b".to_string(), on)].into();
        let now: BTreeMap<String, NodeState> = [
            ("a".to_string(), on),
            ("b".to_string(), off),
            ("c".to_string(), on),
        ]
        .into();
        assert_eq!(
            node_changes(&before, &now),
            vec![("b".into(), Some(on), off), ("c".into(), None, on)]
        );
        assert!(node_changes(&now, &now).is_empty());
    }

    #[test]
    fn online_offline_once_each() {
        let ev = Events::default();
        let info = c4_director::DirectorInfo {
            host: "h".into(),
            name: "EA-1".into(),
            uuid: String::new(),
            device_id: 1,
            version: "3.3.3".into(),
            verified_version: true,
            server_fingerprint: String::new(),
        };
        ev.offline("a", Some("refused".into()));
        ev.offline("a", Some("refused".into()));
        let first = ev.online("a", &info);
        let second = ev.online("a", &info);
        // The first connection's drop arrives late: the second is still up.
        ev.dropped("a", first);
        ev.dropped("a", second);
        let kinds: Vec<&str> = ev.since(0).iter().map(|e| e.event.kind()).collect();
        assert_eq!(kinds, ["offline", "online", "online", "offline"]);
        assert_eq!(ev.since(3).len(), 1);
    }

    #[test]
    fn driver_errors_not_repeated() {
        assert!(lua_error(
            "[string \"driver.lua\"]:12: attempt to index a nil value"
        ));
        assert!(lua_error("ERROR: no reply from the receiver"));
        assert!(!lua_error("volume set to 30"));
        let ev = Events::default();
        ev.driver_error("a", 5, "ERROR: x");
        ev.driver_error("a", 5, "ERROR: x");
        ev.driver_error("a", 6, "ERROR: x");
        assert_eq!(ev.since(0).len(), 2);
    }

    #[test]
    fn serialises_flat_with_kind() {
        let ev = Events::default();
        ev.driver_error("smith", 7, "ERROR: x");
        let v = serde_json::to_value(&ev.since(0)[0]).unwrap();
        assert_eq!(v["kind"], "driver_error");
        assert_eq!(v["site"], "smith");
        assert_eq!(v["device"], 7);
        assert_eq!(v["seq"], 1);
    }
}
