//! The handover check: what is unfinished in a project before it goes to the homeowner. Each
//! check is a pure judgment over the project, its drivers' definitions and two live reads the
//! caller makes (the controller's driver files, keypads' buttons), and says what it found with
//! where to go to fix each finding.
//!
//! What it is not: the controller's health (that is `c4-doctor`), and not a fixer. The one
//! finding that carries a change (an unused driver file) carries it as an [`Op`] to propose.
//!
//! What counts as unfinished is openComposer's own judgment:
//! - network address: a device whose driver has a network connection and no address
//!   (never identified, or identified without an address). Control4's own and built-in
//!   drivers are left out, as in Doctor's devices check.
//! - control connection: a device that can only be controlled over a wire (IR, serial, relay,
//!   contact) with none of those inputs connected and no network identity.
//! - room sources: a room whose navigators list no Watch and no Listen source.
//! - removed devices: a programming line (or a device it names) that is no longer in the project.
//! - empty programming: an event where no line runs (no lines, or only comments and turned-off
//!   lines), and If, While or Else lines with nothing inside. Events an agent made for its own
//!   use (the Scheduler's update events) are left out: they are empty by design.
//! - unused driver files: `.c4z` files on the controller that no device runs. Firmware's `.c4i`
//!   files are always there and are left out.
//! - keypad buttons: a button with no programming on any of its events and no button link.

use std::collections::{BTreeMap, BTreeSet};

use c4_doctor::{Check, Fix, Status};
use c4_project::catalog::Catalog;
use c4_project::{CodeItem, ItemKind, Project};
use serde::Serialize;

use crate::keypad::{KeypadButton, button_events};
use crate::program::{SYSTEM_DEVICE, kind};
use crate::Op;

/// Every check, in the order the page shows them: id and title.
pub const CHECKS: &[(&str, &str)] = &[
    ("network_address", "Network addresses"),
    ("control_inputs", "Control connections"),
    ("room_sources", "Room sources"),
    ("removed_devices", "Programming on removed devices"),
    ("empty_programming", "Empty programming"),
    ("unused_drivers", "Unused driver files"),
    ("keypad_buttons", "Keypad buttons"),
];

/// Input classes a device is controlled through when it isn't on the network.
const WIRED_CONTROL: [&str; 4] = ["IR_OUT", "RS_232", "RELAY", "CONTACT_SENSOR"];
/// How many findings a check repeats in its `detail` lines; all of them are in `findings`.
const DETAIL_LINES: usize = 12;

/// An event in programming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EventRef {
    pub device: u32,
    pub event: u32,
}

/// Where a finding is fixed: an app page, an item in Design (and its inspector tab), or an
/// event in Programming.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Jump {
    pub label: String,
    pub view: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<EventRef>,
}

impl Jump {
    fn item(label: &str, id: u32, tab: &str) -> Self {
        Self { label: label.into(), view: "design".into(), item: Some(id), tab: Some(tab.into()), event: None }
    }
    fn event(device: u32, event: u32) -> Self {
        Self { label: "Open in Programming".into(), view: "programming".into(), item: None, tab: None, event: Some(EventRef { device, event }) }
    }
    fn view(label: &str, view: &str) -> Self {
        Self { label: label.into(), view: view.into(), item: None, tab: None, event: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    /// Stable across runs: the check id and what it is about.
    pub key: String,
    /// The items it is about, the main one first.
    pub items: Vec<u32>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<Jump>,
    /// A change that fixes it, to propose (approved like any other).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<Op>,
}

/// A Doctor-shaped check (id, title, status, summary, detail, fix) with every finding.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProjectCheck {
    #[serde(flatten)]
    pub check: Check,
    pub findings: Vec<Finding>,
}

/// A keypad proxy's buttons, each with its button link connection id when it has one.
pub type KeypadRead = Result<Vec<(KeypadButton, Option<u32>)>, String>;

/// What the checks judge.
pub struct Inputs<'a> {
    pub project: &'a Project,
    pub catalog: &'a Catalog,
    /// The controller's driver file names, or why they couldn't be read.
    pub driver_files: Result<Vec<String>, String>,
    /// Keypad proxy id → its buttons.
    pub keypads: BTreeMap<u32, KeypadRead>,
    /// Devices the installer told Doctor to ignore.
    pub ignored: BTreeSet<u32>,
    /// Events another agent made for itself (device, event), left out of empty programming.
    pub system_events: BTreeSet<(u32, u32)>,
}

