//! Planning a driver swap: move what pointed at one device onto another device that runs a
//! different driver (an IR `.c4i` to an IP `.c4z`, one maker's driver to another's).
//!
//! Both devices already exist: the wizard adds the new one first (an ordinary `add_driver`
//! approval), then plans against the re-read project, because the new device's ids, proxies
//! and connection definitions only exist once Director has made them. The plan is shown and
//! adjusted before it becomes ops; nothing here talks to a Director.
//!
//! Connections are matched by meaning, not id: drivers "ported" from another often keep most
//! ids but not all (the Sony STR-DN840's HDMI "CD" is 1004 on the `.c4i` and 1005 on the `.c4z`,
//! where 1004 is VIDEO). Not here: moving programming (listed, so the owner can redo it) and
//! agent references (Wake/Sleep sources, notification owners).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use c4_project::catalog::{Catalog, ConnectionDef};
use c4_project::{ItemKind, Project};
use crate::ops::Op;

/// How sure the planner is that two connections are the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Chosen by the person (an override).
    Chosen,
    /// Same id, and the same name or the only connection that fits.
    Same,
    /// The only connection of the right kind with a matching name.
    Name,
    /// A fit by kind alone; shown as a question.
    Guess,
}

/// One end of a connection definition: which item owns it (the device or one of its proxies).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conn {
    pub owner: u32,
    pub id: u32,
    pub name: String,
    pub consumer: bool,
    pub conn_type: u32,
    pub classes: Vec<String>,
}

/// What an old connection is wired to on the outside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub device: u32,
    pub binding: u32,
    /// "Roku TV › HDMI 3", for the person reading the plan.
    pub label: String,
    pub class: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub from: Conn,
    pub links: Vec<Link>,
    pub to: Option<Conn>,
    pub confidence: Option<Confidence>,
    pub reason: String,
    /// The new connections it could go to instead (same role and kind, carries the class).
    pub candidates: Vec<Conn>,
    /// The new connection is already wired to the same place (Director auto-bound it): only
    /// the old binding goes.
    pub already: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropertyCarry {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// A line of programming that names the old device, which the swap does not move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodeRef {
    /// Programming key `device:event` it sits under.
    pub event: String,
    pub line: String,
    /// The event belongs to the old device (as opposed to a line elsewhere that targets it).
    pub on_old: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwapPlan {
    pub old: u32,
    pub new: u32,
    pub mappings: Vec<Mapping>,
    pub properties: Vec<PropertyCarry>,
    pub renames: Vec<(u32, String)>,
    pub code: Vec<CodeRef>,
    /// Things to check by hand afterwards.
    pub notes: Vec<String>,
}

/// An override: old (owner, connection id) → new (owner, connection id), or `None` to leave
/// that wiring on the old device.
pub type Overrides = BTreeMap<(u32, u32), Option<(u32, u32)>>;

/// The device and its proxies: everything whose connections and programming belong to it.
fn family(p: &Project, device: u32) -> Vec<u32> {
    let mut out = vec![device];
    if let Some(it) = p.items.get(&device) {
        out.extend(it.children.iter().copied().filter(|c| p.items.get(c).is_some_and(|i| i.kind == ItemKind::Proxy)));
    }
    out
}

fn conns(cat: &Catalog, owners: &[u32]) -> Vec<Conn> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for &o in owners {
        for c in cat.devices.get(&o).map(|d| d.connections.as_slice()).unwrap_or_default() {
            // Proxy connections (type 2) are the driver's own plumbing; combo drivers repeat a
            // connection under device and proxy, so keep the first owner listed.
            if c.conn_type == 2 || !seen.insert((o, c.id)) {
                continue;
            }
            out.push(conn(o, c));
        }
    }
    out
}

fn conn(owner: u32, c: &ConnectionDef) -> Conn {
    Conn { owner, id: c.id, name: c.name.clone(), consumer: c.consumer, conn_type: c.conn_type, classes: c.classes.clone() }
}

