//! The live event feed: what Director pushes while the house runs (variable changes, driver
//! output, driver and proxy data, devices going online or offline), kept per connection in a
//! ring buffer and passed to the window as `event-feed` pushes a few times a second. Each entry
//! names its device and room and the programming it may set off.
//!
//! Director doesn't report programming events firing, so a button press shows up as what it
//! changes. A driver with the event tap on (`driver_event_tap`) prints each event it fires; the
//! feed shows those lines as fired events. Nothing here polls or sends anything to Director: it
//! reads the event stream the connection already has.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use c4_director::pushes::Push;
use c4_project::{ItemKind, Names, Project};
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast};

use crate::state::{App, AppResult, Session};

/// Entries kept per connection.
pub const KEEP: usize = 2000;
/// How often pushes go to the window, at most.
const EVERY: Duration = Duration::from_millis(250);
/// Entries in one push; past this the push says `lagged` and the window reads the rest.
const PUSH_MAX: usize = 500;
/// Programming links per entry.
const LINKS: usize = 8;

/// What the feed can't show, said wherever it is shown.
pub const NOTE: &str = "Director doesn't say when a programming event fires, so a button press shows up as what it \
    changes: variables, driver output and data, and devices going online or offline. A driver with the event tap on \
    (Drivers › Test bench) also shows each event it fires.";

/// One pushed event as the feed keeps it.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub seq: u64,
    pub at: DateTime<Utc>,
    #[serde(flatten)]
    pub push: Push,
    #[serde(flatten)]
    pub labels: Labels,
}

/// Names from the project, added when an entry is read out.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Labels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable_name: Option<String>,
    /// A driver's event, printed by the event tap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fired: Option<Fired>,
    /// One line saying what happened.
    pub summary: String,
    /// Programming this may set off or that uses this variable, most lines first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub programming: Vec<Link>,
}

/// An event a driver fired: its name or id as the tap printed it, and the event it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fired {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<u32>,
}

/// An event that has programming, to open in Programming.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub device: u32,
    pub event: u32,
    pub name: String,
    pub lines: usize,
}

/// Variable names per device, from Director's live list: a proxy's variables (LIGHT_LEVEL…)
/// aren't in the project file.
pub type VarNames = HashMap<u32, BTreeMap<u32, String>>;

#[derive(Default)]
pub struct Feed {
    inner: Mutex<(u64, VecDeque<Entry>)>,
    arrived: Notify,
    vars: Mutex<VarNames>,
}

impl Feed {
    pub fn push(&self, push: Push) -> Entry {
        let mut g = self.inner.lock().unwrap();
        g.0 += 1;
        let e = Entry { seq: g.0, at: Utc::now(), push, labels: Labels::default() };
        g.1.push_back(e.clone());
        while g.1.len() > KEEP {
            g.1.pop_front();
        }
        drop(g);
        self.arrived.notify_waiters();
        e
    }

    /// The newest `seq` so far (0 if none).
    pub fn last_seq(&self) -> u64 {
        self.inner.lock().unwrap().0
    }

    /// Read the variable names of devices in `entries` not asked about yet, once per device and
    /// connection (one `GetVariablesByDevice` each).
    pub async fn learn(&self, s: &Session, entries: &[Entry]) {
        let new: BTreeSet<u32> = {
            let known = self.vars.lock().unwrap();
            entries.iter().filter_map(|e| match e.push { Push::Variable { device, .. } => Some(device), _ => None }).filter(|d| !known.contains_key(d)).collect()
        };
        for d in new {
            let names = s.director.live_variables(d).await.map(|v| v.into_iter().map(|v| (v.id, v.name)).collect()).unwrap_or_default();
            self.vars.lock().unwrap().insert(d, names);
        }
    }

    /// The names learned so far.
    pub fn var_names(&self) -> VarNames {
        self.vars.lock().unwrap().clone()
    }