/// The Scheduler entries an agent made (Update Manager's update events), as (agent, event).
pub fn system_events(agents: &crate::agents::AgentState) -> BTreeSet<(u32, u32)> {
    agents.schedules.iter().flat_map(|(a, entries)| entries.iter().filter(|e| e.creator != 0 || e.hidden).map(move |e| (*a, e.id))).collect()
}

pub fn title(id: &str) -> String {
    CHECKS.iter().find(|(i, _)| *i == id).map(|(_, t)| t.to_string()).unwrap_or_else(|| id.to_string())
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn finish(id: &str, bad: Status, findings: Vec<Finding>, pass: &str, found: impl FnOnce(usize) -> String, fix: Option<Fix>) -> ProjectCheck {
    let n = findings.len();
    let mut detail: Vec<String> = findings.iter().take(DETAIL_LINES).map(|f| f.text.clone()).collect();
    if n > DETAIL_LINES {
        detail.push(format!("And {} more.", n - DETAIL_LINES));
    }
    let (status, summary) = if n == 0 { (Status::Pass, pass.to_string()) } else { (bad, found(n)) };
    ProjectCheck {
        check: Check { id: id.into(), title: title(id), status, summary, detail, fix: if n == 0 { None } else { fix } },
        findings,
    }
}

fn skipped(id: &str, why: impl Into<String>) -> ProjectCheck {
    ProjectCheck {
        check: Check { id: id.into(), title: title(id), status: Status::Skip, summary: why.into(), detail: vec![], fix: None },
        findings: vec![],
    }
}

/// Every check asked for (all when `only` is empty), in the page's order.
pub fn run(i: &Inputs, only: &[String]) -> Vec<ProjectCheck> {
    let want = |id: &str| only.is_empty() || only.iter().any(|o| o == id);
    let events = event_names(i);
    let mut out = Vec::new();
    for (id, _) in CHECKS.iter().copied() {
        if !want(id) {
            continue;
        }
        out.push(match id {
            "network_address" => network_address(i),
            "control_inputs" => control_inputs(i),
            "room_sources" => room_sources(i.project),
            "removed_devices" => removed_devices(i.project, &events),
            "empty_programming" => empty_programming(i.project, &events, &i.system_events),
            "unused_drivers" => unused_drivers(i),
            _ => keypad_buttons(i),
        });
    }
    out
}

/// The worst status of the checks that ran.
pub fn overall(checks: &[ProjectCheck]) -> Status {
    checks.iter().map(|c| c.check.status).filter(|s| *s != Status::Skip).max().unwrap_or(Status::Pass)
}

/// Event names from the drivers, keypads' buttons and project variables.
fn event_names(i: &Inputs) -> BTreeMap<(u32, u32), String> {
    let mut out = BTreeMap::new();
    for (d, info) in &i.catalog.devices {
        for (e, n) in &info.events {
            out.insert((*d, *e), n.clone());
        }
    }
    for (proxy, read) in &i.keypads {
        if let Ok(buttons) = read {
            let b: Vec<KeypadButton> = buttons.iter().map(|(b, _)| b.clone()).collect();
            for (e, n) in button_events(&b) {
                out.insert((*proxy, e), n);
            }
        }
    }
    for v in &i.project.variables {
        if let Some(n) = crate::program::variable_event_name(i.project, v.device, v.id) {
            out.insert((v.device, v.id), n);
        }
    }
    out
}

fn event_label(p: &Project, names: &BTreeMap<(u32, u32), String>, d: u32, e: u32) -> String {
    let event = names.get(&(d, e)).cloned().unwrap_or_else(|| format!("event {e}"));
    if d == crate::program::VARIABLES_AGENT && p.item(d).is_none() {
        return event;
    }
    format!("{} › {event}", p.path(d))
}

fn events(p: &Project) -> impl Iterator<Item = (u32, u32, &Vec<CodeItem>)> {
    p.programming.iter().filter_map(|(k, code)| {
        let (d, e) = k.split_once(':')?;
        Some((d.parse().ok()?, e.parse().ok()?, code))
    })
}

/// Drivers that are Control4's own or built in: their network identity is the system's job.
fn own_driver(p: &Project, id: u32) -> bool {
    p.item(id).and_then(|it| it.driver.as_deref()).is_none_or(|d| d.to_ascii_lowercase().starts_with("control4_") || c4_project::c4p::is_builtin_driver(d))
}

fn network_address(i: &Inputs) -> ProjectCheck {
    let p = i.project;
    let mut findings = Vec::new();
    for (id, d) in &i.catalog.devices {
        let is_device = p.item(*id).is_some_and(|it| it.kind == ItemKind::Device);
        if !is_device || i.ignored.contains(id) || own_driver(p, *id) || !d.connections.iter().any(|c| c.conn_type == 4) {
            continue;
        }
        let bound: Vec<_> = p.network_bindings.iter().filter(|b| b.device == *id).collect();
        let why = if bound.is_empty() {
            "has never been identified, so it has no network address"
        } else if bound.iter().all(|b| b.address.trim().is_empty()) {
            "is identified but has no network address"
        } else {
            continue;
        };
        findings.push(Finding {
            key: format!("network_address:{id}"),
            items: vec![*id],
            text: format!("{} {why}.", p.path(*id)),
            jump: Some(Jump::item("Identify", *id, "network")),
            op: None,
        });
    }
    finish(
        "network_address",
        Status::Warn,
        findings,
        "Every network device has an address.",
        |n| format!("{} without a network address: they can't be controlled until they're identified.", plural(n, "device", "devices")),
        Some(Fix::view("Open Network", "network", None)),
    )
}

fn control_inputs(i: &Inputs) -> ProjectCheck {
    let p = i.project;
    let mut findings = Vec::new();
    for it in p.items.values().filter(|it| it.kind == ItemKind::Device) {
        if i.ignored.contains(&it.id) {
            continue;
        }
        // The device and its proxies: a driver can list its wired input on either.
        let owners: Vec<u32> = std::iter::once(it.id)
            .chain(it.children.iter().copied().filter(|c| p.item(*c).is_some_and(|x| x.kind == ItemKind::Proxy)))
            .collect();
        let mut wired: Vec<(u32, u32, &str)> = Vec::new();
        let mut networked = false;
        for o in &owners {
            let Some(d) = i.catalog.devices.get(o) else { continue };
            networked |= d.connections.iter().any(|c| c.conn_type == 4);
            for c in d.connections.iter().filter(|c| c.consumer && c.conn_type == 1) {
                if let Some(class) = c.classes.iter().find(|k| WIRED_CONTROL.contains(&k.as_str())) {
                    wired.push((*o, c.id, class.as_str()));
                }
            }
        }
        if wired.is_empty() || networked || p.network_bindings.iter().any(|b| b.device == it.id) {
            continue;
        }
        let connected = wired.iter().any(|(o, c, _)| p.bindings.iter().any(|b| b.consumer_device == *o && b.consumer_binding == *c));
        if connected {
            continue;
        }
        let kinds: BTreeSet<&str> = wired.iter().map(|(_, _, k)| match *k {
            "IR_OUT" => "IR",
            "RS_232" => "serial",
            "RELAY" => "relay",
            _ => "contact",
        }).collect();
        let kinds: Vec<&str> = kinds.into_iter().collect();
        findings.push(Finding {
            key: format!("control_inputs:{}", it.id),
            items: vec![it.id],
            text: format!("{} has no {} connection, so nothing can control it.", p.path(it.id), kinds.join(" or ")),
            jump: Some(Jump::item("Connect", it.id, "connections")),
            op: None,
        });
    }
    finish(
        "control_inputs",
        Status::Warn,
        findings,
        "Every wired device has its control connection.",
        |n| format!("{} with no control connection.", plural(n, "device", "devices")),
        None,
    )
}

fn room_sources(p: &Project) -> ProjectCheck {
    let rooms: Vec<_> = p.items.values().filter(|it| it.kind == ItemKind::Room).collect();
    if rooms.is_empty() {
        return skipped("room_sources", "The project has no rooms.");
    }
    if p.rooms.is_empty() {
        return skipped("room_sources", "The project doesn't say what the rooms' navigators list.");
    }
    let shown = |room: u32, list: &str| p.rooms.get(&room).and_then(|r| r.lists.get(list)).is_some_and(|l| l.iter().any(|e| !e.hidden));
    let findings: Vec<Finding> = rooms
        .into_iter()
        .filter(|r| !p.rooms.get(&r.id).is_some_and(|l| l.hidden))
        .filter(|r| !shown(r.id, "OrderedWatchList") && !shown(r.id, "OrderedListenList"))
        .map(|r| Finding {
            key: format!("room_sources:{}", r.id),
            items: vec![r.id],
            text: format!("{} has no audio or video source to pick.", p.path(r.id)),
            jump: Some(Jump::item("Open the room", r.id, "connections")),
            op: None,
        })
        .collect();
    finish(
        "room_sources",
        Status::Warn,
        findings,
        "Every room has something to watch or listen to.",
        |n| format!("{} with nothing to watch or listen to. Leave a room that is meant to have none.", plural(n, "room", "rooms")),
        None,
    )
}

/// Ids a line's `#!` template names (`DEV:a,b`, `VNAME:d,v`, `VAR:d,v`, `RNAME:r`): the devices.
fn named_devices(display: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for tag in ["DEV:", "VNAME:", "VAR:", "RNAME:"] {
        for (at, _) in display.match_indices(tag) {
            // `COMP_VNAME:` is a VNAME too; any other prefix letter isn't this tag.
            if at > 0 && display[..at].ends_with(|c: char| c.is_ascii_alphanumeric()) {
                continue;
            }
            let rest = &display[at + tag.len()..];
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ',')).unwrap_or(rest.len());
            let ids: Vec<u32> = rest[..end].split(',').filter_map(|s| s.parse().ok()).collect();
            // A variable reference names its device first; DEV: lists devices.
            if tag == "DEV:" { out.extend(ids) } else { out.extend(ids.first()) }
        }
    }
    out
}