/// Words that say which way a connection points rather than what it is.
const NOISE: &[&str] = &["IN", "INPUT", "OUT", "OUTPUT", "ANTENNA", "PORT", "CONNECTION", "MAIN", "ZONE"];

fn tokens(name: &str) -> BTreeSet<String> {
    name.to_uppercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty() && !NOISE.contains(t))
        .map(str::to_string)
        .collect()
}

/// "CD" ~ "SA-CD/CD", "AM" ~ "AM Antenna", "SAT/CATV" ~ "SAT/CATV"; not "CD" ~ "VIDEO".
fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (tokens(a), tokens(b));
    !a.is_empty() && !b.is_empty() && (a.is_subset(&b) || b.is_subset(&a))
}

fn label(p: &Project, cat: &Catalog, device: u32, binding: u32) -> String {
    let conn = cat.devices.get(&device).and_then(|d| d.connections.iter().find(|c| c.id == binding)).map(|c| c.name.clone());
    match conn {
        Some(c) => format!("{} › {c}", p.name_of(device)),
        None => format!("{} › #{binding}", p.name_of(device)),
    }
}

/// Plan moving `old`'s wiring, settings and name onto `new`.
pub fn plan(p: &Project, cat: &Catalog, old: u32, new: u32, overrides: &Overrides) -> Result<SwapPlan, String> {
    for (id, what) in [(old, "old"), (new, "new")] {
        match p.items.get(&id) {
            Some(i) if i.kind == ItemKind::Device => {}
            Some(i) => return Err(format!("the {what} item “{}” is a {}, not a device", i.name, i.kind.label())),
            None => return Err(format!("there's no item {id} (the {what} device) in the project")),
        }
    }
    if old == new {
        return Err("the old and new device are the same device".into());
    }
    let old_family = family(p, old);
    let new_family = family(p, new);
    let new_conns = conns(cat, &new_family);
    let old_conns = conns(cat, &old_family);

    // Old connections that are wired to something outside the old device.
    let mut wired: Vec<(Conn, Vec<Link>)> = Vec::new();
    for c in &old_conns {
        let links: Vec<Link> = p
            .bindings
            .iter()
            .filter_map(|b| {
                let (other_dev, other_bind) = if c.consumer && b.consumer_device == c.owner && b.consumer_binding == c.id {
                    (b.provider_device, b.provider_binding)
                } else if !c.consumer && b.provider_device == c.owner && b.provider_binding == c.id {
                    (b.consumer_device, b.consumer_binding)
                } else {
                    return None;
                };
                if old_family.contains(&other_dev) {
                    return None;
                }
                Some(Link { device: other_dev, binding: other_bind, label: label(p, cat, other_dev, other_bind), class: b.classes.first().cloned().unwrap_or_default() })
            })
            .collect();
        if !links.is_empty() {
            wired.push((c.clone(), links));
        }
    }

    let bound_to = |n: &Conn, l: &Link| -> bool {
        p.bindings.iter().any(|b| {
            if n.consumer {
                b.consumer_device == n.owner && b.consumer_binding == n.id && b.provider_device == l.device && b.provider_binding == l.binding
            } else {
                b.provider_device == n.owner && b.provider_binding == n.id && b.consumer_device == l.device && b.consumer_binding == l.binding
            }
        })
    };
    // An input already fed by something other than the old device's source can't take another.
    let busy = |n: &Conn, links: &[Link]| -> bool {
        n.consumer && p.bindings.iter().any(|b| b.consumer_device == n.owner && b.consumer_binding == n.id && !links.iter().any(|l| l.device == b.provider_device && l.binding == b.provider_binding))
    };

    let mut taken: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut mappings: Vec<Mapping> = Vec::new();
    // Overrides first, then the most certain matches, so a guess never takes a connection a
    // better match needs.
    let mut pending: Vec<(Conn, Vec<Link>, Vec<Conn>)> = Vec::new();
    for (c, links) in wired {
        let class = links[0].class.clone();
        let candidates: Vec<Conn> = new_conns
            .iter()
            .filter(|n| n.consumer == c.consumer && n.conn_type == c.conn_type && n.classes.iter().any(|k| *k == class))
            .filter(|n| !busy(n, &links))
            .cloned()
            .collect();
        if let Some(choice) = overrides.get(&(c.owner, c.id)) {
            let to = choice.and_then(|(o, id)| new_conns.iter().find(|n| n.owner == o && n.id == id).cloned());
            if let Some(t) = &to {
                taken.insert((t.owner, t.id));
            }
            let already = to.as_ref().is_some_and(|t| links.iter().all(|l| bound_to(t, l)));
            let reason = if to.is_some() { "chosen".into() } else { "left on the old device (chosen)".into() };
            mappings.push(Mapping { from: c, links, confidence: to.as_ref().map(|_| Confidence::Chosen), to, reason, candidates, already });
        } else {
            pending.push((c, links, candidates));
        }
    }
    let mut scored: Vec<(Option<(Confidence, Conn, String)>, Conn, Vec<Link>, Vec<Conn>)> = pending
        .into_iter()
        .map(|(c, links, cands)| (best(&c, &cands), c, links, cands))
        .collect();
    scored.sort_by_key(|(m, ..)| m.as_ref().map(|(k, ..)| *k).unwrap_or(Confidence::Guess));
    for (m, c, links, cands) in scored {
        let free: Vec<Conn> = cands.iter().filter(|n| !taken.contains(&(n.owner, n.id))).cloned().collect();
        // The best match may have gone to a surer one; look again among what's left.
        let m = match m {
            Some((_, t, _)) if taken.contains(&(t.owner, t.id)) => best(&c, &free),
            m => m,
        };
        match m {
            Some((k, t, reason)) => {
                taken.insert((t.owner, t.id));
                let already = links.iter().all(|l| bound_to(&t, l));
                mappings.push(Mapping { from: c, links, to: Some(t), confidence: Some(k), reason, candidates: cands, already });
            }
            None => {
                let reason = if cands.is_empty() {
                    format!("the new driver has no free {} {}", links[0].class, if c.consumer { "input" } else { "output" })
                } else {
                    "more than one could fit; pick one".into()
                };
                mappings.push(Mapping { from: c, links, to: None, confidence: None, reason, candidates: cands, already: false });
            }
        }
    }
    mappings.sort_by_key(|m| (m.from.id, m.from.owner));

    // Settings that mean the same on both drivers (same name and type, a value the new one
    // accepts). Read-only properties are the driver's own status.
    let mut properties = Vec::new();
    if let (Some(oi), Some(ni), Some(nd)) = (p.items.get(&old), p.items.get(&new), cat.devices.get(&new)) {
        let od = cat.devices.get(&old);
        for def in nd.properties.iter().filter(|d| !d.readonly) {
            let Some(v) = oi.properties.get(&def.name).filter(|v| !v.is_empty()) else { continue };
            if od.and_then(|d| d.properties.iter().find(|x| x.name == def.name)).is_some_and(|o| o.prop_type != def.prop_type) {
                continue;
            }
            if !def.items.is_empty() && !def.items.contains(v) {
                continue;
            }
            let cur = ni.properties.get(&def.name).cloned().unwrap_or_default();
            if &cur != v {
                properties.push(PropertyCarry { name: def.name.clone(), from: cur, to: v.clone() });
            }
        }
    }

    // The new primary proxy takes the old one's (dealer-given) name; the old is marked.
    let primary = |fam: &[u32]| fam.get(1).copied().unwrap_or(fam[0]);
    let (op, np) = (primary(&old_family), primary(&new_family));
    let old_name = p.items.get(&op).map(|i| i.name.clone()).unwrap_or_default();
    let mut renames = Vec::new();
    if !old_name.is_empty() && !old_name.ends_with("(old)") {
        renames.push((op, format!("{old_name} (old)")));
        if p.items.get(&np).is_some_and(|i| i.name != old_name) {
            renames.push((np, old_name.clone()));
        }
    }

    let mut code = Vec::new();
    for (key, lines) in &p.programming {
        let dev: u32 = key.split(':').next().and_then(|d| d.parse().ok()).unwrap_or(0);
        let on_old = old_family.contains(&dev);
        collect_code(lines, &old_family, on_old, key, &mut code);
    }

    let mut notes = Vec::new();
    if !code.is_empty() {
        notes.push(format!("{} programming line(s) name the old device; the swap doesn't move them yet, so redo them on the new one", code.len()));
    }
    if p.network_bindings.iter().any(|n| old_family.contains(&n.device)) {
        notes.push("The old device has a network identity; identify the new one if its driver needs it".into());
    }
    let unmapped = mappings.iter().filter(|m| m.to.is_none()).count();
    if unmapped > 0 {
        notes.push(format!("{unmapped} connection(s) stay on the old device until you pick where they go"));
    }
    notes.push("Rooms' Watch and Listen lists are rebuilt from the connections; check them after".into());

    Ok(SwapPlan { old, new, mappings, properties, renames, code, notes })
}

