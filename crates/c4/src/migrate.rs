//! Planning a project move from one controller to another: an upgrade (an HC-800 to an EA-5 or
//! a CORE) or a like-for-like replacement.
//!
//! Pure: it takes the source project, what was read from the target controller, and the
//! connection definitions of both controller models, and returns a plan the person reads before
//! anything is written. Nothing here talks to a Director; `app/` reads both sides, shows the plan
//! and applies it step by step through the normal approvals.
//!
//! What a move is, as seen on the Virtual Directors (3.3.3 to 4.3.0):
//! - `Download` of the source project keeps every item id, the programming and the network
//!   identities. Director clears the target first.
//! - A device whose driver file the target lacks loads as an empty stub and loses its
//!   connections, so driver files go on the target before the project does.
//! - The project's controller device keeps its old model. A device for the new model is added,
//!   the wiring moves onto it with the driver-swap planner ([`crate::swap`]), and the
//!   controller's network identity moves to it.
//!
//! Not here: the Zigbee mesh, Z-Wave, licences and account registration, which no project
//! change can move. They become the checklist.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::dialect::Version;
use crate::director::{Catalog, ConnectionDef, DeviceInfo};
use crate::model::{Item, ItemKind, Project};
use crate::ops::Op;
use crate::swap;

/// The proxy every controller driver has; how a controller device is told apart.
pub const CONTROLLER_PROXY: &str = "controller.c4i";

/// What was read from the controller the project moves to.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TargetFacts {
    /// The Director's name (what the person types to confirm an overwrite).
    pub name: String,
    pub address: String,
    pub version: String,
    /// The controller model's driver file, e.g. `control4_ea5.c4i`. `None` when it couldn't be
    /// read (a Virtual Director has no model) and wasn't chosen.
    pub model: Option<String>,
    /// The SDDP USN the controller announces, `c4:control4_ea5-<host>`: what its network
    /// identity in the project must be. Empty when unknown.
    pub usn: String,
    /// `c4:control4_ea5`.
    pub search_type: String,
    pub project: String,
    /// Devices in its project other than its own controller and that controller's proxies.
    pub devices: usize,
}

/// One controller model's connections, from its driver file or a device running it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelDef {
    pub driver: String,
    /// The driver's own name, e.g. "Control4 EA-5".
    pub name: String,
    pub connections: Vec<ConnectionDef>,
}

impl ModelDef {
    pub fn from_info(driver: &str, info: &DeviceInfo) -> Self {
        ModelDef { driver: driver.into(), name: info.driver_name.clone(), connections: info.connections.clone() }
    }

    /// From a driver file's bytes (`.c4i` document or `.c4z` zip).
    pub fn from_driver_file(driver: &str, bytes: &[u8]) -> Option<Self> {
        let xml = crate::drivers::driver_xml(driver, bytes)?;
        let doc = roxmltree::Document::parse_with_options(&xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).ok()?;
        let dd = doc.descendants().find(|n| n.has_tag_name("devicedata"))?;
        Some(Self::from_info(driver, &crate::director::device_info_from_devicedata(0, dd)))
    }

    /// The network connection (type 4) a controller's identity binds to, e.g. 6001.
    pub fn network_binding(&self) -> Option<u32> {
        self.connections.iter().find(|c| c.conn_type == 4).map(|c| c.id)
    }
}