fn gone(p: &Project, id: u32) -> bool {
    id != 0 && id < SYSTEM_DEVICE && p.item(id).is_none()
}

fn walk<'a>(lines: &'a [CodeItem], out: &mut Vec<&'a CodeItem>) {
    for l in lines {
        out.push(l);
        walk(&l.expression, out);
        walk(&l.children, out);
    }
}

fn removed_devices(p: &Project, names: &BTreeMap<(u32, u32), String>) -> ProjectCheck {
    let mut findings = Vec::new();
    for (d, e, code) in events(p) {
        if gone(p, d) {
            if !code.is_empty() {
                findings.push(Finding {
                    key: format!("removed_devices:{d}:{e}"),
                    items: vec![d],
                    text: format!("{} on device #{d}, which is no longer in the project, still has programming.", names.get(&(d, e)).cloned().unwrap_or_else(|| format!("Event {e}"))),
                    jump: None,
                    op: None,
                });
            }
            continue;
        }
        let mut all = Vec::new();
        walk(code, &mut all);
        for l in all {
            let mut missing: Vec<u32> = std::iter::once(l.device).chain(named_devices(&l.display)).filter(|x| gone(p, *x)).collect();
            missing.sort_unstable();
            missing.dedup();
            if missing.is_empty() {
                continue;
            }
            let which = missing.iter().map(|m| format!("#{m}")).collect::<Vec<_>>().join(", ");
            let text = crate::program::code_text(l, p);
            findings.push(Finding {
                key: format!("removed_devices:{d}:{e}:{}", l.id),
                items: std::iter::once(d).chain(missing.iter().copied()).collect(),
                text: format!("{}: “{}” uses {which}, which is no longer in the project.", event_label(p, names, d, e), text.trim()),
                jump: Some(Jump::event(d, e)),
                op: None,
            });
        }
    }
    finish(
        "removed_devices",
        Status::Fail,
        findings,
        "No programming uses a device that was removed.",
        |n| format!("{} use a device that is no longer in the project; they do nothing when they run.", plural(n, "programming line", "programming lines")),
        None,
    )
}