fn collect_code(lines: &[c4_project::CodeItem], fam: &[u32], on_old: bool, key: &str, out: &mut Vec<CodeRef>) {
    for l in lines {
        // An If counts when one of its AND/OR parts tests the old device.
        if on_old || fam.contains(&l.device) || l.expression.iter().any(|x| fam.contains(&x.device)) {
            out.push(CodeRef { event: key.to_string(), line: l.display.clone(), on_old });
        }
        collect_code(&l.children, fam, on_old, key, out);
    }
}

/// The best new connection for an old one, with how sure and why.
fn best(c: &Conn, cands: &[Conn]) -> Option<(Confidence, Conn, String)> {
    // A connection repeated on device and proxy belongs to the proxy, listed after the device.
    let same_id = cands.iter().rev().find(|n| n.id == c.id);
    let named: Vec<&Conn> = cands.iter().filter(|n| similar(&n.name, &c.name)).collect();
    if let Some(n) = same_id {
        if similar(&n.name, &c.name) {
            return Some((Confidence::Same, n.clone(), "same id and name".into()));
        }
        if cands.len() == 1 {
            return Some((Confidence::Same, n.clone(), "same id, and the only one of its kind".into()));
        }
    }
    // The same repeat is one match, not two.
    if !named.is_empty() && named.iter().all(|n| n.id == named[0].id) {
        let n = named[named.len() - 1];
        let why = if n.id == c.id { "same name".to_string() } else { format!("same name (id {} on the new driver)", n.id) };
        return Some((Confidence::Name, n.clone(), why));
    }
    if let Some(n) = same_id {
        return Some((Confidence::Guess, n.clone(), "same id, different name".into()));
    }
    if cands.len() == 1 {
        return Some((Confidence::Guess, cands[0].clone(), "the only one of its kind".into()));
    }
    None
}