    /// Entries after `after`, oldest first.
    pub fn since(&self, after: u64) -> Vec<Entry> {
        self.inner.lock().unwrap().1.iter().filter(|e| e.seq > after).cloned().collect()
    }
}

/// Add the project's names to an entry.
pub fn label(mut e: Entry, p: Option<&Project>, names: Option<&Names>, vars: &VarNames) -> Entry {
    let device = e.push.device();
    let device_name = device.and_then(|d| p.filter(|p| p.item(d).is_some()).map(|p| p.name_of(d)));
    let room = device.and_then(|d| p?.room_of(d));
    let variable_name = match (&e.push, p) {
        (Push::Variable { device, variable, .. }, p) => p
            .and_then(|p| p.variables.iter().find(|v| v.device == *device && v.id == *variable).map(|v| v.name.clone()))
            .or_else(|| vars.get(device)?.get(variable).cloned()),
        _ => None,
    };
    let who = device_name.clone().or_else(|| device.map(|d| format!("#{d}")));
    let fired = match (&e.push, device) {
        (Push::Output { text, .. }, Some(d)) => tapped(text).map(|said| resolve(p, names, d, said)),
        _ => None,
    };
    let summary = match &e.push {
        Push::Output { .. } if fired.is_some() => {
            let f = fired.as_ref().unwrap();
            // Where the event lives, when that isn't the name already said.
            let on = f.device.filter(|x| Some(*x) != device).and_then(|x| Some(p?.name_of(x))).filter(|on| Some(on) != who.as_ref());
            match on {
                Some(on) => format!("{} fired {} ({on})", who.as_deref().unwrap_or("?"), f.name),
                None => format!("{} fired {}", who.as_deref().unwrap_or("?"), f.name),
            }
        }
        Push::Variable { variable, value, .. } => {
            format!("{} {} = {}", who.as_deref().unwrap_or("?"), variable_name.clone().unwrap_or_else(|| format!("variable {variable}")), shown(value))
        }
        Push::Output { text, .. } => format!("{} printed: {}", who.as_deref().unwrap_or("?"), text.trim()),
        Push::Data { command, params, .. } => {
            let mut s = format!("{} sent {command}", who.as_deref().unwrap_or("?"));
            let fields: Vec<String> = params.iter().take(4).map(|(k, v)| if k == "value" { shown(v) } else { format!("{k}={}", shown(v)) }).collect();
            if !fields.is_empty() {
                s.push(' ');
                s.push_str(&fields.join(" "));
            }
            s
        }
        Push::Network { status, binding, .. } => format!("{} went {status} (network binding {binding})", who.as_deref().unwrap_or("?")),
        Push::Other { name, .. } => match &who {
            Some(w) => format!("{name} for {w}"),
            None => name.clone(),
        },
    };
    let mut programming = match (p, device) {
        (Some(p), Some(d)) => links(p, names, d, match &e.push {
            Push::Variable { variable, .. } => Some(*variable),
            _ => None,
        }),
        _ => Vec::new(),
    };
    // The event that fired goes first; its programming is what ran.
    if let Some(Fired { device: Some(d), event: Some(ev), .. }) = &fired {
        if let Some(i) = programming.iter().position(|l| l.device == *d && l.event == *ev) {
            let l = programming.remove(i);
            programming.insert(0, l);
        }
    }
    e.labels = Labels { device_name, room: room.map(|r| r.id), room_name: room.map(|r| r.name.clone()), variable_name, fired, summary, programming };
    e
}

/// What the event tap printed, if this line is one of its: the event's name or id.
fn tapped(text: &str) -> Option<&str> {
    let said = text.trim().strip_prefix(c4_driver_dev::tests::EVENT_MARK.trim_end())?.trim();
    (!said.is_empty()).then_some(said)
}