/// Everything the planner needs. Built by the app from the two controllers.
#[derive(Clone, Debug, Default)]
pub struct Input<'a> {
    pub source: Option<&'a Project>,
    /// "live Camellia (192.168.1.172)" or "backup Camellia 2026-12-25 backup.c4p".
    pub source_label: String,
    pub source_version: String,
    /// The source's controller device, when known (a live Director's own device id).
    pub source_controller: Option<u32>,
    /// The old controller's IP address, when known: device settings holding it are rebound.
    pub source_address: Option<String>,
    pub target: TargetFacts,
    /// The old and new controller models' connections.
    pub old_model: Option<ModelDef>,
    pub new_model: Option<ModelDef>,
    /// Port choices: old connection id → new connection id, or `None` to leave it on the old
    /// controller device.
    pub ports: BTreeMap<u32, Option<u32>>,
    /// Custom driver files, as the app found them (on the target already, to upload, missing).
    pub drivers: Vec<DriverUpload>,
    /// Why the target's driver files couldn't be checked, when they couldn't.
    pub drivers_unchecked: Option<String>,
    /// The old model's connections were worked out from its wiring, not read from its driver.
    pub old_model_inferred: bool,
    /// Tuners whose channel lists will be copied.
    pub channels: Vec<ChannelList>,
    /// Why channel lists can't be copied (a backup source), when they can't.
    pub channels_note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsVerdict {
    Same,
    /// The target runs a newer OS: Director upgrades the project as it loads it.
    Upgrade,
    /// The target runs an older OS: refused.
    Older,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OsCheck {
    pub from: String,
    pub to: String,
    pub verdict: OsVerdict,
    /// What changes, for the person to read.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ControllerSwap {
    pub device: u32,
    pub name: String,
    pub room: u32,
    pub from_driver: String,
    pub from_model: String,
    pub to_driver: String,
    pub to_model: String,
    /// What the added device is called: the new driver's own name.
    pub to_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortStatus {
    /// Same port on the new model.
    Same,
    /// A different port that means the same thing (or one the person chose).
    Moved,
    /// A guess by kind alone: applied, but check it.
    Check,
    /// Nothing free fits: left on the old controller device until reassigned.
    Reassign,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PortOption {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PortMove {
    /// "IR", "Serial", "Relay", "Contact", "Audio", "Video", "HDMI"…
    pub kind: String,
    pub from_id: u32,
    pub from_name: String,
    /// What it's wired to: "Hisense TV › IR Sensor".
    pub links: Vec<String>,
    pub to_id: Option<u32>,
    pub to_name: Option<String>,
    pub status: PortStatus,
    pub reason: String,
    /// The suggestion for a port that doesn't fit (it may already be in use).
    pub suggestion: Option<PortOption>,
    /// Every new port of the same kind, to choose from.
    pub options: Vec<PortOption>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rebind {
    pub device: u32,
    pub name: String,
    /// "network identity" or "setting “IP Address”".
    pub what: String,
    pub from: String,
    pub to: String,
    /// Done by the move (false: listed for the person to do).
    pub automatic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverState {
    /// The target already has it.
    OnTarget,
    /// Uploaded before the project is loaded.
    Upload,
    /// Not on the target and no copy was found: its devices load without their connections.
    Missing,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DriverUpload {
    pub filename: String,
    pub devices: usize,
    pub state: DriverState,
    /// Where the file comes from ("the backup", "the old controller", "the library").
    pub from: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ChannelList {
    pub device: u32,
    pub name: String,
    pub channels: Vec<c4_media::Channel>,
}

/// A thing the move can't do by itself, and what to do about it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Check {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub todo: String,
    /// openComposer can't check this one (needs hardware it hasn't been tried on).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untested: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Plan {
    pub source_label: String,
    pub source_project: String,
    pub target: TargetFacts,
    pub os: OsCheck,
    /// Why the move can't go ahead. Nothing is written while this is set.
    pub refused: Option<String>,
    /// Warnings that don't stop the move.
    pub warnings: Vec<String>,
    /// Type this (the target's name) to overwrite its project. `None` when the target is empty.
    pub confirm_name: Option<String>,
    pub controller: Option<ControllerSwap>,
    pub ports: Vec<PortMove>,
    pub rebinds: Vec<Rebind>,
    pub drivers: Vec<DriverUpload>,
    pub channels: Vec<ChannelList>,
    pub checklist: Vec<Check>,
    /// The steps the move takes, in order, as the progress list shows them.
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Backup,
    Upload,
    Load,
    AddController,
    Rewire,
    Identity,
    Addresses,
    Channels,
    Refresh,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    pub title: String,
}

impl Plan {
    pub fn can_apply(&self) -> bool {
        self.refused.is_none()
    }
}

/// The OS version a project file was saved by: its root item's `majorversion`… attributes.
pub fn project_version(xml: &str) -> Option<Version> {
    let start = xml.find("<systemitems>")?;
    let tail = &xml[start..];
    let item = tail.find("<item ")?;
    let tag_end = tail[item..].find('>')? + item;
    let tag = &tail[item..tag_end];
    let attr = |name: &str| -> Option<u32> {
        let key = format!("{name}=\"");
        let i = tag.find(&key)? + key.len();
        tag[i..].split('"').next()?.parse().ok()
    };
    Some(Version { major: attr("majorversion")?, minor: attr("minorversion")?, patch: attr("buildnumber").unwrap_or(0), build: attr("buildrevision").unwrap_or(0) })
}

/// Whether a device is a controller: controller drivers all carry the `controller.c4i` proxy.
pub fn is_controller(p: &Project, device: u32) -> bool {
    p.items.get(&device).is_some_and(|i| {
        i.kind == ItemKind::Device
            && i.children.iter().any(|c| p.items.get(c).and_then(|x| x.driver.as_deref()).is_some_and(|d| d.eq_ignore_ascii_case(CONTROLLER_PROXY)))
    })
}

/// The project's primary controller: `hint` when it's a controller, else the one whose identity
/// is the loopback address (how a controller exports itself), else the lowest-numbered one.
pub fn primary_controller(p: &Project, hint: Option<u32>) -> Option<u32> {
    if let Some(h) = hint.filter(|h| is_controller(p, *h)) {
        return Some(h);
    }
    let controllers: Vec<u32> = p.items.values().filter(|i| is_controller(p, i.id)).map(|i| i.id).collect();
    controllers
        .iter()
        .copied()
        .find(|c| p.network_bindings.iter().any(|n| n.device == *c && n.address == "127.0.0.1"))
        .or_else(|| controllers.first().copied())
}

/// The USN a controller announces over SDDP: `<type>-<host>`.
pub fn controller_usn(search_type: &str, host: &str) -> String {
    if search_type.is_empty() || host.is_empty() { String::new() } else { format!("{search_type}-{host}") }
}

/// "EA-5" from "Control4 EA-5"; the driver file when there's no name.
fn model_label(m: &ModelDef) -> String {
    let n = m.name.trim();
    if n.is_empty() { m.driver.clone() } else { n.strip_prefix("Control4 ").unwrap_or(n).to_string() }
}

fn compare_os(from: &str, to: &str) -> OsCheck {
    let (a, b) = (Version::parse(from), Version::parse(to));
    let mut notes = Vec::new();
    let verdict = match (a, b) {
        (Some(a), Some(b)) => {
            let (ak, bk) = ((a.major, a.minor, a.patch), (b.major, b.minor, b.patch));
            if bk < ak {
                OsVerdict::Older
            } else if bk == ak {
                OsVerdict::Same
            } else {
                notes.push(format!(
                    "The new controller upgrades the project to OS {} as it loads it. It can't go back onto OS {} afterwards; the backups taken first can.",
                    short(b),
                    short(a)
                ));
                if a.major < 4 && b.major >= 4 {
                    notes.push("OS 4 drops the controllers' UI Device (on-screen navigator) proxy and its room connections; they are listed after the load.".into());
                    notes.push("Drivers OS 4 no longer allows don't load: their devices stay in the project without their connections.".into());
                    notes.push("Touch screens and remotes need OS 4 firmware to talk to the new controller.".into());
                    notes.push("openComposer needs a 2048-bit client certificate for OS 4.2 and later.".into());
                }
                OsVerdict::Upgrade
            }
        }
        _ => {
            notes.push("One of the OS versions couldn't be read, so the versions weren't compared.".into());
            OsVerdict::Unknown
        }
    };
    OsCheck { from: from.into(), to: to.into(), verdict, notes }
}

fn short(v: Version) -> String {
    format!("{}.{}.{}", v.major, v.minor, v.patch)
}

/// What kind of port a connection is, for people.
pub fn port_kind(c: &ConnectionDef) -> String {
    let has = |k: &str| c.classes.iter().any(|x| x.eq_ignore_ascii_case(k));
    if has("IR_OUT") {
        "IR".into()
    } else if has("RS_232") {
        "Serial".into()
    } else if has("RELAY") {
        "Relay".into()
    } else if has("CONTACT_SENSOR") {
        "Contact".into()
    } else if has("HDMI") {
        "HDMI".into()
    } else if c.conn_type == 6 {
        "Audio".into()
    } else if c.conn_type == 5 {
        "Video".into()
    } else if c.conn_type == 7 {
        "Room".into()
    } else {
        c.classes.first().cloned().unwrap_or_else(|| "Other".into())
    }
}

/// A free id for a planned device: past every item.
fn planned_id(p: &Project) -> u32 {
    p.items.keys().copied().filter(|k| *k < 100_000).max().unwrap_or(0).max(p.next_item_id) + 1
}

/// The swap planner's view: the source project with the new controller added as `new`, and a
/// catalog holding both models' connections. The old controller proxy gets the audio, video and
/// room connections too, as Director lists them there.
pub fn swap_basis(p: &Project, old: u32, new: u32, old_model: &ModelDef, new_model: &ModelDef) -> (Project, Catalog) {
    let mut q = p.clone();
    let parent = p.items.get(&old).and_then(|i| i.parent);
    q.items.insert(new, Item { id: new, name: new_model.name.clone(), kind: ItemKind::Device, parent, children: vec![], driver: Some(new_model.driver.clone()), properties: Default::default() });
    if let Some(par) = parent.and_then(|x| q.items.get_mut(&x)) {
        par.children.push(new);
    }
    let mut cat = Catalog::default();
    let info = |id: u32, m: &ModelDef, conns: Vec<ConnectionDef>| DeviceInfo { id, connections: conns, driver_name: m.name.clone(), ..Default::default() };
    cat.devices.insert(old, info(old, old_model, old_model.connections.clone()));
    let av = |m: &ModelDef| -> Vec<ConnectionDef> { m.connections.iter().filter(|c| matches!(c.conn_type, 5..=7)).cloned().collect() };
    // The new device gets its own controller proxies, as Director adds them, so a connection
    // repeated on device and proxy matches on both sides.
    for (i, proxy) in controller_proxies(p, old).into_iter().enumerate() {
        cat.devices.insert(proxy, info(proxy, old_model, av(old_model)));
        let np = new + 1 + i as u32;
        q.items.insert(np, Item { id: np, name: p.name_of(proxy), kind: ItemKind::Proxy, parent: Some(new), children: vec![], driver: Some(CONTROLLER_PROXY.into()), properties: Default::default() });
        if let Some(n) = q.items.get_mut(&new) {
            n.children.push(np);
        }
        cat.devices.insert(np, info(np, new_model, av(new_model)));
    }
    cat.devices.insert(new, info(new, new_model, new_model.connections.clone()));
    (q, cat)
}

/// A controller device's `controller.c4i` proxies.
fn controller_proxies(p: &Project, device: u32) -> Vec<u32> {
    p.items
        .get(&device)
        .map(|i| i.children.iter().copied().filter(|c| p.items.get(c).and_then(|x| x.driver.as_deref()).is_some_and(|d| d.eq_ignore_ascii_case(CONTROLLER_PROXY))).collect())
        .unwrap_or_default()
}

/// Port choices as swap overrides, for the old device and its proxies alike (a port id means
/// the same connection on either). Every new connection is on the new device itself.
pub fn swap_overrides(p: &Project, old: u32, new: u32, ports: &BTreeMap<u32, Option<u32>>) -> swap::Overrides {
    let mut owners = vec![old];
    owners.extend(controller_proxies(p, old));
    owners.iter().flat_map(|o| ports.iter().map(move |(from, to)| ((*o, *from), to.map(|t| (new, t))))).collect()
}

/// Turn a swap plan into the person's port list.
pub fn port_moves(plan: &swap::SwapPlan, new_model: &ModelDef) -> Vec<PortMove> {
    let all = plan.mappings.iter().map(|m| {
            let def = ConnectionDef { id: m.from.id, name: m.from.name.clone(), consumer: m.from.consumer, conn_type: m.from.conn_type, classes: m.from.classes.clone() };
            let kind = port_kind(&def);
            let options: Vec<PortOption> = new_model
                .connections
                .iter()
                .filter(|n| n.consumer == m.from.consumer && n.conn_type == m.from.conn_type && n.classes.iter().any(|k| m.links.iter().any(|l| &l.class == k)))
                .map(|n| PortOption { id: n.id, name: n.name.clone() })
                .collect();
            let status = match (m.to.as_ref(), m.confidence) {
                (None, _) => PortStatus::Reassign,
                (Some(_), Some(swap::Confidence::Same)) => PortStatus::Same,
                (Some(_), Some(swap::Confidence::Guess)) => PortStatus::Check,
                (Some(_), _) => PortStatus::Moved,
            };
            // A port that doesn't fit is offered the first one of its kind: sharing an IR output
            // or a relay is often fine, sharing a serial port isn't, so the person decides.
            let suggestion = if m.to.is_none() { options.first().cloned() } else { None };
            PortMove {
                kind,
                from_id: m.from.id,
                from_name: m.from.name.clone(),
                links: m.links.iter().map(|l| l.label.clone()).collect(),
                to_id: m.to.as_ref().map(|t| t.id),
                to_name: m.to.as_ref().map(|t| t.name.clone()),
                status,
                reason: m.reason.clone(),
                suggestion,
                options,
            }
        });
    // A port repeated on the device and its proxy is one row: a choice applies to both.
    let mut out: Vec<PortMove> = Vec::new();
    for m in all {
        match out.iter_mut().find(|o| o.from_id == m.from_id) {
            Some(o) => {
                o.links.extend(m.links);
                if o.to_id.is_none() && m.to_id.is_some() {
                    (o.to_id, o.to_name, o.status, o.reason, o.suggestion) = (m.to_id, m.to_name, m.status, m.reason, m.suggestion);
                }
            }
            None => out.push(m),
        }
    }
    out
}

/// Plan the move. Never fails: what stops it goes in `refused`.
pub fn plan(input: &Input) -> Plan {
    let target = input.target.clone();
    let os = compare_os(&input.source_version, &target.version);
    let mut refused = None;
    let mut warnings = Vec::new();
    if os.verdict == OsVerdict::Older {
        refused = Some(format!(
            "{} runs OS {}, older than the project's OS {}. A project can't be loaded onto an older OS: update the new controller to OS {} or later first.",
            target.name,
            target.version,
            input.source_version,
            input.source_version
        ));
    }
    let Some(p) = input.source else {
        return Plan {
            source_label: input.source_label.clone(),
            source_project: String::new(),
            target,
            os,
            refused: Some(refused.unwrap_or_else(|| "the source project couldn't be read".into())),
            warnings,
            confirm_name: None,
            controller: None,
            ports: vec![],
            rebinds: vec![],
            drivers: vec![],
            channels: vec![],
            checklist: vec![],
            steps: vec![],
        };
    };
    let confirm_name = (target.devices > 0).then(|| target.name.clone());

    let old = primary_controller(p, input.source_controller);
    let mut controller = None;
    let mut ports = Vec::new();
    let mut code_lines = 0;
    if let Some(old) = old {
        let it = &p.items[&old];
        let from_driver = it.driver.clone().unwrap_or_default();
        let old_model = input.old_model.clone().unwrap_or_else(|| ModelDef { driver: from_driver.clone(), ..Default::default() });
        match &input.new_model {
            Some(new_model) if !new_model.driver.eq_ignore_ascii_case(&from_driver) => {
                controller = Some(ControllerSwap {
                    device: old,
                    name: p.name_of(old),
                    room: it.parent.unwrap_or(0),
                    from_driver: from_driver.clone(),
                    from_model: model_label(&old_model),
                    to_driver: new_model.driver.clone(),
                    to_model: model_label(new_model),
                    to_name: if new_model.name.trim().is_empty() { format!("Control4 {}", model_label(new_model)) } else { new_model.name.trim().to_string() },
                });
                if input.old_model.is_none() {
                    warnings.push(format!("The old controller's connection list ({from_driver}) couldn't be read, so its ports can't be matched; they stay on the old controller device."));
                }
                let new = planned_id(p);
                let (q, cat) = swap_basis(p, old, new, &old_model, new_model);
                match swap::plan(&q, &cat, old, new, &swap_overrides(p, old, new, &input.ports)) {
                    Ok(sp) => {
                        code_lines = sp.code.iter().filter(|c| !c.on_old).count();
                        ports = port_moves(&sp, new_model);
                    }
                    Err(e) => warnings.push(format!("The ports couldn't be matched: {e}")),
                }
            }
            Some(_) => {}
            None => warnings.push(match &target.model {
                Some(m) => format!("The connection list of the new model ({m}) couldn't be read, so the controller device can't be swapped. Choose the model again, or swap it later with Swap driver."),
                None => "The new controller's model couldn't be read (a Virtual Director has none). Choose it to swap the controller device; otherwise the project keeps its old controller model.".into(),
            }),
        }
    } else {
        warnings.push("The project has no controller device, so there is nothing to swap or rebind.".into());
    }

    // Identities and settings that point at the old controller.
    let mut rebinds = Vec::new();
    if let Some(old) = old {
        let new_name = controller.as_ref().map(|c| format!("the new {} device", c.to_model)).unwrap_or_else(|| p.name_of(old));
        for nb in p.network_bindings.iter().filter(|n| n.device == old) {
            let to = if target.usn.is_empty() { "the new controller (identify it in Network)".to_string() } else { target.usn.clone() };
            rebinds.push(Rebind {
                device: old,
                name: p.name_of(old),
                what: format!("network identity (moves to {new_name})"),
                from: if nb.uuid.is_empty() { nb.address.clone() } else { nb.uuid.clone() },
                to,
                automatic: !target.usn.is_empty(),
            });
        }
        if let Some(mac) = p.network_bindings.iter().find(|n| n.device == old).and_then(|n| mac_of(&n.uuid)) {
            for nb in p.network_bindings.iter().filter(|n| n.device != old && n.uuid.to_ascii_uppercase().contains(&mac)) {
                rebinds.push(Rebind {
                    device: nb.device,
                    name: p.name_of(nb.device),
                    what: "network identity naming the old controller".into(),
                    from: nb.uuid.clone(),
                    to: "identify it again in Network".into(),
                    automatic: false,
                });
            }
        }
    }
    // Only IPv4 to IPv4: a setting holding an address won't take a host name or host:port.
    let new_ip = target.address.parse::<std::net::Ipv4Addr>().is_ok();
    if let (Some(old_ip), true) = (input.source_address.as_deref().filter(|a| a.parse::<std::net::Ipv4Addr>().is_ok()), new_ip) {
        for it in p.items.values().filter(|i| i.kind == ItemKind::Device) {
            for (k, v) in &it.properties {
                if v.trim() == old_ip && !crate::model::is_sensitive_property(k) {
                    rebinds.push(Rebind { device: it.id, name: p.name_of(it.id), what: format!("setting “{k}”"), from: old_ip.into(), to: target.address.clone(), automatic: true });
                }
            }
        }
    }

    let drivers = input.drivers.clone();
    let missing: Vec<&str> = drivers.iter().filter(|d| d.state == DriverState::Missing).map(|d| d.filename.as_str()).collect();
    if !missing.is_empty() {
        warnings.push(format!(
            "No copy was found of {}. Devices running {} load without their connections; import the files into My Drivers first to keep them.",
            missing.join(", "),
            if missing.len() == 1 { "it" } else { "them" }
        ));
    }
    if let Some(why) = &input.drivers_unchecked {
        warnings.push(format!(
            "The new controller's driver files couldn't be checked ({why}), so none are uploaded first. Devices whose driver it lacks load without their connections; the summary lists any that were lost."
        ));
    }
    if input.old_model_inferred && controller.is_some() {
        warnings.push("The old controller's driver wasn't available, so its ports were worked out from what's wired to them. Check the matches.".into());
    }
    if refused.is_none() && target.devices > 0 {
        warnings.push(format!("{} already has a project ({} devices). It's backed up first, then replaced.", target.name, target.devices));
    }

    let checklist = checklist(p, input, controller.as_ref(), code_lines);
    let step = |kind, title: String| Step { kind, title };
    let mut steps = vec![step(StepKind::Backup, format!("Back up {} (project, driver files, databases)", target.name))];
    let uploads = drivers.iter().filter(|d| d.state == DriverState::Upload).count();
    if uploads > 0 {
        steps.push(step(StepKind::Upload, format!("Upload {} custom driver file{}", uploads, if uploads == 1 { "" } else { "s" })));
    }
    steps.push(step(StepKind::Load, "Clear the project and load this one".into()));
    if let Some(c) = &controller {
        steps.push(step(StepKind::AddController, format!("Add the {} controller device", c.to_model)));
        steps.push(step(StepKind::Rewire, "Move the wiring and the controller's identity onto it".into()));
    } else if rebinds.iter().any(|r| r.automatic && r.what.starts_with("network identity")) {
        steps.push(step(StepKind::Identity, "Rebind the controller's identity".into()));
    }
    if rebinds.iter().any(|r| r.automatic && r.what.starts_with("setting")) {
        steps.push(step(StepKind::Addresses, "Point settings at the new controller's address".into()));
    }
    if !input.channels.is_empty() {
        steps.push(step(StepKind::Channels, "Copy the channel lists".into()));
    }
    steps.push(step(StepKind::Refresh, "Refresh Navigators".into()));

    Plan {
        source_label: input.source_label.clone(),
        source_project: p.name.clone(),
        target,
        os,
        refused,
        warnings,
        confirm_name,
        controller,
        ports,
        rebinds,
        drivers,
        channels: input.channels.clone(),
        checklist,
        steps,
    }
}

/// The 12 hex digits at the end of a controller USN (`…-000FFF9163CB`), upper case.
fn mac_of(usn: &str) -> Option<String> {
    let tail = usn.rsplit(['-', ':']).next()?;
    (tail.len() == 12 && tail.chars().all(|c| c.is_ascii_hexdigit())).then(|| tail.to_ascii_uppercase())
}

fn checklist(p: &Project, input: &Input, controller: Option<&ControllerSwap>, code_lines: usize) -> Vec<Check> {
    let mut out = Vec::new();
    let zigbee = p.network_bindings.iter().filter(|n| n.address_type == 3).count();
    if zigbee > 0 {
        out.push(Check {
            key: "zigbee".into(),
            title: "Zigbee mesh".into(),
            detail: format!("{zigbee} Zigbee device{} joined the old controller's mesh. The mesh lives in the controller, not the project.", if zigbee == 1 { "" } else { "s" }),
            todo: "Each device has to rejoin the new controller (reset it and identify it again), unless the dealer moves the mesh with Control4's mesh migration tool before the old controller is switched off.".into(),
            untested: false,
        });
    }
    let zwave = p.items.values().any(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("Z-Wave.c4i"))) || p.network_bindings.iter().any(|n| n.address_type == 8);
    if zwave {
        out.push(Check {
            key: "zwave".into(),
            title: "Z-Wave network".into(),
            detail: "The Z-Wave network is kept by the controller's Z-Wave agent, not the project.".into(),
            todo: "Save it on the old controller and restore it on the new one with the Z-Wave agent's network save and restore (MANAGE_NVM). openComposer doesn't run this yet; until then, include the devices again.".into(),
            untested: true,
        });
    }
    let channels: usize = input.channels.iter().map(|c| c.channels.len()).sum();
    out.push(Check {
        key: "media".into(),
        title: "Media database".into(),
        detail: if channels > 0 {
            format!("{channels} tuner channel{} are copied by the move.", if channels == 1 { "" } else { "s" })
        } else {
            input.channels_note.clone().unwrap_or_else(|| "No tuner keeps a channel list.".into())
        },
        todo: "Stored music and movies, cover art and playlists stay on the old controller: scan the media storage again on the new one.".into(),
        untested: false,
    });
    let licensed: Vec<String> = p
        .items
        .values()
        .filter(|i| i.kind == ItemKind::Device)
        .filter(|i| i.properties.keys().any(|k| is_licence_property(k)))
        .map(|i| format!("“{}”", p.name_of(i.id)))
        .collect();
    out.push(Check {
        key: "licences".into(),
        title: "Driver licences".into(),
        detail: if licensed.is_empty() {
            "No device shows a licence setting, but some drivers license by controller MAC address without one.".into()
        } else {
            format!("Licensed by the old controller's MAC address: {}.", licensed.join(", "))
        },
        todo: "Move each licence to the new controller in the vendor's portal (Driver Central and others transfer licences by MAC), then check the drivers' status.".into(),
        untested: false,
    });
    out.push(Check {
        key: "account".into(),
        title: "4Sight and account registration".into(),
        detail: "The subscription and registration belong to the customer's account and the controller, not the project.".into(),
        todo: "Register the new controller to the customer's account in the dealer portal and move the 4Sight subscription to it.".into(),
        untested: false,
    });
    out.push(Check {
        key: "remote".into(),
        title: "Remote access".into(),
        detail: "Remote access is set up per controller.".into(),
        todo: "Turn remote access on again for the new controller once it's registered.".into(),
        untested: false,
    });
    let navigators = p
        .items
        .values()
        .filter(|i| i.driver.as_deref().is_some_and(|d| { let d = d.to_ascii_lowercase(); d.starts_with("uidevice_") || d.contains("touchscreen") || d.contains("sr250") || d.contains("sr260") || d.contains("neeo") || d.contains("halo") }))
        .count();
    if navigators > 0 {
        out.push(Check {
            key: "navigators".into(),
            title: "Touch screens and remotes".into(),
            detail: format!("{navigators} touch screen{} or remote{} in the project. The move ends with Refresh Navigators.", if navigators == 1 { "" } else { "s" }, if navigators == 1 { "" } else { "s" }),
            todo: "Check each one connects to the new controller; one that still looks for the old controller needs identifying again, and Zigbee remotes rejoin with the mesh.".into(),
            untested: true,
        });
    }
    if let Some(c) = controller {
        out.push(Check {
            key: "old_controller".into(),
            title: "The old controller device".into(),
            detail: format!("“{} (old)” stays in the project with whatever didn't move.", c.name),
            todo: "Remove it once everything works on the new controller.".into(),
            untested: false,
        });
        if code_lines > 0 {
            out.push(Check {
                key: "programming".into(),
                title: "Programming that names the old controller".into(),
                detail: format!("{code_lines} programming line{} act on the old controller device.", if code_lines == 1 { "" } else { "s" }),
                todo: "Redo them on the new controller device (Programming lists them under the old one).".into(),
                untested: false,
            });
        }
        let others = p.items.values().filter(|i| i.id != c.device && is_controller(p, i.id)).count();
        if others > 0 {
            out.push(Check {
                key: "secondaries".into(),
                title: "Other controllers".into(),
                detail: format!("{others} other controller{} stay as they are.", if others == 1 { "" } else { "s" }),
                todo: "Check they come online with the new primary controller.".into(),
                untested: false,
            });
        }
    }
    out
}

fn is_licence_property(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("licen") || n.contains("activation") || n.contains("driver central") || n.contains("cloud status")
}

/// The changes that make the controller swap and the identity move, against the project as it
/// is after the load and the new device is added (`catalog` from that Director). `new` is the
/// added controller device.
pub fn swap_ops(p: &Project, catalog: &Catalog, old: u32, new: u32, ports: &BTreeMap<u32, Option<u32>>, target: &TargetFacts) -> Result<(Vec<Op>, swap::SwapPlan), String> {
    let sp = swap::plan(p, catalog, old, new, &swap_overrides(p, old, new, ports))?;
    let mut ops = swap::ops(&sp);
    let new_binding = catalog.devices.get(&new).and_then(|d| d.connections.iter().find(|c| c.conn_type == 4)).map(|c| c.id);
    ops.extend(identity_ops(p, old, new, new_binding, target));
    Ok((ops, sp))
}

/// Move the controller's network identity: off `old`, onto `new` (the same device when the
/// model doesn't change) with the target's USN. Nothing when the USN isn't known.
pub fn identity_ops(p: &Project, old: u32, new: u32, new_binding: Option<u32>, target: &TargetFacts) -> Vec<Op> {
    if target.usn.is_empty() {
        return vec![];
    }
    let mut ops = Vec::new();
    let olds: Vec<_> = p.network_bindings.iter().filter(|n| n.device == old).collect();
    if olds.iter().any(|n| n.uuid == target.usn) && old == new {
        return ops;
    }
    for nb in &olds {
        ops.push(Op::RemoveNetworkBinding { device: old, binding: nb.binding });
    }
    let binding = new_binding.or_else(|| olds.first().map(|n| n.binding)).unwrap_or(6001);
    if old != new {
        for nb in p.network_bindings.iter().filter(|n| n.device == new) {
            ops.push(Op::RemoveNetworkBinding { device: new, binding: nb.binding });
        }
    }
    ops.push(Op::AddNetworkBinding { device: new, binding, address_type: 1, address: target.usn.clone(), search_type: target.search_type.clone() });
    ops
}

/// What the move does after its one approval, one line each, for that approval's card: the
/// person sees every follow-up before approving, since none gets a card of its own.
pub fn follow_ups(plan: &Plan, room: &str) -> Vec<String> {
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut out = Vec::new();
    if let Some(c) = &plan.controller {
        out.push(format!("Add the new {} controller device ({}) named “{}” in {room}.", c.to_model, c.to_driver, c.to_name));
        let moving: usize = plan.ports.iter().filter(|m| m.to_id.is_some()).map(|m| m.links.len()).sum();
        let left: usize = plan.ports.iter().filter(|m| m.to_id.is_none()).map(|m| m.links.len()).sum();
        let mut line = format!("Move {} from “{}” onto the new {} device and its controller proxy", plural(moving, "connection", "connections"), c.name, c.to_model);
        if left > 0 {
            line.push_str(&format!("; {} stay on the old device to reassign", plural(left, "connection", "connections")));
        }
        line.push_str(". The old device is renamed “(old)” and stays in the project.");
        out.push(line);
    }
    match plan.rebinds.iter().find(|r| r.what.starts_with("network identity (moves")) {
        Some(r) if r.automatic => out.push(format!("Rebind the controller's network identity to {}.", r.to)),
        Some(_) => out.push("The controller's network identity isn't rebound (the new controller's isn't known): identify it in Network after.".into()),
        None => {}
    }
    let fixes: Vec<&Rebind> = plan.rebinds.iter().filter(|r| r.automatic && r.what.starts_with("setting “")).collect();
    if !fixes.is_empty() {
        let to = &fixes[0].to;
        out.push(format!("Set {} that held the old controller's address to {to}.", plural(fixes.len(), "device setting", "device settings")));
    }
    if !plan.channels.is_empty() {
        let n: usize = plan.channels.iter().map(|c| c.channels.len()).sum();
        out.push(format!(
            "Copy {} ({}) onto the same tuners, leaving out any the new controller already has.",
            plural(plan.channels.len(), "channel list", "channel lists"),
            plural(n, "channel", "channels")
        ));
    }
    out.push("Refresh Navigators, so touch screens, remotes and on-screen menus load the new project.".into());
    out
}

/// Device settings holding the old controller's address, set to the new one.
pub fn address_ops(plan: &Plan) -> Vec<Op> {
    plan.rebinds
        .iter()
        .filter(|r| r.automatic && r.what.starts_with("setting “"))
        .map(|r| Op::SetProperty { device: r.device, name: r.what.trim_start_matches("setting “").trim_end_matches('”').to_string(), value: r.to.clone() })
        .collect()
}

/// Devices that keep a channel list: a declared `broadcast_search_type` other than NONE, as
/// Composer offers a Channels page for.
pub fn tuners(p: &Project, cat: &Catalog) -> Vec<u32> {
    cat.devices
        .iter()
        .filter(|(id, _)| p.items.contains_key(id))
        .filter(|(_, d)| d.capabilities.get("broadcast_search_type").is_some_and(|v| !v.trim().is_empty() && !v.trim().eq_ignore_ascii_case("NONE")))
        .map(|(id, _)| *id)
        .collect()
}

/// Connections the source had that the project lacks after the load (a driver that didn't
/// load, or one the new OS dropped), as "A › 401 → B › 1".
pub fn lost_connections(source: &Project, loaded: &Project) -> Vec<String> {
    let have: BTreeSet<_> = loaded.bindings.iter().map(|b| b.key()).collect();
    source
        .bindings
        .iter()
        .filter(|b| !have.contains(&b.key()))
        .map(|b| format!("{} › {} → {} › {}", source.name_of(b.provider_device), b.provider_binding, source.name_of(b.consumer_device), b.consumer_binding))
        .collect()
}

/// Items the source had that the project lacks after the load.
pub fn lost_items(source: &Project, loaded: &Project) -> Vec<String> {
    source.items.values().filter(|i| !loaded.items.contains_key(&i.id)).map(|i| format!("#{} “{}”", i.id, i.name)).collect()
}

/// What the move did, step by step, for the report.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Outcome {
    pub steps: Vec<StepResult>,
    pub target_backup: Option<String>,
    pub lost_connections: Vec<String>,
    pub lost_items: Vec<String>,
    pub finished: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StepResult {
    pub kind: StepKind,
    pub title: String,
    /// pending, running, done, failed, skipped
    pub status: String,
    pub detail: String,
}

/// The old controller's connections as its wiring shows them, for when its driver can't be read.
/// Names and types come from `like` (the new model) where the id and class agree, which is
/// how port-for-port models line up; the rest get a type from their class.
pub fn model_from_wiring(p: &Project, device: u32, driver: &str, like: Option<&ModelDef>) -> ModelDef {
    let mut fam = vec![device];
    fam.extend(controller_proxies(p, device));
    let mut seen = BTreeSet::new();
    let mut connections = Vec::new();
    for b in &p.bindings {
        let (id, consumer) = match (fam.contains(&b.provider_device), fam.contains(&b.consumer_device)) {
            (true, false) => (b.provider_binding, false),
            (false, true) => (b.consumer_binding, true),
            _ => continue,
        };
        let class = b.classes.first().cloned().unwrap_or_default();
        if !seen.insert((id, consumer, class.clone())) {
            continue;
        }
        let same = like.and_then(|m| m.connections.iter().find(|c| c.id == id && c.consumer == consumer && c.classes.iter().any(|k| *k == class)));
        let conn_type = same.map(|c| c.conn_type).unwrap_or_else(|| class_type(&class));
        let name = same.map(|c| c.name.clone()).unwrap_or_else(|| format!("{} {id}", class.replace('_', " ")));
        connections.push(ConnectionDef { id, name, consumer, conn_type, classes: vec![class] });
    }
    let name = p.items.get(&device).map(|i| i.name.clone()).unwrap_or_default();
    ModelDef { driver: driver.into(), name, connections }
}

/// A connection's type from the class it carries: 1 control, 4 network, 5 video, 6 audio, 7 room.
fn class_type(class: &str) -> u32 {
    let c = class.to_ascii_uppercase();
    if ["IR_OUT", "RS_232", "RELAY", "CONTACT_SENSOR", "SERIAL"].iter().any(|k| c.contains(k)) {
        1
    } else if ["TCP", "UDP", "SSL"].contains(&c.as_str()) {
        4
    } else if c.ends_with("_SELECTION") || c.ends_with("_VOLUME") || c.contains("ROOM") {
        7
    } else if ["COMPONENT", "COMPOSITE", "S_VIDEO", "VGA", "VIDEO"].iter().any(|k| c.contains(k)) && !c.contains("HDMI") {
        5
    } else {
        6
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Binding, NetworkBinding};

    fn def(id: u32, name: &str, consumer: bool, t: u32, classes: &[&str]) -> ConnectionDef {
        ConnectionDef { id, name: name.into(), consumer, conn_type: t, classes: classes.iter().map(|s| s.to_string()).collect() }
    }

    fn add(p: &mut Project, id: u32, name: &str, kind: ItemKind, parent: Option<u32>, driver: &str) {
        p.items.insert(id, Item { id, name: name.into(), kind, parent, children: vec![], driver: Some(driver.into()), properties: Default::default() });
        if let Some(par) = parent.and_then(|x| p.items.get_mut(&x)) {
            par.children.push(id);
        }
    }

    fn bind(p: &mut Project, cd: u32, cb: u32, pd: u32, pb: u32, class: &str) {
        p.bindings.push(Binding { consumer_device: cd, consumer_binding: cb, provider_device: pd, provider_binding: pb, consumer_name: String::new(), classes: vec![class.into()] });
    }

    /// The Virtual Director's project as it moved: an EA-1 (#30) with two IR outputs and both
    /// serial ports in use, a third IR output wired, a relay, and its identity.
    fn source() -> Project {
        let mut p = Project { name: "Camellia Dr".into(), next_item_id: 1330, ..Default::default() };
        add(&mut p, 1, "Camellia Dr", ItemKind::Project, None, "");
        add(&mut p, 95, "Equipment Closet", ItemKind::Room, Some(1), "roomdevice.c4i");
        add(&mut p, 30, "Control4 EA-1", ItemKind::Device, Some(95), "control4_ea1.c4i");
        add(&mut p, 31, "Control4", ItemKind::Proxy, Some(30), "controller.c4i");
        add(&mut p, 1005, "Control4 EA-1", ItemKind::Device, Some(95), "control4_ea1.c4i");
        add(&mut p, 1006, "Front EA-1", ItemKind::Proxy, Some(1005), "controller.c4i");
        for (id, name) in [(1062, "Insignia NS-LCD46"), (1214, "Hisense 55K610GWN IR"), (538, "Denon AVR-X2100W"), (600, "Pool TV"), (700, "Gate")] {
            add(&mut p, id, name, ItemKind::Device, Some(95), "x.c4i");
        }
        bind(&mut p, 1062, 1, 30, 400, "IR_OUT");
        bind(&mut p, 1214, 1, 30, 401, "IR_OUT");
        bind(&mut p, 600, 1, 30, 402, "IR_OUT");
        bind(&mut p, 538, 1, 30, 13, "RS_232");
        bind(&mut p, 700, 1, 30, 14, "RS_232");
        p.network_bindings.push(NetworkBinding { device: 30, binding: 6001, address_type: 1, address: String::new(), uuid: "c4:control4_ea1-Living-EA1-000FFF9163CB".into(), search_type: "c4:control4_ea1".into(), status: "offline".into() });
        p.network_bindings.push(NetworkBinding { device: 46, binding: 6001, address_type: 3, address: "000fff00004f8987".into(), uuid: "000fff00004f8987".into(), search_type: String::new(), status: String::new() });
        p
    }

    fn ea1() -> ModelDef {
        ModelDef {
            driver: "control4_ea1.c4i".into(),
            name: "Control4 EA-1".into(),
            connections: vec![
                def(5001, "Controller", false, 2, &["CONTROLLER"]),
                def(13, "SERIAL 1", false, 1, &["RS_232"]),
                def(14, "SERIAL 2", false, 1, &["RS_232"]),
                def(400, "IR OUT 1", false, 1, &["IR_OUT"]),
                def(401, "IR OUT 2", false, 1, &["IR_OUT"]),
                def(402, "IR OUT 3", false, 1, &["IR_OUT"]),
                def(403, "IR OUT 4", false, 1, &["IR_OUT"]),
                def(6001, "EA1 IP Connection", true, 4, &["TCP"]),
            ],
        }
    }

    /// As the 4.3.0 Virtual Director listed `control4_ea5.c4i`'s connections.
    fn ea5() -> ModelDef {
        ModelDef {
            driver: "control4_ea5.c4i".into(),
            name: "Control4 EA-5".into(),
            connections: vec![
                def(5001, "Controller", false, 2, &["CONTROLLER"]),
                def(13, "SERIAL 1 (DB-9)", false, 1, &["RS_232"]),
                def(14, "SERIAL 2 (DB-9)", false, 1, &["RS_232"]),
                def(15, "SERIAL 3", false, 1, &["RS_232"]),
                def(400, "IR OUT 1", false, 1, &["IR_OUT"]),
                def(401, "IR OUT 2", false, 1, &["IR_OUT"]),
                def(402, "IR OUT 3", false, 1, &["IR_OUT"]),
                def(6001, "EA5 IP Connection", true, 4, &["TCP", "SSL", "UDP"]),
            ],
        }
    }

    /// A smaller model: one IR output, one serial port.
    fn small() -> ModelDef {
        ModelDef {
            driver: "control4_small.c4i".into(),
            name: "Control4 Small".into(),
            connections: vec![def(13, "SERIAL 1", false, 1, &["RS_232"]), def(400, "IR OUT 1", false, 1, &["IR_OUT"]), def(6001, "IP", true, 4, &["TCP"])],
        }
    }

    fn target(version: &str, devices: usize) -> TargetFacts {
        TargetFacts {
            name: "Windows".into(),
            address: "192.168.1.200".into(),
            version: version.into(),
            model: Some("control4_ea5.c4i".into()),
            usn: "c4:control4_ea5-OC-Migrate-000FFF0000AA".into(),
            search_type: "c4:control4_ea5".into(),
            project: "New Project".into(),
            devices,
        }
    }

    fn input<'a>(p: &'a Project, from: &str, to: TargetFacts, new: ModelDef) -> Input<'a> {
        Input { source: Some(p), source_label: "backup".into(), source_version: from.into(), target: to, old_model: Some(ea1()), new_model: Some(new), ..Default::default() }
    }

    #[test]
    fn reads_the_project_version() {
        let xml = r#"<currentstate><properties/><systemitems><item majorversion="3" minorversion="3" buildnumber="3" buildrevision="660783"><id>1</id></item></systemitems></currentstate>"#;
        assert_eq!(project_version(xml), Some(Version { major: 3, minor: 3, patch: 3, build: 660783 }));
        assert_eq!(project_version("<currentstate/>"), None);
    }

    #[test]
    fn refuses_an_older_os() {
        let p = source();
        let plan = plan(&input(&p, "4.3.0.766019", target("3.3.3.660783", 0), ea5()));
        assert_eq!(plan.os.verdict, OsVerdict::Older);
        assert!(plan.refused.as_deref().unwrap().contains("older"));
        assert!(!plan.can_apply());
    }

    #[test]
    fn an_upgrade_says_what_changes() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3.660783", target("4.3.0.766019", 0), ea5()));
        assert_eq!(plan.os.verdict, OsVerdict::Upgrade);
        assert!(plan.can_apply());
        assert!(plan.os.notes.iter().any(|n| n.contains("UI Device")));
        assert_eq!(plan.confirm_name, None);
    }

    #[test]
    fn a_project_on_the_target_needs_its_name_typed() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("3.3.3", 4), ea5()));
        assert_eq!(plan.os.verdict, OsVerdict::Same);
        assert_eq!(plan.confirm_name.as_deref(), Some("Windows"));
    }

    #[test]
    fn finds_the_primary_controller() {
        let mut p = source();
        assert_eq!(primary_controller(&p, None), Some(30));
        assert_eq!(primary_controller(&p, Some(1005)), Some(1005));
        assert_eq!(primary_controller(&p, Some(1062)), Some(30));
        p.network_bindings.push(NetworkBinding { device: 1005, binding: 6001, address_type: 1, address: "127.0.0.1".into(), uuid: String::new(), search_type: String::new(), status: String::new() });
        assert_eq!(primary_controller(&p, None), Some(1005));
    }

    #[test]
    fn ports_move_port_for_port_to_a_bigger_model() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("4.3.0", 0), ea5()));
        let c = plan.controller.as_ref().unwrap();
        assert_eq!((c.device, c.from_model.as_str(), c.to_model.as_str()), (30, "EA-1", "EA-5"));
        let to = |id: u32| plan.ports.iter().find(|m| m.from_id == id).and_then(|m| m.to_id);
        assert_eq!(to(400), Some(400));
        assert_eq!(to(401), Some(401));
        assert_eq!(to(402), Some(402));
        assert_eq!(to(13), Some(13));
        assert_eq!(to(14), Some(14));
        assert!(plan.ports.iter().all(|m| m.status != PortStatus::Reassign));
        assert_eq!(plan.ports.iter().find(|m| m.from_id == 400).unwrap().kind, "IR");
    }

    #[test]
    fn ports_that_dont_fit_are_listed_with_a_suggestion() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("4.3.0", 0), small()));
        let left: Vec<&PortMove> = plan.ports.iter().filter(|m| m.status == PortStatus::Reassign).collect();
        // Two of the three IR outputs and one of the two serial ports have nowhere to go.
        assert_eq!(left.len(), 3);
        assert!(left.iter().all(|m| m.suggestion.is_some()));
        let ir: Vec<_> = left.iter().filter(|m| m.kind == "IR").collect();
        assert_eq!(ir.len(), 2);
        assert_eq!(ir[0].suggestion.as_ref().unwrap().name, "IR OUT 1");
    }

    #[test]
    fn a_chosen_port_wins() {
        let p = source();
        let mut i = input(&p, "3.3.3", target("4.3.0", 0), small());
        i.ports.insert(402, Some(400));
        i.ports.insert(400, None);
        let plan = plan(&i);
        let m = |id: u32| plan.ports.iter().find(|m| m.from_id == id).unwrap().clone();
        assert_eq!(m(402).to_id, Some(400));
        assert_eq!(m(402).status, PortStatus::Moved);
        assert_eq!(m(400).to_id, None);
    }

    #[test]
    fn the_identity_moves_to_the_new_device() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("4.3.0", 0), ea5()));
        let r = &plan.rebinds[0];
        assert!(r.automatic);
        assert_eq!(r.to, "c4:control4_ea5-OC-Migrate-000FFF0000AA");
        let ops = identity_ops(&p, 30, 1331, Some(6001), &target("4.3.0", 0));
        assert_eq!(
            ops,
            vec![
                Op::RemoveNetworkBinding { device: 30, binding: 6001 },
                Op::AddNetworkBinding { device: 1331, binding: 6001, address_type: 1, address: "c4:control4_ea5-OC-Migrate-000FFF0000AA".into(), search_type: "c4:control4_ea5".into() },
            ]
        );
        // Without a USN the identity is left for the person.
        let mut t = target("4.3.0", 0);
        t.usn.clear();
        assert!(identity_ops(&p, 30, 1331, Some(6001), &t).is_empty());
    }

    #[test]
    fn swap_ops_rewire_onto_the_added_device() {
        let p = source();
        let (mut q, mut cat) = swap_basis(&p, 30, 1331, &ea1(), &ea5());
        q.items.get_mut(&1331).unwrap().name = "Control4 EA-5".into();
        cat.devices.get_mut(&1331).unwrap().id = 1331;
        let (ops, _) = swap_ops(&q, &cat, 30, 1331, &BTreeMap::new(), &target("4.3.0", 0)).unwrap();
        assert!(ops.contains(&Op::RemoveConnection { consumer_device: 1214, consumer_binding: 1, class: "IR_OUT".into() }));
        assert!(ops.contains(&Op::AddConnection { consumer_device: 1214, consumer_binding: 1, provider_device: 1331, provider_binding: 401, class: "IR_OUT".into(), consumer_name: String::new() }));
        assert!(matches!(ops.last(), Some(Op::AddNetworkBinding { device: 1331, .. })));
    }

    #[test]
    fn the_checklist_names_what_doesnt_move() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("4.3.0", 0), ea5()));
        let keys: Vec<&str> = plan.checklist.iter().map(|c| c.key.as_str()).collect();
        for k in ["zigbee", "media", "licences", "account", "remote", "old_controller", "secondaries"] {
            assert!(keys.contains(&k), "missing {k} in {keys:?}");
        }
        assert!(plan.checklist.iter().find(|c| c.key == "zigbee").unwrap().todo.contains("mesh migration"));
    }

    #[test]
    fn a_port_on_device_and_proxy_is_one_row_and_moves_on_both() {
        let mut p = source();
        add(&mut p, 800, "Digital Media", ItemKind::Device, Some(95), "x.c4i");
        bind(&mut p, 800, 1, 30, 3000, "DIGITAL_AUDIO_CLIENT");
        bind(&mut p, 800, 2, 31, 3000, "DIGITAL_AUDIO_CLIENT");
        let mut old = ea1();
        old.connections.push(def(3000, "Digital Audio Client", false, 6, &["DIGITAL_AUDIO_CLIENT"]));
        let mut new = ea5();
        new.connections.push(def(3004, "Digital Audio Client", false, 6, &["DIGITAL_AUDIO_CLIENT"]));
        let mut i = input(&p, "3.3.3", target("3.3.3", 0), new);
        i.old_model = Some(old);
        let plan = plan(&i);
        let rows: Vec<_> = plan.ports.iter().filter(|m| m.from_id == 3000).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].to_id, Some(3004));
        assert_eq!(rows[0].links.len(), 2);
    }

    #[test]
    fn the_card_lists_every_follow_up() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("4.3.0", 0), ea5()));
        let lines = follow_ups(&plan, "Equipment Closet");
        assert!(lines[0].contains("EA-5") && lines[0].contains("control4_ea5.c4i") && lines[0].contains("Equipment Closet"), "{lines:?}");
        assert!(lines[1].starts_with("Move 5 connections from “Control4” onto the new EA-5 device"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("network identity to c4:control4_ea5-OC-Migrate-000FFF0000AA")), "{lines:?}");
        assert!(lines.last().unwrap().starts_with("Refresh Navigators"));
    }

    #[test]
    fn same_model_only_rebinds() {
        let p = source();
        let plan = plan(&input(&p, "3.3.3", target("3.3.3", 0), ea1()));
        assert!(plan.controller.is_none());
        assert!(plan.ports.is_empty());
        assert!(plan.rebinds[0].automatic);
        let ops = identity_ops(&p, 30, 30, Some(6001), &target("3.3.3", 0));
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn ports_from_wiring_when_the_driver_is_missing() {
        let p = source();
        let m = model_from_wiring(&p, 30, "control4_ea1.c4i", Some(&ea5()));
        let ids: Vec<u32> = m.connections.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![400, 401, 402, 13, 14]);
        assert_eq!(m.connections[0].name, "IR OUT 1");
        let mut i = input(&p, "3.3.3", target("4.3.0", 0), ea5());
        i.old_model = Some(m);
        i.old_model_inferred = true;
        let plan = plan(&i);
        assert!(plan.ports.iter().all(|m| m.status == PortStatus::Same), "{:?}", plan.ports);
        assert!(plan.warnings.iter().any(|w| w.contains("worked out from what's wired")));
    }

    #[test]
    fn mac_from_a_usn() {
        assert_eq!(mac_of("c4:control4_ea1-Living-EA1-000FFF9163CB").as_deref(), Some("000FFF9163CB"));
        assert_eq!(mac_of("Windows-OPTIPLEX"), None);
    }
}