/// The plan as changes, in an order Director accepts: unwire, wire, settings, names.
pub fn ops(plan: &SwapPlan) -> Vec<Op> {
    let mut remove = Vec::new();
    let mut add = Vec::new();
    for m in &plan.mappings {
        let Some(to) = &m.to else { continue };
        for l in &m.links {
            let (od, ob) = if m.from.consumer { (m.from.owner, m.from.id) } else { (l.device, l.binding) };
            remove.push(Op::RemoveConnection { consumer_device: od, consumer_binding: ob, class: l.class.clone() });
            if m.already {
                continue;
            }
            add.push(if to.consumer {
                Op::AddConnection { consumer_device: to.owner, consumer_binding: to.id, provider_device: l.device, provider_binding: l.binding, class: l.class.clone(), consumer_name: String::new() }
            } else {
                Op::AddConnection { consumer_device: l.device, consumer_binding: l.binding, provider_device: to.owner, provider_binding: to.id, class: l.class.clone(), consumer_name: String::new() }
            });
        }
    }
    // An output feeding several inputs is removed per input; Director removes by consumer, so
    // one removal per consumer end is enough.
    let mut seen = BTreeSet::new();
    remove.retain(|o| match o {
        Op::RemoveConnection { consumer_device, consumer_binding, class } => seen.insert((*consumer_device, *consumer_binding, class.clone())),
        _ => true,
    });
    let mut out = remove;
    out.extend(add);
    out.extend(plan.properties.iter().map(|c| Op::SetProperty { device: plan.new, name: c.name.clone(), value: c.to.clone() }));
    out.extend(plan.renames.iter().map(|(id, name)| Op::RenameItem { id: *id, name: name.clone() }));
    out
}