/// The event a tapped line names, on the driver's device or one of its proxies: by id when the
/// driver fired it by id, else by name (any case).
fn resolve(p: Option<&Project>, names: Option<&Names>, device: u32, said: &str) -> Fired {
    let mut owners = vec![device];
    if let Some(i) = p.and_then(|p| p.item(device)) {
        owners.extend(i.children.iter().copied());
    }
    let named = |d: u32, e: u32| names.and_then(|n| n.event(d, e)).map(str::to_string);
    if let Ok(id) = said.parse::<u32>() {
        let d = owners.iter().copied().find(|d| named(*d, id).is_some()).unwrap_or(device);
        return Fired { name: named(d, id).unwrap_or_else(|| format!("event {id}")), device: Some(d), event: Some(id) };
    }
    let found = names.and_then(|n| {
        n.events.iter().find_map(|(k, v)| {
            let (d, e) = k.split_once(':')?;
            let (d, e) = (d.parse::<u32>().ok()?, e.parse::<u32>().ok()?);
            (owners.contains(&d) && v.eq_ignore_ascii_case(said)).then_some((d, e, v.clone()))
        })
    });
    match found {
        Some((d, e, name)) => Fired { name, device: Some(d), event: Some(e) },
        None => Fired { name: said.to_string(), device: None, event: None },
    }
}

/// The kind a filter sees: a tapped line is a fired `event`, not driver output.
pub fn kind(e: &Entry) -> &'static str {
    if e.labels.fired.is_some() { "event" } else { e.push.kind() }
}

/// A value as one short line.
fn shown(v: &str) -> String {
    let one = v.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 80 { format!("{}…", one.chars().take(80).collect::<String>()) } else if one.is_empty() { "(empty)".into() } else { one }
}

/// Programmed events of the device and its proxies, and, for a variable, the events whose
/// lines use it.
pub fn links(p: &Project, names: Option<&Names>, device: u32, variable: Option<u32>) -> Vec<Link> {
    let mut owners = vec![device];
    if let Some(i) = p.item(device) {
        owners.extend(i.children.iter().copied().filter(|c| p.item(*c).is_some_and(|c| c.kind == ItemKind::Proxy)));
    }
    let mut keys: BTreeSet<(u32, u32)> = BTreeSet::new();
    if let Some(v) = variable {
        keys.extend(c4_ops::program::variable_uses(p, c4_ops::program::VarRef { device, id: v }));
    }
    for (k, code) in &p.programming {
        let Some((d, e)) = k.split_once(':').and_then(|(d, e)| Some((d.parse::<u32>().ok()?, e.parse::<u32>().ok()?))) else { continue };
        if owners.contains(&d) && !code.is_empty() {
            keys.insert((d, e));
        }
    }
    let mut out: Vec<Link> = keys
        .into_iter()
        .map(|(d, e)| {
            let lines = p.programming.get(&c4_project::event_key(d, e)).map_or(0, |c| count(c));
            let name = names
                .and_then(|n| n.event(d, e).map(str::to_string))
                .or_else(|| c4_ops::program::variable_event_name(p, d, e))
                .unwrap_or_else(|| format!("Event {e}"));
            let name = if d == device { name } else { format!("{} › {name}", p.name_of(d)) };
            Link { device: d, event: e, name, lines }
        })
        .collect();
    out.sort_by(|a, b| b.lines.cmp(&a.lines).then(a.device.cmp(&b.device)).then(a.event.cmp(&b.event)));
    out.truncate(LINKS);
    out
}

fn count(code: &[c4_project::CodeItem]) -> usize {
    code.iter().map(|c| 1 + count(&c.children)).sum()
}

/// What to keep: empty lists keep everything.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct Filter {
    /// Device, proxy or room ids. A device also matches its proxies; a room, everything in it.
    #[serde(default)]
    pub devices: Vec<u32>,
    /// Room ids.
    #[serde(default)]
    pub rooms: Vec<u32>,
    /// event (fired, seen by the event tap), variable, output, data, network or other.
    #[serde(default)]
    pub types: Vec<String>,
    /// Only entries whose summary contains this text (any case).
    #[serde(default)]
    pub contains: Option<String>,
}