/// A line that does something when its event fires.
fn runs(l: &CodeItem) -> bool {
    l.enabled && match l.kind {
        kind::COMMAND => true,
        kind::CONDITIONAL | kind::LOOP | kind::ELSE => l.children.iter().any(runs),
        _ => false,
    }
}

fn empty_programming(p: &Project, names: &BTreeMap<(u32, u32), String>, system: &BTreeSet<(u32, u32)>) -> ProjectCheck {
    let mut findings = Vec::new();
    for (d, e, code) in events(p) {
        if gone(p, d) || system.contains(&(d, e)) {
            continue;
        }
        let label = event_label(p, names, d, e);
        if !code.iter().any(runs) {
            let what = if code.is_empty() { "has no lines" } else { "has nothing that runs: only comments, empty blocks or turned-off lines" };
            findings.push(Finding {
                key: format!("empty_programming:{d}:{e}"),
                items: vec![d],
                text: format!("{label} {what}."),
                jump: Some(Jump::event(d, e)),
                op: None,
            });
            continue;
        }
        let mut all = Vec::new();
        walk(code, &mut all);
        for l in all.into_iter().filter(|l| crate::program::is_block(l.kind) && l.enabled && l.children.is_empty()) {
            let word = match l.kind { kind::CONDITIONAL => "If", kind::LOOP => "While", _ => "Else" };
            let text = if l.kind == kind::ELSE { String::new() } else { format!(" “{}”", crate::program::code_text(l, p).trim()) };
            findings.push(Finding {
                key: format!("empty_programming:{d}:{e}:{}", l.id),
                items: vec![d],
                text: format!("{label}: the {word}{text} has nothing inside it."),
                jump: Some(Jump::event(d, e)),
                op: None,
            });
        }
    }
    finish(
        "empty_programming",
        Status::Warn,
        findings,
        "Every programmed event does something.",
        |n| format!("{} that do nothing.", plural(n, "event or block", "events and blocks")),
        None,
    )
}

