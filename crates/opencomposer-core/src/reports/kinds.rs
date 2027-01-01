//! What each report says, built from a project snapshot (and the few live reads `mod.rs` did
//! for it). Pure functions: no Director here, so they can be tested on a fixture project.

use c4_ops::agents::{AgentData, AgentState};
use c4_director::DirectorInfo;
use c4_project::catalog::Catalog;
use c4_ops::keypad::{ButtonLed, KeypadButton, LedBehavior};
use c4_project::{ItemKind, is_sensitive_property};
use crate::zigbee_status::Overview;
use c4_zigbee::Health;
use c4_project::Project;
use serde_json::Value;

use super::doc::{Block, Fact, Line, Report, Script, Section, Table, fact};

pub const NO_ROOM: &str = "No room";

/// Sort key and label of the room an item is in: rooms in tree order by location, then
/// everything outside a room last.
fn room(p: &Project, id: u32) -> (String, String) {
    match p.room_of(id) {
        Some(r) => {
            let mut path: Vec<String> = p.ancestors(r.id).iter().map(|a| a.name.to_lowercase()).collect();
            path.push(r.name.to_lowercase());
            (format!("0{}", path.join("\u{1f}")), r.name.clone())
        }
        None => ("1".into(), NO_ROOM.into()),
    }
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

pub fn report(kind: &str, title: &str, p: &Project) -> Report {
    Report {
        kind: kind.into(),
        title: title.into(),
        subject: if p.name.is_empty() { "Project".into() } else { p.name.clone() },
        generated: String::new(),
        branding: Default::default(),
        facts: vec![],
        sections: vec![],
        notes: vec![],
    }
}

// ---- Connections -------------------------------------------------------------------------------

/// Every device's inputs and outputs with what each is wired to, by room, and how devices are
/// reached on the network. `wiring` is `views::connections` for the whole project.
pub fn connections(p: &Project, wiring: &Value) -> Report {
    let mut r = report("connections", "Connections report", p);
    let mut rows: Vec<((String, String, u32, usize), Vec<String>)> = Vec::new();
    let empty = vec![];
    for (n, row) in wiring["connections"].as_array().unwrap_or(&empty).iter().enumerate() {
        let id = row["device"]["id"].as_u64().unwrap_or(0) as u32;
        let c = &row["connection"];
        let (key, room_name) = room(p, id);
        let device = p.name_of(id);
        let peers: Vec<String> = c["connected_to"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .map(|peer| {
                let pid = peer["device"]["id"].as_u64().unwrap_or(0) as u32;
                let mut s = p.name_of(pid);
                if let Some(conn) = peer["connection"].as_str().filter(|c| !c.is_empty()) {
                    s = format!("{s}: {conn}");
                }
                let (_, peer_room) = room(p, pid);
                if peer_room != room_name {
                    s = format!("{s} ({peer_room})");
                }
                s
            })
            .collect();
        let mut types: Vec<String> = Vec::new();
        for cls in c["classes"].as_array().unwrap_or(&empty).iter().filter_map(Value::as_str) {
            let l = class_label(cls);
            if !types.contains(&l) {
                types.push(l);
            }
        }
        let dir = if c["role"] == "input" { "Input" } else { "Output" };
        rows.push((
            (key, lower(&device), id, n),
            vec![room_name, device, c["name"].as_str().unwrap_or_default().into(), dir.into(), types.join(", "), peers.join("; ")],
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut t = Table::new("connections", "Inputs and outputs", &["Room", "Device", "Connection", "Direction", "Type", "Connected to"])
        .widths(&[0, 18, 19, 9, 17, 37])
        .group_by(0)
        .empty("No device in this project declares a connection.");
    let wired = rows.iter().filter(|r| !r.1[5].is_empty()).count();
    for (_, row) in rows {
        t.push(row);
    }
    let total = t.rows.len();

    let net = network(p);
    r.facts = vec![
        fact("Connections listed", total),
        fact("Wired", wired),
        fact("Not wired", total - wired),
        fact("Network addresses", net.rows.len()),
    ];
    r.sections.push(Section::new("Inputs and outputs").intro("Each device's connections and what each is wired to, by room.").block(Block::Table(t)));
    r.sections.push(
        Section::new("Network addresses")
            .intro("How Director reaches each device: its identified network binding, and address settings in its driver.")
            .block(Block::Table(net)),
    );
    r
}

/// A connection class as the app labels it (ui/src/lib/connections.ts): "HDMI", "IR", "Audio
/// end-point". An IR input carries the IR_OUT class of what drives it, so both read "IR".
fn class_label(cls: &str) -> String {
    let known = match cls.to_ascii_uppercase().as_str() {
        "COMPOSITE" => "Composite",
        "COMPONENT" => "Component",
        "SVIDEO" => "S-Video",
        "RF_CABLE" => "Cable TV",
        "RF_UHF_VHF" => "UHF/VHF",
        "RF_SATELLITE" => "Satellite",
        "RF_MINI_APP" => "App",
        "RF_SAMSUNG_TV_APP" => "TV app",
        "DIGITAL_MEDIA_STORAGE" | "AUDIO_MEDIA_STORAGE" => "Media storage",
        "STEREO" => "Stereo",
        "DIGITAL_COAX" => "Coax digital",
        "DIGITAL_OPTICAL" | "TOSLINK" => "Optical",
        "SPEAKER" => "Speaker",
        "DIGITAL_AUDIO_SERVER" | "DIGITAL_AUDIO_CLIENT" => "Digital audio",
        "RF_AM" => "AM",
        "RF_FM" => "FM",
        "RF_INTERNET" => "Internet radio",
        "IR_OUT" | "IR_IN" => "IR",
        "RS_232" | "CONTROL_SERIAL" => "Serial",
        "RS_485" => "RS-485",
        "CONTACT_SENSOR" => "Contact",
        "ZWAVE_MANAGEMENT_LINK" => "Z-Wave",
        "BUTTON_LINK" => "Button link",
        "HUE_CIRCUIT" => "Hue circuit",
        "VIDEO_SELECTION" => "Video end-point",
        "AUDIO_SELECTION" => "Audio end-point",
        "AUDIO_VOLUME" => "Volume",
        "ONSCREEN_SELECTION" => "On-screen",
        "TEMPERATURE_CONTROL" => "Temperature control",
        "SECURITY_SYSTEM" => "Security",
        "HDMI" | "DVI" | "VGA" | "RGB" | "USB" | "TCP" | "UDP" | "SSL" => return cls.to_ascii_uppercase(),
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    // Anything else de-shouted, as the app does: LIGHT_V2 → "Light v2", but TV stays TV.
    cls.split('_')
        .filter(|w| !w.is_empty())
        .enumerate()
        .map(|(i, w)| {
            if (w.len() <= 3 && w.chars().all(|c| c.is_ascii_uppercase())) || w.chars().any(|c| c.is_ascii_lowercase()) {
                w.to_string()
            } else if i > 0 {
                w.to_lowercase()
            } else {
                let l = w.to_lowercase();
                let mut c = l.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Address-like driver settings ("IP Address", "Host", "MAC") are where many IP drivers keep
/// the device's address instead of a network binding.
fn is_address_setting(name: &str) -> bool {
    let n = name.to_lowercase().replace('_', " ");
    let n = n.trim();
    ["ip", "ip address", "host", "hostname", "host name", "mac", "mac address"].iter().any(|w| n == *w || n.ends_with(&format!(" {w}")))
}

fn network(p: &Project) -> Table {
    let mut rows: Vec<((String, String, u32), Vec<String>)> = Vec::new();
    for n in &p.network_bindings {
        let (key, room_name) = room(p, n.device);
        let name = p.name_of(n.device);
        let kind = match n.address_type {
            1 => "IP",
            3 => "Zigbee",
            _ => "Other",
        };
        rows.push(((key, lower(&name), n.device), vec![room_name, name, kind.into(), n.address.clone(), n.uuid.clone(), n.status.clone()]));
    }
    for it in p.items.values().filter(|i| matches!(i.kind, ItemKind::Device | ItemKind::Proxy)) {
        for (k, v) in &it.properties {
            if v.trim().is_empty() || is_sensitive_property(k) || !is_address_setting(k) {
                continue;
            }
            let (key, room_name) = room(p, it.id);
            let name = p.name_of(it.id);
            rows.push(((key, lower(&name), it.id), vec![room_name, name, format!("Setting: {k}"), v.trim().into(), String::new(), String::new()]));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut t = Table::new("network", "Network addresses", &["Room", "Device", "Kind", "Address", "Identifier", "Status"])
        .widths(&[0, 24, 16, 18, 30, 12])
        .group_by(0)
        .empty("No device has a network address.");
    for (_, row) in rows {
        t.push(row);
    }
    t
}

// ---- Programming -------------------------------------------------------------------------------

/// Every event that has programming, with its script, by room. `programming` is
/// `actions::programming` for the whole project (names resolved, live events added).
pub fn programming(p: &Project, programming: &Value) -> Report {
    let mut r = report("programming", "Programming report", p);
    struct Ev {
        key: (String, String, u32, u32),
        room: String,
        device: String,
        event: String,
        lines: Vec<Line>,
    }
    let empty = vec![];
    let mut events: Vec<Ev> = Vec::new();
    for e in programming["events"].as_array().unwrap_or(&empty) {
        let lines: Vec<Line> = e["lines"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .map(|l| Line {
                depth: l["depth"].as_u64().unwrap_or(0) as usize,
                text: l["text"].as_str().unwrap_or_default().into(),
                enabled: l["enabled"].as_bool().unwrap_or(true),
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        let id = e["device"]["id"].as_u64().unwrap_or(0) as u32;
        let device = e["device"]["name"].as_str().map(String::from).unwrap_or_else(|| p.name_of(id));
        let ev = e["event"].as_u64().unwrap_or(0) as u32;
        let event = e["event_name"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| format!("Event {ev}"));
        let (key, room_name) = room(p, id);
        events.push(Ev { key: (key, lower(&device), id, ev), room: room_name, device, event, lines });
    }
    events.sort_by(|a, b| a.key.cmp(&b.key));

    let mut summary = Table::new("events", "Events with programming", &["Room", "Device", "Event", "Lines", "Disabled"]).widths(&[0, 40, 36, 12, 12])
        .group_by(0)
        .empty("Nothing in this project is programmed.");
    let total: usize = events.iter().map(|e| e.lines.len()).sum();
    for e in &events {
        let off = e.lines.iter().filter(|l| !l.enabled).count();
        summary.push(vec![e.room.clone(), e.device.clone(), e.event.clone(), e.lines.len().to_string(), off.to_string()]);
    }
    r.facts = vec![fact("Events with programming", events.len()), fact("Lines", total)];
    r.sections.push(Section::new("Summary").block(Block::Table(summary)));

    let mut current: Option<Section> = None;
    for e in events {
        let title = if e.room == NO_ROOM { "Agents and other items".to_string() } else { e.room.clone() };
        if current.as_ref().is_none_or(|s| s.title != title) {
            r.sections.extend(current.take());
            current = Some(Section::new(title));
        }
        if let Some(s) = current.as_mut() {
            s.blocks.push(Block::Script(Script { title: e.event, subtitle: Some(e.device), lines: e.lines }));
        }
    }
    r.sections.extend(current);
    r
}

// ---- Lighting ----------------------------------------------------------------------------------

/// A keypad's buttons as read for the report.
pub enum KeypadRead {
    /// A keypad with a `keypad_proxy` (the id is the proxy's).
    Buttons(u32, Result<Vec<KeypadButton>, String>),
    /// One of the older keypads, which keep only LED settings (`keypad_leds.rs`).
    Leds(u32, Result<Vec<ButtonLed>, String>),
}

const LOADS: [(&str, &str); 4] = [("light_v2.c4i", "Light"), ("light.c4i", "Light"), ("outlet_light.c4i", "Outlet"), ("fan.c4i", "Fan")];

fn load_kind(driver: Option<&str>) -> Option<&'static str> {
    let d = driver?;
    LOADS.iter().find(|(f, _)| d.eq_ignore_ascii_case(f)).map(|(_, k)| *k)
}

fn color(c: &str) -> String {
    c.trim().trim_start_matches('#').to_lowercase()
}

fn led_behavior(code: u32) -> String {
    match LedBehavior::name_of(code).as_str() {
        "follow_connection" => "Follows connection".into(),
        "push_release" => "Push/release".into(),
        "programmed" => "Programmed".into(),
        other => other.into(),
    }
}

pub fn lighting(p: &Project, cat: &Catalog, agents: &AgentState, keypads: Vec<KeypadRead>) -> Report {
    let mut r = report("lighting", "Lighting report", p);

    // Loads: the light (fan, outlet) proxies, with the physical device that drives each.
    let mut loads: Vec<((String, String, u32), Vec<String>)> = Vec::new();
    let mut paddles: Vec<((String, String, u32), Vec<String>)> = Vec::new();
    for it in p.items.values() {
        let Some(kind) = load_kind(it.driver.as_deref()) else { continue };
        let physical = it.parent.and_then(|x| p.item(x)).filter(|x| x.kind == ItemKind::Device);
        let model = physical
            .and_then(|d| cat.devices.get(&d.id))
            .map(|d| [d.manufacturer.as_str(), d.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let driver = physical.and_then(|d| d.driver.clone()).unwrap_or_default();
        let (key, room_name) = room(p, it.id);
        let name = p.name_of(it.id);
        loads.push(((key.clone(), lower(&name), it.id), vec![room_name.clone(), name.clone(), kind.into(), model, driver]));
        if let Some(leds) = crate::light_leds::settings(p, it.id) {
            let c = |k: &str| color(leds[k].as_str().unwrap_or_default());
            paddles.push(((key, lower(&name), it.id), vec![room_name, name, c("top_on"), c("top_off"), c("bottom_on"), c("bottom_off")]));
        }
    }
    loads.sort_by(|a, b| a.0.cmp(&b.0));
    paddles.sort_by(|a, b| a.0.cmp(&b.0));
    let mut lt = Table::new("loads", "Loads", &["Room", "Load", "Kind", "Model", "Driver"]).widths(&[0, 24, 10, 30, 36]).group_by(0).empty("No lights in this project.");
    let n_loads = loads.len();
    for (_, row) in loads {
        lt.push(row);
    }
    r.sections.push(Section::new("Loads").block(Block::Table(lt)));
    if !paddles.is_empty() {
        let mut pt = Table::new("paddle_leds", "Paddle LEDs", &["Room", "Load", "Top on", "Top off", "Bottom on", "Bottom off"]).widths(&[0, 32, 17, 17, 17, 17])
            .colors(&[2, 3, 4, 5])
            .group_by(0);
        for (_, row) in paddles {
            pt.push(row);
        }
        r.sections.push(Section::new("Paddle LEDs").block(Block::Table(pt)));
    }

    // Keypads: buttons, LEDs and engraving.
    let mut buttons: Vec<((String, String, u32, u32), Vec<String>)> = Vec::new();
    let mut engraving: Vec<((String, String, u32, u32), Vec<String>)> = Vec::new();
    let mut n_keypads = 0;
    for k in keypads {
        let id = match &k {
            KeypadRead::Buttons(id, _) | KeypadRead::Leds(id, _) => *id,
        };
        let (key, room_name) = room(p, id);
        let name = p.name_of(id);
        match k {
            KeypadRead::Buttons(_, Ok(list)) => {
                n_keypads += 1;
                for b in list {
                    let k = (key.clone(), lower(&name), id, b.id);
                    let text = if b.engraving.trim().is_empty() { b.name.clone() } else { b.engraving.clone() };
                    buttons.push((k.clone(), vec![
                        room_name.clone(), name.clone(), (b.id + 1).to_string(), b.name.clone(), b.slots.to_string(),
                        led_behavior(b.led_behavior), color(&b.on_color), color(&b.off_color), b.engraving.clone(),
                    ]));
                    engraving.push((k, vec![room_name.clone(), name.clone(), (b.id + 1).to_string(), b.slots.to_string(), text]));
                }
            }
            KeypadRead::Leds(_, Ok(list)) => {
                n_keypads += 1;
                for b in list {
                    let led = if b.follow_bound_color { "Follows link colour" } else { "" };
                    buttons.push(((key.clone(), lower(&name), id, b.button), vec![
                        room_name.clone(), name.clone(), (b.button + 1).to_string(), String::new(), String::new(),
                        led.into(), color(&b.on_color), color(&b.off_color), String::new(),
                    ]));
                }
                r.notes.push(format!("{name} ({room_name}) keeps no button names, so it isn't in the engraving list."));
            }
            KeypadRead::Buttons(_, Err(e)) | KeypadRead::Leds(_, Err(e)) => {
                r.notes.push(format!("Couldn't read the buttons of {name} ({room_name}): {e}"));
            }
        }
    }
    buttons.sort_by(|a, b| a.0.cmp(&b.0));
    engraving.sort_by(|a, b| a.0.cmp(&b.0));
    let mut bt = Table::new("keypad_buttons", "Keypad buttons", &["Room", "Keypad", "Position", "Name", "Slots", "LED", "On colour", "Off colour", "Engraving"]).widths(&[0, 16, 8, 14, 6, 15, 12, 12, 17])
        .colors(&[6, 7])
        .group_by(0)
        .empty("No keypads in this project.");
    for (_, row) in buttons {
        bt.push(row);
    }
    let mut et = Table::new("engraving", "Engraving", &["Room", "Keypad", "Position", "Slots", "Text"]).widths(&[0, 30, 12, 10, 48])
        .group_by(0)
        .empty("No keypad buttons to engrave.");
    for (_, row) in engraving {
        et.push(row);
    }
    r.sections.push(Section::new("Keypads").intro("Position 1 is the top of the keypad.").block(Block::Table(bt)));
    r.sections.push(
        Section::new("Engraving list")
            .intro("The text for each keycap: the button's engraving, or its name where none is set. Export it as CSV to order keycaps.")
            .block(Block::Table(et)),
    );

    // Advanced Lighting scenes.
    let mut st = Table::new("scenes", "Scenes", &["Scene", "Room", "Light", "Steps"]).widths(&[0, 22, 28, 50]).group_by(0).empty("No Advanced Lighting scenes.");
    let mut n_scenes = 0;
    if let Some(AgentData::Lighting { scenes }) = c4_ops::scenes::lighting_agent(p).and_then(|a| agents.agent_data.get(&a)) {
        let mut scenes: Vec<_> = scenes.iter().collect();
        scenes.sort_by_key(|s| lower(&s.name));
        n_scenes = scenes.len();
        for s in scenes {
            if s.members.is_empty() {
                st.push(vec![s.name.clone(), String::new(), "(no lights)".into(), String::new()]);
            }
            let mut members: Vec<_> = s.members.iter().collect();
            members.sort_by_key(|m| (room(p, m.device).0, lower(&p.name_of(m.device))));
            for m in members {
                let steps: Vec<String> = m.steps.iter().map(|x| x.text()).collect();
                st.push(vec![s.name.clone(), room(p, m.device).1, p.name_of(m.device), steps.join("; ")]);
            }
        }
    }
    r.sections.push(Section::new("Scenes").block(Block::Table(st)));
    r.facts = vec![fact("Loads", n_loads), fact("Keypads", n_keypads), fact("Scenes", n_scenes)];
    r
}

// ---- System ------------------------------------------------------------------------------------

/// What the system report knows about the controller beyond the project.
#[derive(Default)]
pub struct SystemExtras {
    pub director_name: String,
    pub host: String,
    pub about: Option<c4_sysman::sysinfo::About>,
    pub zigbee: Option<Overview>,
}

fn is_controller(driver: &str) -> bool {
    let d = driver.to_lowercase();
    d.starts_with("controller_") || d.starts_with("control4_controller") || d.contains("_controller_")
}

fn ip_of(p: &Project, id: u32) -> String {
    p.network_bindings.iter().find(|n| n.device == id && n.address_type == 1).map(|n| n.address.clone()).unwrap_or_default()
}

fn model_of(cat: &Catalog, id: u32) -> (String, String, String) {
    match cat.devices.get(&id) {
        Some(d) => (d.manufacturer.clone(), d.model.clone(), d.version.clone()),
        None => Default::default(),
    }
}

pub fn system(p: &Project, cat: &Catalog, info: &DirectorInfo, x: SystemExtras) -> Report {
    let mut r = report("system", "System report", p);
    let count = |k: ItemKind| p.items.values().filter(|i| i.kind == k).count();
    let mut facts: Vec<Fact> = vec![fact("Director", format!("{} ({})", x.director_name, x.host)), fact("OS version", &info.version)];
    if let Some(a) = &x.about {
        if let Some(m) = &a.model {
            facts.push(fact("Controller model", m));
        }
        if !a.service_tag.is_empty() {
            facts.push(fact("Service tag", &a.service_tag));
        }
        if let Some(m) = &a.mac {
            facts.push(fact("MAC address", m));
        }
        if !a.timezone.is_empty() {
            facts.push(fact("Time zone", &a.timezone));
        }
    }
    facts.extend([
        fact("Rooms", count(ItemKind::Room)),
        fact("Devices", count(ItemKind::Device)),
        fact("Agents", count(ItemKind::Agent)),
        fact("Connections made", p.bindings.len()),
        fact("Events with programming", p.programming.values().filter(|c| !c.is_empty()).count()),
    ]);
    r.facts = facts;

    // Controllers: devices running a controller driver, and the one Director runs on.
    let mut ct = Table::new("controllers", "Controllers", &["Controller", "Room", "Model", "Driver", "Address", "Role"])
        .empty("No controller device found in the project.");
    let mut ctrl: Vec<_> = p
        .items
        .values()
        .filter(|i| i.kind == ItemKind::Device && (i.id == info.device_id || i.driver.as_deref().is_some_and(is_controller)))
        .collect();
    ctrl.sort_by_key(|i| (i.id != info.device_id, lower(&p.name_of(i.id))));
    for c in ctrl {
        let (_, model, _) = model_of(cat, c.id);
        let role = if c.id == info.device_id { "Primary (runs Director)" } else { "Secondary" };
        ct.push(vec![p.name_of(c.id), room(p, c.id).1, model, c.driver.clone().unwrap_or_default(), ip_of(p, c.id), role.into()]);
    }
    r.sections.push(Section::new("Controllers").block(Block::Table(ct)));

    // Devices with their drivers and versions, and each driver once.
    let mut devices: Vec<((String, String, u32), Vec<String>)> = Vec::new();
    let mut drivers: std::collections::BTreeMap<String, (String, Vec<String>, usize)> = Default::default();
    for it in p.items.values().filter(|i| i.kind == ItemKind::Device) {
        let (maker, model, version) = model_of(cat, it.id);
        let driver = it.driver.clone().unwrap_or_default();
        let (key, room_name) = room(p, it.id);
        let name = p.name_of(it.id);
        devices.push(((key, lower(&name), it.id), vec![room_name, name, maker, model, driver.clone(), version.clone(), ip_of(p, it.id)]));
        if !driver.is_empty() {
            let title = cat.devices.get(&it.id).map(|d| d.driver_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| it.name.clone());
            let e = drivers.entry(driver.to_lowercase()).or_insert_with(|| (driver.clone(), vec![], 0));
            if e.1.is_empty() {
                e.1.push(title);
            }
            if !version.is_empty() && !e.1[1..].contains(&version) {
                e.1.push(version);
            }
            e.2 += 1;
        }
    }
    devices.sort_by(|a, b| a.0.cmp(&b.0));
    let mut dt = Table::new("devices", "Devices", &["Room", "Device", "Manufacturer", "Model", "Driver", "Version", "IP address"]).widths(&[0, 20, 14, 20, 24, 10, 12])
        .group_by(0)
        .empty("No devices in this project.");
    for (_, row) in devices {
        dt.push(row);
    }
    let mut drt = Table::new("drivers", "Drivers", &["Driver file", "Name", "Version", "Devices"]).empty("No drivers in this project.");
    for (_, (file, names, n)) in drivers {
        drt.push(vec![file, names[0].clone(), names[1..].join(", "), n.to_string()]);
    }
    r.sections.push(Section::new("Devices").block(Block::Table(dt)));
    r.sections.push(Section::new("Drivers").intro("Each driver once, with the versions its devices run.").block(Block::Table(drt)));

    // Zigbee.
    let in_project = p.network_bindings.iter().filter(|n| n.address_type == 3).count();
    let mut zs = Section::new("Zigbee");
    let mut zf = vec![fact("Devices with a Zigbee address", in_project)];
    match &x.zigbee {
        Some(z) => {
            let s = &z.summary;
            zf.extend([
                fact("Meshes", s.meshes),
                fact("Nodes", s.nodes),
                fact("Online", s.online),
                fact("Healthy / warning / critical", format!("{} / {} / {}", s.healthy, s.warning, s.critical)),
            ]);
            let mut mt = Table::new("zigbee", "Zigbee meshes", &["Controller", "Room", "Server", "Channel", "PAN ID", "Access points", "Nodes", "Online", "Needs a look"])
                .empty("No controller runs a Zigbee server.");
            for m in &z.meshes {
                let look = m.nodes.iter().filter(|n| n.health != Health::Healthy).count();
                mt.push(vec![
                    m.name.clone(), m.room.clone().unwrap_or_default(), m.server_state.clone().unwrap_or_default(),
                    m.channel.map(|c| c.to_string()).unwrap_or_default(), m.pan_id.clone().unwrap_or_default(),
                    m.zaps.len().to_string(), m.nodes.len().to_string(), m.nodes.iter().filter(|n| n.online).count().to_string(), look.to_string(),
                ]);
            }
            zs = zs.block(Block::Facts { facts: zf }).block(Block::Table(mt));
            r.notes.extend(z.warnings.iter().cloned());
        }
        None => zs = zs.block(Block::Facts { facts: zf }),
    }
    r.sections.push(zs);

    // Agents.
    let mut at = Table::new("agents", "Agents", &["Agent", "Driver", "Version"]).empty("No agents in this project.");
    let mut agents: Vec<_> = p.items.values().filter(|i| i.kind == ItemKind::Agent).collect();
    agents.sort_by_key(|a| lower(&a.name));
    for a in agents {
        at.push(vec![a.name.clone(), a.driver.clone().unwrap_or_default(), model_of(cat, a.id).2]);
    }
    r.sections.push(Section::new("Agents").block(Block::Table(at)));
    r
}

// ---- Homeowner -------------------------------------------------------------------------------

/// One programmed event's lines as the report reads them from `actions::programming`.
struct Prog {
    name: String,
    lines: Vec<(usize, String, bool, String)>,
}

fn programmed(programming: &Value) -> std::collections::BTreeMap<(u32, u32), Prog> {
    let empty = vec![];
    let mut out = std::collections::BTreeMap::new();
    for e in programming["events"].as_array().unwrap_or(&empty) {
        let lines: Vec<_> = e["lines"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .map(|l| {
                (
                    l["depth"].as_u64().unwrap_or(0) as usize,
                    l["text"].as_str().unwrap_or_default().trim().to_string(),
                    l["enabled"].as_bool().unwrap_or(true),
                    l["role"].as_str().unwrap_or("command").to_string(),
                )
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        let d = e["device"]["id"].as_u64().unwrap_or(0) as u32;
        let ev = e["event"].as_u64().unwrap_or(0) as u32;
        let name = e["event_name"].as_str().unwrap_or_default().to_string();
        out.insert((d, ev), Prog { name, lines });
    }
    out
}

/// What a script does, in a line: its commands in order, without the ones switched off (and
/// what they hold), comments, waits or tests. A script that tests something says it depends.
fn plain_steps(lines: &[(usize, String, bool, String)]) -> Option<String> {
    const MAX: usize = 4;
    let mut steps: Vec<String> = Vec::new();
    let mut skip_below: Option<usize> = None;
    let mut conditional = false;
    for (depth, text, enabled, role) in lines {
        if skip_below.is_some_and(|d| *depth > d) {
            continue;
        }
        skip_below = None;
        if !enabled {
            skip_below = Some(*depth);
            continue;
        }
        match role.as_str() {
            "if" | "while" | "else" => conditional = true,
            "command" | "variable" if !text.is_empty() && !steps.contains(text) => steps.push(text.clone()),
            _ => {}
        }
    }
    if steps.is_empty() {
        return None;
    }
    let more = steps.len().saturating_sub(MAX);
    steps.truncate(MAX);
    let mut s = steps.join("; ");
    if more > 0 {
        s.push_str(&format!("; and {more} more"));
    }
    if conditional {
        s.push_str(" (depending on how things are at the time)");
    }
    Some(s)
}

/// What a device is, in the words of someone who lives with it, from its proxy's driver.
fn plain_kind(driver: Option<&str>) -> &'static str {
    let d = driver.unwrap_or_default().to_ascii_lowercase();
    let d = d.trim_end_matches(".c4i").trim_end_matches(".c4z");
    if is_controller(d) {
        return "Home controller";
    }
    match d {
        "light_v2" | "light" => "Light",
        "fan" => "Fan",
        "outlet_light" | "outlet_module" | "outlet" => "Outlet",
        "keypad_proxy" => "Keypad",
        "tv" => "TV",
        "receiver" => "Receiver",
        "avswitch" => "Audio and video switch",
        "tuner" | "tunerxm" => "Radio tuner",
        "dvd" | "bluray" => "Disc player",
        "satellite" | "cable" => "TV box",
        "media_player" | "media_service" | "digital_audio" => "Music and video player",
        "amplifier" => "Amplifier",
        "thermostatv2" | "thermostat" => "Thermostat",
        "blind" | "blindv2" => "Shades",
        "lock" => "Door lock",
        "camera" => "Camera",
        "security" | "securitypanel" => "Security system",
        "pool" => "Pool and spa",
        "doorstation" | "intercom" => "Door station",
        "relaysingle_relay_c4" | "relaysingle_garagedoor_c4" => "Relay",
        _ if d.starts_with("contactsingle_") => "Sensor",
        _ if d.starts_with("relaysingle_") || d.starts_with("relay") => "Relay",
        _ if d.contains("touch") || d.contains("_t3") || d.contains("_t4") => "Touch screen",
        _ if d.contains("remote") || d.contains("sr260") => "Remote",
        _ if d.contains("speaker") => "Speakers",
        _ => "Device",
    }
}

/// "Every day at 6:30 PM", "Weekdays, 15 minutes before sunset", "On 2026-12-24 at sunset".
fn plain_when(s: &c4_ops::agents::ScheduleSpec) -> String {
    use c4_ops::agents::{Frequency, TimeBase, Weekday};
    let at = match (s.time_base, s.minutes) {
        (TimeBase::Clock, m) => format!("at {}", c4_ops::agents::clock_text(m as i64)),
        (TimeBase::Sunrise, 0) => "at sunrise".into(),
        (TimeBase::Sunset, 0) => "at sunset".into(),
        (b, m) => {
            let what = if b == TimeBase::Sunrise { "sunrise" } else { "sunset" };
            let n = m.unsigned_abs();
            format!("{n} minute{} {} {what}", if n == 1 { "" } else { "s" }, if m < 0 { "before" } else { "after" })
        }
    };
    let mut days = s.days.clone();
    days.sort();
    days.dedup();
    let weekdays = [Weekday::Monday, Weekday::Tuesday, Weekday::Wednesday, Weekday::Thursday, Weekday::Friday];
    let when = match s.repeat {
        Frequency::Once => format!("On {}", s.start_text()),
        Frequency::Daily if s.every <= 1 => "Every day".into(),
        Frequency::Weekly if s.every <= 1 && days.len() == 7 => "Every day".into(),
        Frequency::Weekly if s.every <= 1 && days == weekdays => "Weekdays".into(),
        Frequency::Weekly if s.every <= 1 && days == [Weekday::Sunday, Weekday::Saturday] => "Weekends".into(),
        Frequency::Weekly if s.every <= 1 && !days.is_empty() => {
            let names: Vec<String> = days.iter().map(|d| format!("{d:?}")).collect();
            match names.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("Every {} and {last}", rest.join(", ")),
                _ => format!("Every {}", names.join("")),
            }
        }
        _ => s.repeat_text(),
    };
    let sep = if at.starts_with("at ") { " " } else { ", " };
    let mut out = format!("{when}{sep}{at}");
    if s.randomize_minutes > 0 {
        out.push_str(&format!(", up to {} minutes later at random", s.randomize_minutes));
    }
    if let Some(end) = s.end_date.as_deref().filter(|e| !e.is_empty() && s.repeat != Frequency::Once) {
        out.push_str(&format!(", until {end}"));
    }
    if !s.enabled {
        out.push_str(" (switched off for now)");
    }
    out
}

/// A scene member's level in plain words, from its last step: "40%", "off", "a colour".
fn plain_level(m: &c4_ops::agents::LightingMember) -> String {
    match m.steps.last() {
        Some(s) => match (s.level, s.color) {
            (Some(0), _) => "off".into(),
            (Some(l), Some(_)) => format!("{l}%, coloured"),
            (Some(l), None) => format!("{l}%"),
            (None, Some(_)) => "a new colour".into(),
            (None, None) => "unchanged".into(),
        },
        None => "unchanged".into(),
    }
}

const BUTTON_ACTIONS: [(u32, &str); 5] = [(1, "Press"), (0, "Release"), (2, "Single tap"), (3, "Double tap"), (4, "Triple tap")];

/// The homeowner's guide: room by room, what's there, what each keypad button does, and the
/// house's scenes and schedules, in plain words. `programming` is `actions::programming` for the
/// whole project.
pub fn homeowner(p: &Project, agents: &AgentState, keypads: Vec<KeypadRead>, programming: &Value) -> Report {
    let mut r = report("homeowner", "Your home guide", p);
    let prog = programmed(programming);
    let does = |d: u32, e: u32| prog.get(&(d, e)).and_then(|x| plain_steps(&x.lines));

    struct Room {
        id: u32,
        name: String,
        things: Vec<(String, String, String)>,
        buttons: Vec<((String, u32, u32), Vec<String>)>,
        auto: Vec<(String, Vec<String>)>,
    }
    type Rooms = std::collections::BTreeMap<String, Room>;
    /// The room an item is in, added to the guide the first time something in it is listed.
    fn room_entry<'a>(rooms: &'a mut Rooms, p: &Project, id: u32) -> Option<&'a mut Room> {
        let r = p.room_of(id)?;
        let (key, name) = room(p, id);
        Some(rooms.entry(key).or_insert_with(|| Room { id: r.id, name, things: vec![], buttons: vec![], auto: vec![] }))
    }
    let mut rooms = Rooms::new();

    // What's in each room: a device under the name people know it by; one with several proxies
    // (a receiver with a tuner) once per proxy.
    let mut shown: Vec<(String, u32, &'static str)> = Vec::new();
    for it in p.items.values().filter(|i| i.kind == ItemKind::Device) {
        let proxies: Vec<_> = it.children.iter().filter_map(|c| p.item(*c)).filter(|c| c.kind == ItemKind::Proxy).collect();
        if proxies.len() > 1 {
            for x in proxies {
                shown.push((x.name.clone(), x.id, plain_kind(x.driver.as_deref())));
            }
        } else {
            let kind = match plain_kind(proxies.first().and_then(|x| x.driver.as_deref())) {
                "Device" => plain_kind(it.driver.as_deref()),
                k => k,
            };
            shown.push((p.name_of(it.id), it.id, kind));
        }
    }
    let mut n_things = 0;
    for (name, id, kind) in shown {
        if let Some(room) = room_entry(&mut rooms, p, id) {
            n_things += 1;
            room.things.push((lower(&name), name, kind.into()));
        }
    }

    // Keypad buttons: what a button link controls, and what programming each press runs.
    let keypad_ids: Vec<u32> = keypads.iter().map(|k| match k {
        KeypadRead::Buttons(id, _) | KeypadRead::Leds(id, _) => *id,
    }).collect();
    let mut n_buttons = 0;
    for k in keypads {
        let (id, list) = match k {
            KeypadRead::Buttons(id, Ok(list)) => (id, list),
            KeypadRead::Buttons(id, Err(e)) => {
                r.notes.push(format!("Couldn't read the buttons of {} ({}): {e}", p.name_of(id), room(p, id).1));
                continue;
            }
            // Older keypads keep no button names: their programmed events are listed with the room's other automatic actions.
            KeypadRead::Leds(..) => continue,
        };
        if room_entry(&mut rooms, p, id).is_none() {
            continue;
        }
        let keypad = p.name_of(id);
        let device = p.item(id).and_then(|i| i.parent);
        for b in list {
            let mut what: Vec<String> = Vec::new();
            // ponytail: a button's link is matched by its connection name, else by the id 300 + 3 × button id
            // seen on one keypad (c4_ops::keypad); a keypad that numbers them otherwise shows only its programming.
            let link = format!("{} Button Link", b.name);
            let mut linked: Vec<String> = Vec::new();
            for bd in p.bindings.iter().filter(|x| x.classes.iter().any(|c| c.eq_ignore_ascii_case("BUTTON_LINK"))) {
                let ours = |d: u32| d == id || Some(d) == device;
                let peer = if ours(bd.consumer_device) && (bd.consumer_name.eq_ignore_ascii_case(&link) || bd.consumer_binding == 300 + 3 * b.id) {
                    bd.provider_device
                } else if ours(bd.provider_device) && bd.provider_binding == 300 + 3 * b.id {
                    bd.consumer_device
                } else {
                    continue;
                };
                let n = p.name_of(peer);
                if !linked.contains(&n) {
                    linked.push(n);
                }
            }
            if !linked.is_empty() {
                what.push(format!("Controls {}", linked.join(", ")));
            }
            for (code, action) in BUTTON_ACTIONS {
                if let Some(s) = does(id, 5000 + 100 * b.id + code) {
                    what.push(format!("{action}: {s}"));
                }
            }
            let label = if b.engraving.trim().is_empty() { b.name.clone() } else { b.engraving.trim().to_string() };
            let text = if what.is_empty() { "Not set up yet".to_string() } else { what.join(". ") };
            n_buttons += 1;
            if let Some(room) = room_entry(&mut rooms, p, id) {
                room.buttons.push(((lower(&keypad), id, b.id), vec![keypad.clone(), label, text]));
            }
        }
    }

    // Everything else that runs by itself in a room: a door opening, motion, the room's own events.
    let schedulers: Vec<u32> = agents.schedules.keys().copied().collect();
    for ((d, e), x) in &prog {
        let is_button = (5000..10000).contains(e) && keypad_ids.contains(d) && p.item(*d).and_then(|i| i.driver.as_deref()).is_some_and(|f| f.eq_ignore_ascii_case("keypad_proxy.c4i"));
        if is_button || schedulers.contains(d) {
            continue;
        }
        let Some(steps) = plain_steps(&x.lines) else { continue };
        let who = p.name_of(*d);
        let when = if x.name.is_empty() { format!("Event {e}") } else { x.name.clone() };
        let Some(room) = room_entry(&mut rooms, p, *d) else { continue };
        room.auto.push((format!("{}\u{1f}{}", lower(&who), lower(&when)), vec![who, when, steps]));
    }

    let n_rooms = rooms.len();
    for (_, mut room) in rooms {
        let mut s = Section::new(room.name.clone()).room();
        room.things.sort();
        let mut t = Table::new(&format!("room_{}_things", room.id), "In this room", &["Name", "What it is"]).widths(&[60, 40]).empty("Nothing is set up in this room.");
        for (_, n, k) in room.things {
            t.push(vec![n, k]);
        }
        s = s.block(Block::Table(t));
        if !room.buttons.is_empty() {
            room.buttons.sort_by(|a, b| a.0.cmp(&b.0));
            let mut bt = Table::new(&format!("room_{}_buttons", room.id), "Keypad buttons", &["Keypad", "Button", "What it does"]).widths(&[0, 28, 72]).group_by(0);
            for (_, row) in room.buttons {
                bt.push(row);
            }
            s = s.block(Block::Table(bt));
        }
        if !room.auto.is_empty() {
            room.auto.sort_by(|a, b| a.0.cmp(&b.0));
            let mut at = Table::new(&format!("room_{}_automatic", room.id), "Things that happen by themselves", &["Device", "When", "What happens"]).widths(&[22, 28, 50]);
            for (_, row) in room.auto {
                at.push(row);
            }
            s = s.block(Block::Table(at));
        }
        r.sections.push(s);
    }

    // Scenes, house-wide: which lights each sets, by room.
    let mut st = Table::new("scenes", "Lighting scenes", &["Scene", "What it sets"]).widths(&[28, 72]).empty("No lighting scenes are set up.");
    let mut n_scenes = 0;
    if let Some(AgentData::Lighting { scenes }) = c4_ops::scenes::lighting_agent(p).and_then(|a| agents.agent_data.get(&a)) {
        let mut scenes: Vec<_> = scenes.iter().collect();
        scenes.sort_by_key(|s| lower(&s.name));
        for s in scenes {
            n_scenes += 1;
            let mut by_room: Vec<(String, String, Vec<String>)> = Vec::new();
            let mut members: Vec<_> = s.members.iter().collect();
            members.sort_by_key(|m| (room(p, m.device).0, lower(&p.name_of(m.device))));
            for m in members {
                let (k, rn) = room(p, m.device);
                let light = format!("{} {}", p.name_of(m.device), plain_level(m));
                match by_room.last_mut() {
                    Some((lk, _, list)) if *lk == k => list.push(light),
                    _ => by_room.push((k, rn, vec![light])),
                }
            }
            let text = if by_room.is_empty() {
                "No lights yet".to_string()
            } else {
                by_room.into_iter().map(|(_, rn, l)| format!("{rn}: {}", l.join(", "))).collect::<Vec<_>>().join("; ")
            };
            st.push(vec![s.name.clone(), text]);
        }
    }
    r.sections.push(Section::new("Lighting scenes").intro("A scene sets several lights at once, from a keypad button, a touch screen or the app.").block(Block::Table(st)));

    // Schedules people made (not the controller's own housekeeping), with what each does.
    let mut sch = Table::new("schedules", "Schedules", &["Name", "When", "What happens"]).widths(&[24, 34, 42]).empty("Nothing runs on a schedule.");
    let mut entries: Vec<(u32, &c4_ops::agents::ScheduleEntry)> =
        agents.schedules.iter().flat_map(|(a, list)| list.iter().map(move |e| (*a, e))).filter(|(_, e)| !e.hidden && e.creator == 0).collect();
    entries.sort_by_key(|(_, e)| lower(&e.spec.name));
    for (agent, e) in &entries {
        let what = does(*agent, e.id).unwrap_or_else(|| "Nothing yet".into());
        sch.push(vec![e.spec.name.clone(), plain_when(&e.spec), what]);
    }
    r.sections.push(Section::new("Schedules").intro("What the house does on its own at set times. Sunrise and sunset follow the house's location.").block(Block::Table(sch)));

    r.facts = vec![
        fact("Rooms", n_rooms),
        fact("Things set up", n_things),
        fact("Keypad buttons", n_buttons),
        fact("Lighting scenes", n_scenes),
        fact("Schedules", entries.len()),
    ];
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project::parse(include_str!("../../../c4-project/tests/fixtures/sample-project.xml")).unwrap()
    }

    #[test]
    fn address_settings_are_recognised() {
        for yes in ["IP Address", "Device IP Address", "ip_address", "Host", "MAC Address", "IP"] {
            assert!(is_address_setting(yes), "{yes}");
        }
        for no in ["Ship Date", "Hostage", "Password", "Volume"] {
            assert!(!is_address_setting(no), "{no}");
        }
    }

    #[test]
    fn connections_are_grouped_by_room_with_peers_named() {
        let p = project();
        let cat = Catalog::default();
        let wiring = crate::views::connections(&p, &cat, None, None, false);
        let r = connections(&p, &wiring);
        assert_eq!(r.kind, "connections");
        let net = r.table("network").unwrap();
        assert_eq!(net.rows.len(), p.network_bindings.len() + net.rows.iter().filter(|x| x[2].starts_with("Setting")).count());
        // Rows are sorted so every room's rows are together.
        let rooms: Vec<&str> = net.rows.iter().map(|x| x[0].as_str()).collect();
        let mut seen: Vec<&str> = vec![];
        for r in rooms {
            if seen.last() != Some(&r) {
                assert!(!seen.contains(&r), "{r} appears twice");
                seen.push(r);
            }
        }
    }

    #[test]
    fn connection_classes_read_as_the_app_shows_them() {
        assert_eq!(class_label("AUDIO_SELECTION"), "Audio end-point");
        assert_eq!(class_label("IR_OUT"), "IR");
        assert_eq!(class_label("DIGITAL_COAX"), "Coax digital");
        assert_eq!(class_label("HDMI"), "HDMI");
        assert_eq!(class_label("LIGHT_V2"), "Light v2");
        assert_eq!(class_label("TV"), "TV");
        assert_eq!(class_label("ZIGBEE"), "Zigbee");
    }

    #[test]
    fn keypad_buttons_go_to_the_engraving_list() {
        let p = project();
        let id = *p.items.keys().find(|i| p.items[i].kind == ItemKind::Device).unwrap();
        let b = |id: u32, name: &str, engraving: &str| KeypadButton {
            id, name: name.into(), slots: 1, led_behavior: 0, on_color: "0000FF".into(), off_color: "000000".into(),
            current_color: String::new(), engraving: engraving.into(),
        };
        let reads = vec![
            KeypadRead::Buttons(id, Ok(vec![b(1, "Off", ""), b(0, "On", "WELCOME")])),
            KeypadRead::Buttons(999_999, Err("no answer".into())),
        ];
        let r = lighting(&p, &Catalog::default(), &AgentState::default(), reads);
        let e = r.table("engraving").unwrap();
        assert_eq!(e.rows.len(), 2);
        // Top first; the engraving wins over the name.
        assert_eq!(e.rows[0][2], "1");
        assert_eq!(e.rows[0][4], "WELCOME");
        assert_eq!(e.rows[1][4], "Off");
        let k = r.table("keypad_buttons").unwrap();
        assert_eq!(k.rows[0][6], "0000ff");
        assert!(r.notes.iter().any(|n| n.contains("no answer")));
        assert!(e.to_csv().starts_with("Room,Keypad,Position,Slots,Text\n"));
    }

    #[test]
    fn programming_lists_each_event_once_with_its_lines() {
        let p = project();
        let id = *p.items.keys().next().unwrap();
        let v = serde_json::json!({ "events": [
            { "device": { "id": id, "name": "Thing" }, "event": 1, "event_name": "When pushed",
              "lines": [{ "depth": 0, "text": "If on", "enabled": true }, { "depth": 1, "text": "Turn off", "enabled": false }] },
            { "device": { "id": id, "name": "Thing" }, "event": 2, "event_name": "Empty", "lines": [] },
        ] });
        let r = programming(&p, &v);
        let t = r.table("events").unwrap();
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.rows[0][3], "2");
        assert_eq!(t.rows[0][4], "1");
        let md = r.to_markdown();
        assert!(md.contains("### When pushed (Thing)\n\n- If on\n  - ~~Turn off~~ (disabled)"));
    }

    #[test]
    fn system_lists_devices_and_agents() {
        let p = project();
        let info = DirectorInfo {
            host: "vd.local".into(), name: "Home".into(), uuid: String::new(), device_id: 0, version: "3.3.3".into(),
            verified_version: true, server_fingerprint: String::new(),
        };
        let r = system(&p, &Catalog::default(), &info, SystemExtras { director_name: "Home".into(), host: "vd.local".into(), ..Default::default() });
        assert!(r.facts.iter().any(|f| f.label == "OS version" && f.value == "3.3.3"));
        let devices = p.items.values().filter(|i| i.kind == ItemKind::Device).count();
        assert_eq!(r.table("devices").unwrap().rows.len(), devices);
        assert!(r.table("agents").unwrap().rows.iter().any(|a| a[1] == "control4_agent_scheduler.c4i"));
    }

    #[test]
    fn homeowner_guide_goes_room_by_room_in_plain_words() {
        let p = project();
        let kp = *p.items.keys().find(|i| p.items[i].kind == ItemKind::Device && p.room_of(**i).is_some()).unwrap();
        let b = |id: u32, name: &str, engraving: &str| KeypadButton {
            id, name: name.into(), slots: 1, led_behavior: 0, on_color: "0000FF".into(), off_color: "000000".into(),
            current_color: String::new(), engraving: engraving.into(),
        };
        let prog = serde_json::json!({ "events": [
            { "device": { "id": kp }, "event": 5001, "event_name": "On Pressed",
              "lines": [{ "depth": 0, "text": "Turn on Living TV", "enabled": true, "role": "command" },
                        { "depth": 0, "text": "Say hello", "enabled": true, "role": "comment" },
                        { "depth": 0, "text": "If dark", "enabled": false, "role": "if" },
                        { "depth": 1, "text": "Turn on Porch", "enabled": true, "role": "command" }] },
        ] });
        let reads = vec![KeypadRead::Buttons(kp, Ok(vec![b(0, "On", "WELCOME"), b(1, "Off", "")]))];
        let r = homeowner(&p, &AgentState::default(), reads, &prog);
        assert_eq!(r.kind, "homeowner");
        let t = r.table(&format!("room_{}_buttons", p.room_of(kp).unwrap().id)).unwrap();
        assert_eq!(t.rows[0][1], "WELCOME");
        assert_eq!(t.rows[0][2], "Press: Turn on Living TV");
        assert_eq!(t.rows[1][2], "Not set up yet");
        assert!(r.sections.iter().any(|s| s.room));
        assert!(r.table("scenes").is_some() && r.table("schedules").is_some());
        // Nothing technical: no driver file names.
        assert!(!r.to_markdown().contains(".c4"), "{}", r.to_markdown());
    }

    #[test]
    fn schedules_read_as_people_say_them() {
        use c4_ops::agents::{Frequency, ScheduleSpec, TimeBase, Weekday};
        let mut s = ScheduleSpec {
            name: "Porch".into(), enabled: true, time_base: TimeBase::Sunset, minutes: -15, randomize_minutes: 0,
            start_date: "2026-01-01".into(), start_on: None, repeat: Frequency::Weekly, every: 1,
            days: vec![Weekday::Monday, Weekday::Tuesday, Weekday::Wednesday, Weekday::Thursday, Weekday::Friday], end_date: None,
        };
        assert_eq!(plain_when(&s), "Weekdays, 15 minutes before sunset");
        s.time_base = TimeBase::Clock;
        s.minutes = 1110;
        s.repeat = Frequency::Daily;
        assert_eq!(plain_when(&s), "Every day at 6:30 PM");
        s.repeat = Frequency::Weekly;
        s.days = vec![Weekday::Friday, Weekday::Monday];
        assert_eq!(plain_when(&s), "Every Monday and Friday at 6:30 PM");
    }

    #[test]
    fn plain_steps_drop_what_is_switched_off() {
        let l = |d: usize, t: &str, on: bool, role: &str| (d, t.to_string(), on, role.to_string());
        let lines = vec![l(0, "A", true, "command"), l(0, "If x", false, "if"), l(1, "B", true, "command"), l(0, "C", true, "command")];
        assert_eq!(plain_steps(&lines).as_deref(), Some("A; C"));
        let lines = vec![l(0, "If x", true, "if"), l(1, "B", true, "command")];
        assert_eq!(plain_steps(&lines).as_deref(), Some("B (depending on how things are at the time)"));
        assert_eq!(plain_steps(&[l(0, "note", true, "comment")]), None);
    }
}