/// Bindings the plan leaves on the old device (unmapped), for the UI's "stays" list.
pub fn left_behind<'a>(plan: &'a SwapPlan) -> impl Iterator<Item = &'a Mapping> {
    plan.mappings.iter().filter(|m| m.to.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::catalog::DeviceInfo;
    use c4_project::{Binding, Item};

    fn item(p: &mut Project, id: u32, name: &str, kind: ItemKind, parent: u32) {
        p.items.insert(id, Item { id, name: name.into(), kind, parent: Some(parent), children: vec![], driver: None, properties: Default::default() });
        if let Some(par) = p.items.get_mut(&parent) {
            par.children.push(id);
        }
    }

    fn def(id: u32, name: &str, consumer: bool, t: u32, classes: &[&str]) -> ConnectionDef {
        ConnectionDef { id, name: name.into(), consumer, conn_type: t, classes: classes.iter().map(|s| s.to_string()).collect() }
    }

    fn bind(p: &mut Project, cd: u32, cb: u32, pd: u32, pb: u32, class: &str) {
        p.bindings.push(Binding { consumer_device: cd, consumer_binding: cb, provider_device: pd, provider_binding: pb, consumer_name: String::new(), classes: vec![class.into()] });
    }

    /// The garage receiver: legacy `receiver_Sony_DN840.c4i` (989, proxy 990) and the IP
    /// `sony_strdn840.c4z` (1335, proxies 1336 receiver, 1337 tuner), wired as in the project.
    fn sony() -> (Project, Catalog) {
        let mut p = Project::default();
        p.items.insert(373, Item { id: 373, name: "Front Garage".into(), kind: ItemKind::Room, parent: None, children: vec![], driver: None, properties: Default::default() });
        item(&mut p, 989, "Sony DN840", ItemKind::Device, 373);
        item(&mut p, 990, "STR-DN840", ItemKind::Proxy, 989);
        item(&mut p, 1335, "Sony STR-DN840", ItemKind::Device, 373);
        item(&mut p, 1336, "Receiver", ItemKind::Proxy, 1335);
        item(&mut p, 1337, "Tuner 2", ItemKind::Proxy, 1335);
        for (id, name) in [(1005, "Control4 EA-1"), (988, "PS3"), (1006, "Front EA-1"), (986, "XBOX One"), (982, "Wii"), (984, "XBOX 360"), (1009, "Roku TV"), (550, "AM Radio"), (549, "FM Radio")] {
            item(&mut p, id, name, ItemKind::Device, 373);
        }
        let mut cat = Catalog::default();
        let mut dev = |id: u32, c: Vec<ConnectionDef>| {
            cat.devices.insert(id, DeviceInfo { id, connections: c, ..Default::default() });
        };
        dev(989, vec![def(1, "IR Sensor", true, 1, &["IR_OUT"])]);
        dev(990, vec![
            def(5001, "Receiver", true, 2, &["RECEIVER"]),
            def(1000, "BD", true, 5, &["HDMI"]), def(1001, "DVD", true, 5, &["HDMI"]), def(1002, "GAME", true, 5, &["HDMI"]),
            def(1003, "SAT/CATV", true, 5, &["COMPOSITE", "HDMI"]), def(1004, "CD", true, 5, &["HDMI"]), def(1005, "VIDEO", true, 5, &["COMPOSITE", "HDMI"]),
            def(2000, "TV Out", false, 5, &["HDMI"]), def(3006, "TV", true, 6, &["DIGITAL_OPTICAL", "STEREO"]),
            def(3007, "AM", true, 6, &["RF_AM"]), def(3008, "FM", true, 6, &["RF_FM"]),
            def(7000, "TV Out Video End-Point", false, 7, &["VIDEO_SELECTION"]),
        ]);
        dev(1335, vec![def(1, "IR Sensor", true, 1, &["IR_OUT"])]);
        dev(1336, vec![
            def(5001, "Receiver", true, 2, &["RECEIVER"]),
            def(1000, "BD", true, 5, &["HDMI"]), def(1001, "DVD", true, 5, &["HDMI"]), def(1002, "GAME", true, 5, &["HDMI"]),
            def(1003, "SAT/CATV", true, 5, &["COMPOSITE", "HDMI"]), def(1004, "VIDEO", true, 5, &["COMPOSITE", "HDMI"]), def(1005, "SA-CD/CD", true, 5, &["HDMI"]),
            def(2000, "Main Zone Video Out", false, 5, &["HDMI"]), def(3006, "TV", true, 6, &["DIGITAL_OPTICAL", "STEREO"]),
            def(4000, "Main Zone Audio Out", false, 6, &["STEREO", "SPEAKER"]),
            def(7000, "Main Zone Room Selection", false, 7, &["AUDIO_SELECTION", "AUDIO_VOLUME", "VIDEO_SELECTION"]),
        ]);
        dev(1337, vec![def(5001, "TUNER", true, 2, &["TUNER"]), def(3007, "AM Antenna", true, 6, &["RF_AM"]), def(3008, "FM Antenna", true, 6, &["RF_FM"])]);
        dev(1009, vec![def(1007, "HDMI 3", true, 5, &["HDMI"]), def(4002, "Digital Audio Out", false, 6, &["DIGITAL_OPTICAL"])]);
        bind(&mut p, 989, 1, 1005, 401, "IR_OUT");
        bind(&mut p, 990, 1000, 988, 2000, "HDMI");
        bind(&mut p, 990, 1001, 1006, 4072, "HDMI");
        bind(&mut p, 990, 1002, 986, 2000, "HDMI");
        bind(&mut p, 990, 1003, 982, 2000, "HDMI");
        bind(&mut p, 990, 1004, 984, 2000, "HDMI");
        bind(&mut p, 1009, 1007, 990, 2000, "HDMI");
        bind(&mut p, 990, 3006, 1009, 4002, "DIGITAL_OPTICAL");
        bind(&mut p, 990, 3007, 550, 4000, "RF_AM");
        bind(&mut p, 990, 3008, 549, 4000, "RF_FM");
        (p, cat)
    }

    fn target(plan: &SwapPlan, owner: u32, id: u32) -> Option<(u32, u32, Confidence)> {
        let m = plan.mappings.iter().find(|m| m.from.owner == owner && m.from.id == id)?;
        m.to.as_ref().map(|t| (t.owner, t.id, m.confidence.unwrap()))
    }

    #[test]
    fn sony_maps_by_meaning() {
        let (p, cat) = sony();
        let plan = plan(&p, &cat, 989, 1335, &Overrides::new()).unwrap();
        assert_eq!(plan.mappings.len(), 10);
        assert_eq!(target(&plan, 989, 1), Some((1335, 1, Confidence::Same)));
        assert_eq!(target(&plan, 990, 1000), Some((1336, 1000, Confidence::Same)));
        // "CD" is 1005 on the new driver; 1004 there is VIDEO.
        assert_eq!(target(&plan, 990, 1004), Some((1336, 1005, Confidence::Name)));
        assert_eq!(target(&plan, 990, 2000), Some((1336, 2000, Confidence::Same)));
        // The antennas move to the tuner proxy.
        assert_eq!(target(&plan, 990, 3007), Some((1337, 3007, Confidence::Same)));
        assert_eq!(target(&plan, 990, 3008), Some((1337, 3008, Confidence::Same)));
        assert_eq!(plan.renames, vec![(990, "STR-DN840 (old)".into()), (1336, "STR-DN840".into())]);
    }

    #[test]
    fn sony_ops_match_the_hand_made_swap() {
        let (p, cat) = sony();
        let ops = ops(&plan(&p, &cat, 989, 1335, &Overrides::new()).unwrap());
        let rm = ops.iter().filter(|o| matches!(o, Op::RemoveConnection { .. })).count();
        let add = ops.iter().filter(|o| matches!(o, Op::AddConnection { .. })).count();
        assert_eq!((rm, add), (10, 10));
        assert!(ops.contains(&Op::RemoveConnection { consumer_device: 1009, consumer_binding: 1007, class: "HDMI".into() }));
        assert!(ops.contains(&Op::AddConnection { consumer_device: 1009, consumer_binding: 1007, provider_device: 1336, provider_binding: 2000, class: "HDMI".into(), consumer_name: String::new() }));
        assert!(ops.contains(&Op::AddConnection { consumer_device: 1336, consumer_binding: 1005, provider_device: 984, provider_binding: 2000, class: "HDMI".into(), consumer_name: String::new() }));
        // Every removal comes before every addition.
        let last_rm = ops.iter().rposition(|o| matches!(o, Op::RemoveConnection { .. })).unwrap();
        let first_add = ops.iter().position(|o| matches!(o, Op::AddConnection { .. })).unwrap();
        assert!(last_rm < first_add);
    }

    #[test]
    fn override_leaves_a_connection_behind() {
        let (p, cat) = sony();
        let mut o = Overrides::new();
        o.insert((989, 1), None);
        o.insert((990, 1004), Some((1336, 1004)));
        let plan = plan(&p, &cat, 989, 1335, &o).unwrap();
        assert_eq!(target(&plan, 989, 1), None);
        assert_eq!(target(&plan, 990, 1004), Some((1336, 1004, Confidence::Chosen)));
        // VIDEO (1004) is taken by the override, so nothing else is guessed onto it.
        assert_eq!(plan.mappings.iter().filter(|m| m.to.as_ref().is_some_and(|t| t.owner == 1336 && t.id == 1004)).count(), 1);
        assert_eq!(left_behind(&plan).count(), 1);
    }

    #[test]
    fn auto_bound_target_only_drops_the_old_binding() {
        let (mut p, cat) = sony();
        bind(&mut p, 1336, 3006, 1009, 4002, "DIGITAL_OPTICAL");
        let plan = plan(&p, &cat, 989, 1335, &Overrides::new()).unwrap();
        let m = plan.mappings.iter().find(|m| m.from.id == 3006).unwrap();
        assert!(m.already);
        let ops = ops(&plan);
        assert!(!ops.iter().any(|o| matches!(o, Op::AddConnection { consumer_binding: 3006, .. })));
    }

    #[test]
    fn names() {
        assert!(similar("CD", "SA-CD/CD"));
        assert!(similar("AM", "AM Antenna"));
        assert!(!similar("CD", "VIDEO"));
        assert!(!similar("TV Out", "Main Zone Video Out"));
    }

    #[test]
    fn refuses_non_devices() {
        let (p, cat) = sony();
        assert!(plan(&p, &cat, 990, 1335, &Overrides::new()).unwrap_err().contains("proxy"));
        assert!(plan(&p, &cat, 989, 989, &Overrides::new()).is_err());
    }
}