/// Whether a labelled entry passes the filter.
pub fn matches(e: &Entry, f: &Filter, p: Option<&Project>) -> bool {
    if !f.types.is_empty() && !f.types.iter().any(|t| t.eq_ignore_ascii_case(kind(e))) {
        return false;
    }
    if !f.rooms.is_empty() && !e.labels.room.is_some_and(|r| f.rooms.contains(&r)) {
        return false;
    }
    if !f.devices.is_empty() {
        let Some(d) = e.push.device() else { return false };
        let up: Vec<u32> = match p {
            Some(p) => std::iter::once(d).chain(p.ancestors(d).into_iter().map(|i| i.id)).collect(),
            None => vec![d],
        };
        if !up.iter().any(|x| f.devices.contains(x)) {
            return false;
        }
    }
    if let Some(c) = f.contains.as_deref().map(str::to_lowercase).filter(|c| !c.is_empty()) {
        if !e.labels.summary.to_lowercase().contains(&c) {
            return false;
        }
    }
    true
}

/// Fill the session's feed from its connection's events and pass them to the window (when
/// there is one) as `event-feed` {director, events, lagged}.
pub(crate) async fn follow(me: Weak<Session>, mut rx: broadcast::Receiver<c4_soap::soap::Event>, emit: Option<crate::state::SharedEmitter>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut pending: Vec<Entry> = Vec::new();
    let mut lagged = false;
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            e = rx.recv() => match e {
                Ok(e) if e.name == "Disconnected" => break,
                Ok(e) => {
                    let Some(push) = c4_director::pushes::read(&e) else { continue };
                    let Some(s) = me.upgrade() else { break };
                    let entry = s.feed.push(push);
                    if emit.is_some() {
                        if pending.len() < PUSH_MAX { pending.push(entry) } else { lagged = true }
                    }
                }
                Err(RecvError::Lagged(_)) => lagged = true,
                Err(RecvError::Closed) => break,
            },
            _ = tick.tick() => {
                let Some(emit) = &emit else { continue };
                if pending.is_empty() && !lagged {
                    continue;
                }
                let Some(s) = me.upgrade() else { break };
                // Labels from the copies already read: a push never waits on an Upload.
                let (snap, cat) = s.cached().await;
                let names = cat.map(|c| c.names());
                let p = snap.as_ref().map(|s| &s.project);
                let batch = std::mem::take(&mut pending);
                s.feed.learn(&s, &batch).await;
                let vars = s.feed.var_names();
                let events: Vec<Entry> = batch.into_iter().map(|e| label(e, p, names.as_ref(), &vars)).collect();
                emit("event-feed", json!({ "director": s.id, "events": events, "lagged": std::mem::take(&mut lagged) }));
            }
        }
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct EventFeedArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only entries after this `seq` (an earlier answer's `last_seq`).
    #[serde(default)]
    pub after: Option<u64>,
    /// The newest this many (default 500, at most 2000).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// What the feed holds: every entry since openComposer connected, up to the last 2000.
pub async fn event_feed(app: &Arc<App>, a: EventFeedArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, names) = names_for(&s).await;
    let p = snap.as_ref().map(|s| &s.project);
    let mut events = s.feed.since(a.after.unwrap_or(0));
    let limit = a.limit.unwrap_or(500).min(KEEP);
    if events.len() > limit {
        events.drain(..events.len() - limit);
    }
    s.feed.learn(&s, &events).await;
    let vars = s.feed.var_names();
    let events: Vec<Entry> = events.into_iter().map(|e| label(e, p, names.as_ref(), &vars)).collect();
    Ok(json!({ "director": s.id, "last_seq": s.feed.last_seq(), "kept": KEEP, "note": NOTE, "events": events }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CaptureEventsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// How long to listen (default 10, at most 60).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// Stop once this many have matched (default 200, at most 1000).
    #[serde(default)]
    pub max: Option<usize>,
    /// Start with what arrived since this `seq` (an earlier answer's `last_seq`) instead of now.
    #[serde(default)]
    pub after: Option<u64>,
    #[serde(flatten)]
    pub filter: Filter,
}

/// Listen to the house for a while and return what Director pushed, filtered: press a button
/// or run a scene during the capture to see what it changes.
pub async fn capture_events(app: &Arc<App>, a: CaptureEventsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let secs = a.seconds.unwrap_or(10).min(60);
    let max = a.max.unwrap_or(200).clamp(1, 1000);
    let start = a.after.unwrap_or_else(|| s.feed.last_seq());
    let (snap, names) = names_for(&s).await;
    let p = snap.as_ref().map(|s| &s.project);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut seen = start;
    let mut got: Vec<Entry> = Vec::new();
    loop {
        // Registered before reading, so an entry landing in between still wakes us.
        let arrived = s.feed.arrived.notified();
        let batch = s.feed.since(seen);
        s.feed.learn(&s, &batch).await;
        let vars = s.feed.var_names();
        for e in batch {
            seen = e.seq;
            let e = label(e, p, names.as_ref(), &vars);
            if matches(&e, &a.filter, p) {
                got.push(e);
            }
        }
        if got.len() >= max || tokio::time::Instant::now() >= deadline || s.director.conn.is_closed() {
            break;
        }
        if tokio::time::timeout_at(deadline, arrived).await.is_err() {
            continue;
        }
    }
    let more = got.len().saturating_sub(max);
    got.truncate(max);
    let mut r = json!({ "director": s.id, "listened_seconds": secs, "last_seq": seen, "matched": got.len(), "more": more, "note": NOTE, "events": got });
    if r["matched"] == json!(0) {
        r["hint"] = json!("Nothing matched while listening. Make something happen in the house during the capture (press a button, \
            run a scene), widen the filters, or pass `after` from an earlier answer to include what came before.");
    }
    Ok(r)
}

/// The project and event names to label with; an entry without them still says what happened.
async fn names_for(s: &Session) -> (Option<Arc<c4_ops::snapshot::Snapshot>>, Option<Names>) {
    (s.snapshot(false).await.ok(), s.names().await.ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn project() -> Project {
        let mut p = Project::default();
        let mut add = |id: u32, name: &str, kind: ItemKind, parent: Option<u32>| {
            p.items.insert(id, c4_project::Item { id, name: name.into(), kind, parent, children: vec![], driver: None, properties: BTreeMap::new() });
        };
        add(1, "Lanai", ItemKind::Room, None);
        add(10, "ZWave Dimmer", ItemKind::Device, Some(1));
        add(11, "Pendants", ItemKind::Proxy, Some(10));
        p.items.get_mut(&1).unwrap().children = vec![10];
        p.items.get_mut(&10).unwrap().children = vec![11];
        p.variables.push(c4_project::Variable { device: 11, id: 1001, name: "LIGHT_LEVEL".into(), var_type: 2, readonly: true, hidden: false, description: String::new(), value: "0".into() });
        let line = c4_project::CodeItem { id: 1, kind: 1, device: 11, display: "Toggle".into(), enabled: true, cmdcond: String::new(), children: vec![], expression: vec![] };
        p.programming.insert(c4_project::event_key(11, 3), vec![line.clone(), line]);
        p
    }

    fn entry(push: Push) -> Entry {
        Entry { seq: 1, at: Utc::now(), push, labels: Labels::default() }
    }

    #[test]
    fn labels_say_what_happened_and_where() {
        let p = project();
        let mut names = Names::default();
        names.events.insert(c4_project::event_key(11, 3), "On".into());
        let e = label(entry(Push::Variable { device: 11, variable: 1001, value: "100".into() }), Some(&p), Some(&names), &VarNames::default());
        assert_eq!(e.labels.summary, "Pendants LIGHT_LEVEL = 100");
        assert_eq!((e.labels.room, e.labels.room_name.as_deref()), (Some(1), Some("Lanai")));
        assert_eq!(e.labels.programming, vec![Link { device: 11, event: 3, name: "On".into(), lines: 2 }]);
        // The driver's own output links to its proxy's programming.
        let o = label(entry(Push::Output { device: 10, text: "hi".into() }), Some(&p), Some(&names), &VarNames::default());
        assert_eq!(o.labels.programming[0].name, "Pendants › On");
        // The event tap's line is the event itself, its programming first.
        names.events.insert(c4_project::event_key(10, 7), "Button Pressed".into());
        let t = label(entry(Push::Output { device: 10, text: "[openComposer event] button pressed".into() }), Some(&p), Some(&names), &VarNames::default());
        assert_eq!(t.labels.fired, Some(Fired { name: "Button Pressed".into(), device: Some(10), event: Some(7) }));
        assert_eq!((t.labels.summary.as_str(), kind(&t)), ("Pendants fired Button Pressed", "event"));
        let by_id = label(entry(Push::Output { device: 10, text: "[openComposer event] 3".into() }), Some(&p), Some(&names), &VarNames::default());
        assert_eq!(by_id.labels.fired.as_ref().map(|f| (f.device, f.event)), Some((Some(11), Some(3))));
        assert_eq!(by_id.labels.summary, "Pendants fired On");
        assert_eq!(by_id.labels.programming[0].event, 3);
        // A proxy variable the project file leaves out takes Director's live name.
        let vars: VarNames = [(11, [(1000, "LIGHT_STATE".to_string())].into_iter().collect())].into_iter().collect();
        let live = label(entry(Push::Variable { device: 11, variable: 1000, value: "1".into() }), Some(&p), None, &vars);
        assert_eq!(live.labels.summary, "Pendants LIGHT_STATE = 1");
        let n = label(entry(Push::Network { device: 99, binding: 6001, status: "online".into() }), Some(&p), None, &VarNames::default());
        assert_eq!(n.labels.summary, "#99 went online (network binding 6001)");
    }

    #[test]
    fn filters_by_room_device_type_and_text() {
        let p = project();
        let v = label(entry(Push::Variable { device: 11, variable: 1001, value: "100".into() }), Some(&p), None, &VarNames::default());
        let f = |devices: Vec<u32>, rooms: Vec<u32>, types: Vec<&str>, contains: Option<&str>| Filter {
            devices,
            rooms,
            types: types.into_iter().map(String::from).collect(),
            contains: contains.map(String::from),
        };
        assert!(matches(&v, &Filter::default(), Some(&p)));
        assert!(matches(&v, &f(vec![10], vec![], vec![], None), Some(&p)), "a device matches its proxy");
        assert!(matches(&v, &f(vec![1], vec![], vec![], None), Some(&p)), "a room id as a device matches what's in it");
        assert!(matches(&v, &f(vec![], vec![1], vec!["Variable"], Some("light_level")), Some(&p)));
        assert!(!matches(&v, &f(vec![], vec![2], vec![], None), Some(&p)));
        assert!(!matches(&v, &f(vec![], vec![], vec!["output"], None), Some(&p)));
        assert!(!matches(&v, &f(vec![], vec![], vec![], Some("volume")), Some(&p)));
    }

    #[test]
    fn keeps_the_last_entries_and_counts_on() {
        let feed = Feed::default();
        for i in 0..(KEEP + 5) {
            feed.push(Push::Output { device: 1, text: format!("{i}") });
        }
        let all = feed.since(0);
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0].seq, 6);
        assert_eq!(feed.last_seq(), (KEEP + 5) as u64);
        assert_eq!(feed.since(feed.last_seq() - 2).len(), 2);
    }

    #[test]
    fn long_values_are_cut() {
        assert_eq!(shown(""), "(empty)");
        assert!(shown(&"x".repeat(200)).ends_with('…'));
        assert_eq!(shown("a\n  b"), "a b");
    }
}