fn unused_drivers(i: &Inputs) -> ProjectCheck {
    let files = match &i.driver_files {
        Ok(f) => f,
        Err(e) => return skipped("unused_drivers", format!("Couldn't read the controller's driver files: {e}")),
    };
    let mut unused: Vec<&String> = files
        .iter()
        .filter(|f| crate::is_driver_file_name(f) && i.project.devices_running(f).next().is_none())
        .collect();
    unused.sort_by_key(|f| f.to_ascii_lowercase());
    unused.dedup_by_key(|f| f.to_ascii_lowercase());
    let findings = unused
        .into_iter()
        .map(|f| Finding {
            key: format!("unused_drivers:{}", f.to_ascii_lowercase()),
            items: vec![],
            text: format!("{f} is on the controller but no device uses it."),
            jump: Some(Jump::view("Open Drivers", "drivers")),
            op: Some(Op::RemoveDriverFile { filename: f.clone() }),
        })
        .collect();
    finish(
        "unused_drivers",
        Status::Warn,
        findings,
        "Every driver file on the controller is in use.",
        |n| format!("{} on the controller that no device uses. Delete them, or keep the ones you'll add a device for.", plural(n, "driver file", "driver files")),
        None,
    )
}

fn keypad_buttons(i: &Inputs) -> ProjectCheck {
    let p = i.project;
    if i.keypads.is_empty() {
        return finish("keypad_buttons", Status::Warn, vec![], "The project has no keypads with configurable buttons.", |_| String::new(), None);
    }
    let mut findings = Vec::new();
    let mut unread = Vec::new();
    for (proxy, read) in &i.keypads {
        let keypad = p.item(*proxy).and_then(|x| x.parent).filter(|d| p.item(*d).is_some_and(|x| x.kind == ItemKind::Device)).unwrap_or(*proxy);
        let buttons = match read {
            Ok(b) => b,
            Err(e) => {
                unread.push(format!("{}: {e}", p.path(keypad)));
                continue;
            }
        };
        for (b, link) in buttons {
            let events = button_events(std::slice::from_ref(b));
            let programmed = events.keys().any(|e| p.programming.get(&c4_project::event_key(*proxy, *e)).is_some_and(|c| c.iter().any(runs)));
            let linked = (*link).is_some_and(|c| {
                p.bindings.iter().any(|x| (x.provider_device == *proxy && x.provider_binding == c) || (x.consumer_device == *proxy && x.consumer_binding == c))
            });
            if programmed || linked {
                continue;
            }
            let name = if b.name.trim().is_empty() { format!("button {}", b.id) } else { format!("“{}”", b.name) };
            findings.push(Finding {
                key: format!("keypad_buttons:{proxy}:{}", b.id),
                items: vec![keypad, *proxy],
                text: format!("{} {name} has no programming and no button link, so pressing it does nothing.", p.path(keypad)),
                // Its Pressed event, where something is usually put.
                jump: Some(Jump::event(*proxy, 5000 + 100 * b.id + 1)),
                op: None,
            });
        }
    }
    let mut c = finish(
        "keypad_buttons",
        Status::Warn,
        findings,
        "Every keypad button does something.",
        |n| format!("{} that do nothing when pressed.", plural(n, "keypad button", "keypad buttons")),
        None,
    );
    if !unread.is_empty() {
        c.check.detail.extend(unread.iter().map(|u| format!("Couldn't read {u}")));
        if c.findings.is_empty() {
            c.check.status = Status::Skip;
            c.check.summary = format!("Couldn't read {}.", plural(unread.len(), "keypad", "keypads"));
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::catalog::{ConnectionDef, DeviceInfo};
    use c4_project::{Binding, Item, NetworkBinding, RoomListEntry, RoomLists};

    fn item(p: &mut Project, id: u32, name: &str, kind: ItemKind, parent: u32, driver: &str) {
        p.items.insert(id, Item { id, name: name.into(), kind, parent: Some(parent), children: vec![], driver: Some(driver.into()), properties: Default::default() });
        if let Some(par) = p.items.get_mut(&parent) {
            par.children.push(id);
        }
    }

    fn def(id: u32, name: &str, consumer: bool, t: u32, class: &str) -> ConnectionDef {
        ConnectionDef { id, name: name.into(), consumer, conn_type: t, classes: vec![class.into()] }
    }

    fn line(id: u32, kind: u32, device: u32, display: &str, children: Vec<CodeItem>) -> CodeItem {
        CodeItem { id, kind, device, display: display.into(), enabled: true, cmdcond: String::new(), children, expression: vec![] }
    }

    fn button(id: u32, name: &str) -> KeypadButton {
        KeypadButton { id, name: name.into(), slots: 1, led_behavior: 0, on_color: String::new(), off_color: String::new(), current_color: String::new(), engraving: String::new() }
    }

    /// A small house: a living room with a TV on the network and a cable box on IR, an empty
    /// garage, a keypad with three buttons and some programming.
    fn house() -> (Project, Catalog) {
        let mut p = Project::default();
        p.items.insert(1, Item { id: 1, name: "Home".into(), kind: ItemKind::Project, parent: None, children: vec![], driver: None, properties: Default::default() });
        item(&mut p, 10, "Living", ItemKind::Room, 1, "roomdevice.c4i");
        item(&mut p, 11, "Garage", ItemKind::Room, 1, "roomdevice.c4i");
        item(&mut p, 20, "TV", ItemKind::Device, 10, "sony_tv.c4z");
        item(&mut p, 21, "TV", ItemKind::Proxy, 20, "tv.c4i");
        item(&mut p, 30, "Cable", ItemKind::Device, 10, "cable_ir.c4i");
        item(&mut p, 31, "Cable", ItemKind::Proxy, 30, "satellite.c4i");
        item(&mut p, 40, "Projector", ItemKind::Device, 10, "proj_ir.c4i");
        item(&mut p, 50, "Keypad", ItemKind::Device, 10, "control4_keypad.c4i");
        item(&mut p, 51, "Keypad", ItemKind::Proxy, 50, "keypad_proxy.c4i");
        item(&mut p, 60, "Lamp", ItemKind::Device, 10, "light.c4z");
        let mut cat = Catalog::default();
        cat.devices.insert(20, DeviceInfo { id: 20, connections: vec![def(6001, "Network", true, 4, "TCP")], ..Default::default() });
        cat.devices.insert(30, DeviceInfo { id: 30, connections: vec![def(1, "IR", true, 1, "IR_OUT")], ..Default::default() });
        cat.devices.insert(40, DeviceInfo { id: 40, connections: vec![def(1, "IR", true, 1, "IR_OUT"), def(2, "Serial", true, 1, "RS_232")], ..Default::default() });
        cat.devices.insert(31, DeviceInfo { id: 31, events: BTreeMap::from([(1u32, "On".to_string())]), ..Default::default() });
        // The cable box's IR is wired; the projector's isn't.
        p.bindings.push(Binding { consumer_device: 30, consumer_binding: 1, provider_device: 5, provider_binding: 401, consumer_name: "IR".into(), classes: vec!["IR_OUT".into()] });
        // Keypad button 1's link goes to the lamp.
        p.bindings.push(Binding { consumer_device: 60, consumer_binding: 300, provider_device: 51, provider_binding: 303, consumer_name: "Toggle".into(), classes: vec!["BUTTON_LINK".into()] });
        let watch = RoomLists { hidden: false, lists: BTreeMap::from([("OrderedWatchList".to_string(), vec![RoomListEntry { device: 31, order: 0, hidden: false }])]) };
        p.rooms.insert(10, watch);
        p.rooms.insert(11, RoomLists::default());
        // Cable On: turns the lamp on, then an empty If; an event of a removed device; an
        // event that has only a comment; keypad button 2 Pressed.
        p.programming.insert("31:1".into(), vec![line(1, kind::COMMAND, 60, "Set Light On", vec![]), line(2, kind::CONDITIONAL, 60, "If NAME is on", vec![]), line(3, kind::COMMAND, 99, "Turn on NAME", vec![])]);
        p.programming.insert("98:4".into(), vec![line(1, kind::COMMAND, 60, "Set Light Off", vec![])]);
        p.programming.insert("21:7".into(), vec![line(1, kind::COMMENT, SYSTEM_DEVICE, "todo", vec![])]);
        p.programming.insert("51:5201".into(), vec![line(1, kind::COMMAND, 60, "Toggle NAME", vec![])]);
        (p, cat)
    }

    fn inputs<'a>(p: &'a Project, cat: &'a Catalog) -> Inputs<'a> {
        Inputs {
            project: p,
            catalog: cat,
            driver_files: Ok(vec!["sony_tv.c4z".into(), "old_thing.c4z".into(), "Light.C4Z".into(), "tv.c4i".into()]),
            keypads: BTreeMap::from([(51u32, Ok::<_, String>(vec![(button(1, "All Off"), Some(303)), (button(2, "Movie"), Some(306)), (button(3, "Spare"), Some(309))]))]),
            ignored: BTreeSet::new(),
            system_events: BTreeSet::new(),
        }
    }

    fn check<'a>(all: &'a [ProjectCheck], id: &str) -> &'a ProjectCheck {
        all.iter().find(|c| c.check.id == id).unwrap()
    }

    #[test]
    fn finds_what_is_unfinished() {
        let (p, cat) = house();
        let all = run(&inputs(&p, &cat), &[]);
        assert_eq!(all.len(), CHECKS.len());

        let net = check(&all, "network_address");
        assert_eq!(net.findings.iter().map(|f| f.items[0]).collect::<Vec<_>>(), vec![20]);
        assert_eq!(net.check.status, Status::Warn);
        assert_eq!(net.findings[0].jump.as_ref().unwrap().tab.as_deref(), Some("network"));

        let ctl = check(&all, "control_inputs");
        assert_eq!(ctl.findings.iter().map(|f| f.items[0]).collect::<Vec<_>>(), vec![40]);
        assert!(ctl.findings[0].text.contains("IR or serial"), "{}", ctl.findings[0].text);

        let rooms = check(&all, "room_sources");
        assert_eq!(rooms.findings.iter().map(|f| f.items[0]).collect::<Vec<_>>(), vec![11]);

        let gone = check(&all, "removed_devices");
        assert_eq!(gone.check.status, Status::Fail);
        let keys: Vec<&str> = gone.findings.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["removed_devices:31:1:3", "removed_devices:98:4"]);
        assert_eq!(gone.findings[0].jump.as_ref().unwrap().event, Some(EventRef { device: 31, event: 1 }));

        let empty = check(&all, "empty_programming");
        let keys: Vec<&str> = empty.findings.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["empty_programming:21:7", "empty_programming:31:1:2"]);

        let files = check(&all, "unused_drivers");
        assert_eq!(files.findings.len(), 1);
        assert_eq!(files.findings[0].op, Some(Op::RemoveDriverFile { filename: "old_thing.c4z".into() }));

        // Button 1 is linked, button 2 programmed, button 3 does nothing.
        let keys = check(&all, "keypad_buttons");
        assert_eq!(keys.findings.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), vec!["keypad_buttons:51:3"]);
        assert_eq!(keys.findings[0].jump.as_ref().unwrap().event, Some(EventRef { device: 51, event: 5301 }));

        assert_eq!(overall(&all), Status::Fail);
    }

    #[test]
    fn a_finished_project_passes() {
        let (mut p, cat) = house();
        p.network_bindings.push(NetworkBinding { device: 20, binding: 6001, address_type: 1, address: "192.168.1.40".into(), uuid: String::new(), search_type: String::new(), status: "online".into() });
        p.bindings.push(Binding { consumer_device: 40, consumer_binding: 2, provider_device: 5, provider_binding: 1, consumer_name: "Serial".into(), classes: vec!["RS_232".into()] });
        p.rooms.get_mut(&11).unwrap().hidden = true;
        p.programming.clear();
        let mut i = inputs(&p, &cat);
        i.driver_files = Ok(vec!["sony_tv.c4z".into(), "light.c4z".into()]);
        i.keypads = BTreeMap::from([(51u32, Ok::<_, String>(vec![(button(1, "All Off"), Some(303))]))]);
        let all = run(&i, &[]);
        for c in &all {
            assert_eq!(c.check.status, Status::Pass, "{}: {:?}", c.check.id, c.findings);
        }
    }

    #[test]
    fn says_what_it_could_not_read() {
        let (p, cat) = house();
        let mut i = inputs(&p, &cat);
        i.driver_files = Err("the web API didn't answer".into());
        i.keypads = BTreeMap::from([(51u32, Err::<Vec<(KeypadButton, Option<u32>)>, String>("it didn't answer in time".into()))]);
        let all = run(&i, &["unused_drivers".into(), "keypad_buttons".into()]);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|c| c.check.status == Status::Skip));
        assert_eq!(overall(&all), Status::Pass);
    }

    #[test]
    fn leaves_out_events_an_agent_made_for_itself() {
        let (p, cat) = house();
        let mut i = inputs(&p, &cat);
        i.system_events = BTreeSet::from([(21u32, 7u32)]);
        let all = run(&i, &["empty_programming".into()]);
        assert_eq!(all[0].findings.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), vec!["empty_programming:31:1:2"]);
    }

    #[test]
    fn reads_the_devices_a_template_names() {
        assert_eq!(named_devices(r#"#!"Set {a} to {b}";a="VNAME:12,3";b="DEV:7,8""#), vec![7, 8, 12]);
        assert_eq!(named_devices(r#"#!"{x}";x="COMP_VNAME:5,1""#), vec![5]);
        assert!(named_devices("Turn on NAME").is_empty());
    }
}
