//! Juniper House, the sample project: six rooms on two floors with lights, keypads, a living
//! room AV system, a bedroom TV, a thermostat, a door lock, a camera, a touch screen, a little
//! programming and two problems for the Doctor to find (a TV that is offline and a camera that
//! was never identified). Every name, address and driver file is made up.
//!
//! The house is written once, as [`items`], and rendered two ways: the project document `Upload`
//! answers ([`upload_xml`]) and the driver definitions `GetItems` answers ([`items_xml`]).

use std::collections::BTreeMap;
use std::fmt::Write;

/// The project's name, as the tree and the window show it.
pub const PROJECT: &str = "Juniper House";
/// The pretend controller's item id: the Director's own device.
pub const CONTROLLER: u32 = 20;
/// The owner of project variables (`deviceid` of a variable added in Programming).
pub const VARIABLES: u32 = 100001;

pub(crate) struct Conn {
    pub id: u32,
    pub name: &'static str,
    pub consumer: bool,
    /// 1 control, 4 network, 5 audio/video, 6 room control, 7 room end-points.
    pub kind: u32,
    pub classes: &'static [&'static str],
}

pub(crate) struct Cmd {
    pub name: &'static str,
    pub description: &'static str,
    /// (name, type)
    pub params: &'static [(&'static str, &'static str)],
}

pub(crate) struct Prop {
    pub name: &'static str,
    pub kind: &'static str,
    pub value: &'static str,
    pub items: &'static [&'static str],
    pub readonly: bool,
}

#[derive(Default)]
pub(crate) struct Def {
    pub manufacturer: &'static str,
    pub model: &'static str,
    pub name: &'static str,
    pub control: &'static str,
    pub proxies: Vec<&'static str>,
    pub connections: Vec<Conn>,
    pub events: Vec<(u32, &'static str)>,
    pub commands: Vec<Cmd>,
    pub properties: Vec<Prop>,
    pub capabilities: Vec<(&'static str, &'static str)>,
}

/// One project item, flat: `parent` places it in the tree.
pub(crate) struct Node {
    pub id: u32,
    pub parent: Option<u32>,
    pub name: &'static str,
    /// Director's item type: 1 project, 2 site, 3 building, 4 floor, 8 room, 6 device, 7 proxy, 9 agent.
    pub kind: u32,
    pub driver: &'static str,
    /// Extra `<itemdata>` children.
    pub itemdata: String,
    /// The item's saved state (unescaped; escaped when written).
    pub state: String,
    pub def: Option<Def>,
}

fn node(id: u32, parent: u32, name: &'static str, kind: u32, driver: &'static str) -> Node {
    Node { id, parent: Some(parent), name, kind, driver, itemdata: String::new(), state: String::new(), def: None }
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const NETWORK: Conn = Conn { id: 6001, name: "Network Connection", consumer: true, kind: 4, classes: &["TCP"] };

fn persisted(props: &[Prop]) -> String {
    let mut s = String::from("<lua_gen_persisting><properties>");
    for p in props {
        let _ = write!(s, "<property><name>{}</name><value>{}</value></property>", esc(p.name), esc(p.value));
    }
    s.push_str("</properties></lua_gen_persisting>");
    s
}

fn prop(name: &'static str, value: &'static str) -> Prop {
    Prop { name, kind: "STRING", value, items: &[], readonly: false }
}

fn version_prop(v: &'static str) -> Prop {
    Prop { name: "Driver Version", kind: "STRING", value: v, items: &[], readonly: true }
}

fn debug_prop() -> Prop {
    Prop { name: "Debug Mode", kind: "LIST", value: "Off", items: &["Off", "On"], readonly: false }
}

/// A device and its one proxy, both named `name`.
#[allow(clippy::too_many_arguments)]
fn device(
    out: &mut Vec<Node>,
    id: u32,
    room: u32,
    name: &'static str,
    driver: &'static str,
    mut def: Def,
    proxy_driver: &'static str,
    proxy_def: Def,
) {
    let mut d = node(id, room, name, 6, driver);
    d.state = persisted(&def.properties);
    def.proxies = vec![proxy_driver.trim_end_matches(".c4i")];
    d.def = Some(def);
    out.push(d);
    let mut p = node(id + 1, id, name, 7, proxy_driver);
    p.def = Some(proxy_def);
    out.push(p);
}

fn light(out: &mut Vec<Node>, id: u32, room: u32, name: &'static str, dimmer: bool) {
    let (driver, model) = if dimmer { ("juniper_dimmer.c4z", "Wall Dimmer") } else { ("juniper_switch.c4z", "Wall Switch") };
    let def = Def {
        manufacturer: "Juniper Labs",
        model,
        name: model,
        control: "ZigBee",
        properties: vec![version_prop("104"), prop("Ramp Rate (ms)", "750"), debug_prop()],
        ..Default::default()
    };
    let mut commands = vec![
        Cmd { name: "ON", description: "Turn on NAME", params: &[] },
        Cmd { name: "OFF", description: "Turn off NAME", params: &[] },
        Cmd { name: "TOGGLE", description: "Toggle NAME", params: &[] },
    ];
    if dimmer {
        commands.push(Cmd { name: "SET_LEVEL", description: "Set NAME level to LEVEL", params: &[("LEVEL", "RANGED_INTEGER")] });
        commands.push(Cmd {
            name: "RAMP_TO_LEVEL",
            description: "Ramp NAME to LEVEL over TIME",
            params: &[("LEVEL", "RANGED_INTEGER"), ("TIME", "INTEGER")],
        });
    }
    let proxy = Def {
        model: "Light",
        name: "Light",
        commands,
        connections: vec![Conn { id: 300, name: "Light Group", consumer: false, kind: 1, classes: &["LIGHT"] }],
        capabilities: vec![("dimmer", if dimmer { "True" } else { "False" }), ("set_level", if dimmer { "True" } else { "False" }), ("has_button_events", "False")],
        ..Default::default()
    };
    device(out, id, room, name, driver, def, "light_v2.c4i", proxy);
}

fn keypad(out: &mut Vec<Node>, id: u32, room: u32, name: &'static str) {
    let def = Def {
        manufacturer: "Juniper Labs",
        model: "Three-Button Keypad",
        name: "Three-Button Keypad",
        control: "ZigBee",
        properties: vec![version_prop("57"), debug_prop()],
        ..Default::default()
    };
    let proxy = Def {
        model: "Keypad",
        name: "Keypad",
        commands: vec![Cmd { name: "PUSH_BUTTON", description: "Push NAME button BUTTON_ID", params: &[("BUTTON_ID", "INTEGER")] }],
        ..Default::default()
    };
    device(out, id, room, name, "juniper_keypad.c4z", def, "keypad_proxy.c4i", proxy);
}

fn tv(out: &mut Vec<Node>, id: u32, room: u32, name: &'static str, address: &'static str) {
    let def = Def {
        manufacturer: "Juniper Labs",
        model: "JL-65 Panel",
        name: "Juniper Panel TV",
        control: "IP",
        connections: vec![NETWORK],
        properties: vec![version_prop("212"), Prop { name: "IP Address", kind: "STRING", value: address, items: &[], readonly: true }, debug_prop()],
        ..Default::default()
    };
    let proxy = Def {
        model: "TV",
        name: "TV",
        connections: vec![
            Conn { id: 1000, name: "HDMI 1", consumer: true, kind: 5, classes: &["HDMI"] },
            Conn { id: 1001, name: "HDMI 2", consumer: true, kind: 5, classes: &["HDMI"] },
            Conn { id: 7000, name: "TV Out Video End-Point", consumer: false, kind: 7, classes: &["VIDEO_SELECTION"] },
        ],
        commands: vec![
            Cmd { name: "ON", description: "Turn on the NAME", params: &[] },
            Cmd { name: "OFF", description: "Turn off the NAME", params: &[] },
            Cmd { name: "SET_VOLUME_LEVEL", description: "Set volume to LEVEL on the NAME", params: &[("LEVEL", "RANGED_INTEGER")] },
            Cmd { name: "SET_INPUT", description: "Set input to INPUT on the NAME", params: &[("INPUT", "INTEGER")] },
        ],
        capabilities: vec![("has_discrete_input_select", "True"), ("has_discrete_volume_control", "True"), ("has_toggle_mute_control", "True")],
        ..Default::default()
    };
    device(out, id, room, name, "juniper_tv_ip.c4z", def, "tv.c4i", proxy);
}

fn room(id: u32, floor: u32, name: &'static str, lists: &[(&str, &[u32])]) -> Node {
    let mut r = node(id, floor, name, 8, "roomdevice.c4i");
    r.itemdata = "<config_data_file>roomdevice.c4i</config_data_file>".into();
    let mut state = String::from("<RoomDeviceData><RoomDeviceDataVersion>1.0.0.3</RoomDeviceDataVersion><RoomHidden>False</RoomHidden>");
    for (list, devices) in lists {
        let _ = write!(state, "<{list}>");
        for d in *devices {
            let _ = write!(state, "<device><deviceid>{d}</deviceid><order>4294967295</order><hidden>0</hidden></device>");
        }
        let _ = write!(state, "</{list}>");
    }
    state.push_str("</RoomDeviceData>");
    r.state = state;
    r.def = Some(Def {
        connections: vec![
            Conn { id: 1, name: "Video End-Point", consumer: true, kind: 7, classes: &["VIDEO_SELECTION"] },
            Conn { id: 2, name: "Audio End-Point 1", consumer: true, kind: 7, classes: &["AUDIO_SELECTION"] },
            Conn { id: 3, name: "Video's Audio End-Point 1", consumer: true, kind: 7, classes: &["AUDIO_SELECTION"] },
        ],
        commands: vec![
            Cmd { name: "ROOM_OFF", description: "Turn off NAME", params: &[] },
            Cmd { name: "SELECT_VIDEO_DEVICE", description: "Watch DEVICE in NAME", params: &[("deviceid", "INTEGER")] },
        ],
        ..Default::default()
    });
    r
}

/// Every item in the house, parents before children.
pub(crate) fn items() -> Vec<Node> {
    let mut out = Vec::new();
    let project = Node {
        id: 1,
        parent: None,
        name: PROJECT,
        kind: 1,
        driver: "",
        itemdata: "<uuid>4a1d0c5e-8f3b-4c2a-9e71-6d0b2f9a3c11</uuid><project_version>10</project_version>".into(),
        state: String::new(),
        def: None,
    };
    out.push(project);
    let mut site = node(2, 1, "Home", 2, "");
    site.itemdata = "<large_image>locations_lg/site.gif</large_image>".into();
    out.push(site);
    let mut building = node(3, 2, PROJECT, 3, "");
    building.itemdata = "<large_image>locations_lg/building.gif</large_image>".into();
    out.push(building);
    let mut main = node(4, 3, "Main Floor", 4, "");
    main.itemdata = "<large_image>locations_lg/floor.gif</large_image>".into();
    out.push(main);
    let mut upstairs = node(5, 3, "Upstairs", 4, "");
    upstairs.itemdata = "<large_image>locations_lg/floor.gif</large_image>".into();
    out.push(upstairs);

    out.push(room(10, 4, "Kitchen", &[("OrderedLightList", &[31, 33]), ("OrderedWatchList", &[]), ("OrderedListenList", &[])]));
    out.push(room(11, 4, "Living Room", &[("OrderedWatchList", &[65]), ("OrderedListenList", &[65]), ("OrderedLightList", &[35])]));
    out.push(room(12, 4, "Dining Room", &[("OrderedLightList", &[37])]));
    out.push(room(15, 4, "Patio", &[("OrderedLightList", &[43])]));
    out.push(room(13, 5, "Primary Bedroom", &[("OrderedWatchList", &[]), ("OrderedLightList", &[39])]));
    out.push(room(14, 5, "Office", &[("OrderedLightList", &[41])]));

    // The controller, in the office closet.
    device(
        &mut out,
        CONTROLLER,
        14,
        "Juniper Controller",
        "juniper_controller.c4i",
        Def { manufacturer: "Juniper Labs", model: "JC-1 Controller", name: "Controller", control: "IP", ..Default::default() },
        "controller.c4i",
        Def {
            model: "Controller",
            name: "Controller",
            connections: vec![Conn { id: 4000, name: "Audio Out", consumer: false, kind: 5, classes: &["STEREO"] }],
            ..Default::default()
        },
    );

    light(&mut out, 30, 10, "Kitchen Pendants", true);
    light(&mut out, 32, 10, "Kitchen Cans", true);
    light(&mut out, 34, 11, "Living Room Lamps", true);
    light(&mut out, 36, 12, "Dining Chandelier", true);
    light(&mut out, 38, 13, "Bedroom Lights", true);
    light(&mut out, 40, 14, "Office Lights", false);
    light(&mut out, 42, 15, "Porch Light", false);

    keypad(&mut out, 50, 10, "Kitchen Keypad");
    keypad(&mut out, 52, 11, "Entry Keypad");

    // Living room AV: streamer → receiver → TV.
    tv(&mut out, 60, 11, "Living Room TV", "192.168.50.31");
    device(
        &mut out,
        62,
        11,
        "Living Room Receiver",
        "juniper_avr_ip.c4z",
        Def {
            manufacturer: "Juniper Labs",
            model: "JR-7 Receiver",
            name: "Juniper Receiver",
            control: "IP",
            connections: vec![NETWORK],
            properties: vec![version_prop("88"), Prop { name: "IP Address", kind: "STRING", value: "192.168.50.32", items: &[], readonly: true }, debug_prop()],
            ..Default::default()
        },
        "receiver.c4i",
        Def {
            model: "Receiver",
            name: "Receiver",
            connections: vec![
                Conn { id: 3000, name: "HDMI In 1", consumer: true, kind: 5, classes: &["HDMI"] },
                Conn { id: 3001, name: "HDMI In 2", consumer: true, kind: 5, classes: &["HDMI"] },
                Conn { id: 2000, name: "HDMI Out", consumer: false, kind: 5, classes: &["HDMI"] },
                Conn { id: 7000, name: "Main Zone Room Selection", consumer: false, kind: 7, classes: &["AUDIO_SELECTION", "AUDIO_VOLUME", "VIDEO_SELECTION"] },
            ],
            commands: vec![
                Cmd { name: "ON", description: "Turn on the NAME", params: &[] },
                Cmd { name: "OFF", description: "Turn off the NAME", params: &[] },
                Cmd { name: "SET_VOLUME_LEVEL", description: "Set volume to LEVEL on the NAME", params: &[("LEVEL", "RANGED_INTEGER")] },
            ],
            capabilities: vec![("has_discrete_volume_control", "True"), ("has_discrete_mute_control", "True")],
            ..Default::default()
        },
    );
    device(
        &mut out,
        64,
        11,
        "Living Room Streamer",
        "juniper_streamer_ip.c4z",
        Def {
            manufacturer: "Juniper Labs",
            model: "JS-4K Streamer",
            name: "Juniper Streamer",
            control: "IP",
            connections: vec![NETWORK],
            properties: vec![version_prop("31"), Prop { name: "IP Address", kind: "STRING", value: "192.168.50.33", items: &[], readonly: true }, debug_prop()],
            ..Default::default()
        },
        "media_player.c4i",
        Def {
            model: "Media Player",
            name: "Media Player",
            connections: vec![Conn { id: 2000, name: "HDMI Out", consumer: false, kind: 5, classes: &["HDMI"] }],
            commands: vec![
                Cmd { name: "PLAY", description: "Play on the NAME", params: &[] },
                Cmd { name: "PAUSE", description: "Pause the NAME", params: &[] },
            ],
            ..Default::default()
        },
    );
    // Offline: the Doctor's first finding.
    tv(&mut out, 66, 13, "Bedroom TV", "192.168.50.34");

    device(
        &mut out,
        70,
        11,
        "Hallway Thermostat",
        "juniper_thermostat.c4z",
        Def {
            manufacturer: "Juniper Labs",
            model: "JT-2 Thermostat",
            name: "Juniper Thermostat",
            control: "IP",
            connections: vec![NETWORK],
            properties: vec![
                version_prop("19"),
                Prop { name: "Scale", kind: "LIST", value: "Fahrenheit", items: &["Fahrenheit", "Celsius"], readonly: false },
                debug_prop(),
            ],
            ..Default::default()
        },
        "thermostatV2.c4i",
        Def {
            model: "Thermostat",
            name: "Thermostat",
            commands: vec![
                Cmd { name: "SET_SETPOINT_HEAT", description: "Set NAME heat setpoint to SETPOINT", params: &[("SETPOINT", "RANGED_FLOAT")] },
                Cmd { name: "SET_SETPOINT_COOL", description: "Set NAME cool setpoint to SETPOINT", params: &[("SETPOINT", "RANGED_FLOAT")] },
                Cmd { name: "SET_MODE_HVAC", description: "Set NAME mode to MODE", params: &[("MODE", "LIST")] },
            ],
            ..Default::default()
        },
    );

    device(
        &mut out,
        80,
        10,
        "Kitchen Touch Screen",
        "uidevice_juniper_t8.c4i",
        Def { manufacturer: "Juniper Labs", model: "T8 Tabletop", name: "Touch Screen", control: "IP", connections: vec![NETWORK], ..Default::default() },
        "uidevice.c4i",
        Def { model: "Touch Screen", name: "Touch Screen", ..Default::default() },
    );

    // Never identified: the Doctor's second finding.
    device(
        &mut out,
        85,
        15,
        "Patio Camera",
        "juniper_camera_ip.c4z",
        Def {
            manufacturer: "Juniper Labs",
            model: "JC-180 Camera",
            name: "Juniper Camera",
            control: "IP",
            connections: vec![NETWORK],
            properties: vec![version_prop("12"), prop("Stream Path", "/live/main"), debug_prop()],
            ..Default::default()
        },
        "camera.c4i",
        Def { model: "Camera", name: "Camera", ..Default::default() },
    );

    device(
        &mut out,
        90,
        11,
        "Front Door Lock",
        "juniper_lock.c4z",
        Def {
            manufacturer: "Juniper Labs",
            model: "JL-D Deadbolt",
            name: "Juniper Deadbolt",
            control: "ZigBee",
            properties: vec![version_prop("23"), prop("Auto Lock (s)", "120"), debug_prop()],
            ..Default::default()
        },
        "lock.c4i",
        Def {
            model: "Lock",
            name: "Lock",
            commands: vec![
                Cmd { name: "LOCK", description: "Lock the NAME", params: &[] },
                Cmd { name: "UNLOCK", description: "Unlock the NAME", params: &[] },
            ],
            ..Default::default()
        },
    );

    let mut scheduler = node(100100, 1, "Scheduler", 9, "control4_agent_scheduler.c4i");
    scheduler.def = Some(Def { model: "Scheduler", name: "Scheduler", ..Default::default() });
    out.push(scheduler);
    for n in &mut out {
        if n.kind >= 6 && n.itemdata.is_empty() && !n.driver.is_empty() {
            n.itemdata = format!("<config_data_file>{}</config_data_file>", n.driver);
        }
    }
    out
}

/// Kitchen keypad: Pendants, Cans, All Off. Entry keypad: Welcome, Movie, Goodnight.
pub(crate) fn keypad_buttons(proxy: u32) -> &'static [(u32, &'static str)] {
    match proxy {
        51 => &[(1, "Pendants"), (2, "Cans"), (3, "All Off")],
        53 => &[(1, "Welcome"), (2, "Movie"), (3, "Goodnight")],
        _ => &[],
    }
}

/// (provider device, provider binding, consumer device, consumer binding, consumer name, class)
const BINDINGS: &[(u32, u32, u32, u32, &str, &str)] = &[
    (65, 2000, 63, 3000, "HDMI In 1", "HDMI"),
    (63, 2000, 61, 1000, "HDMI 1", "HDMI"),
    (61, 7000, 11, 1, "Video End-Point", "VIDEO_SELECTION"),
    (63, 7000, 11, 2, "Audio End-Point 1", "AUDIO_SELECTION"),
    (63, 7000, 11, 3, "Video's Audio End-Point 1", "AUDIO_SELECTION"),
    (67, 7000, 13, 1, "Video End-Point", "VIDEO_SELECTION"),
];

/// (device, address, uuid, search type, status)
const NETWORK_BINDINGS: &[(u32, &str, &str, &str, &str)] = &[
    (60, "192.168.50.31", "juniper:tv-6a01", "juniper:tv", "online"),
    (62, "192.168.50.32", "juniper:avr-7b02", "juniper:avr", "online"),
    (64, "192.168.50.33", "juniper:streamer-3c03", "juniper:streamer", "online"),
    (66, "192.168.50.34", "juniper:tv-6d04", "juniper:tv", "offline"),
    (70, "192.168.50.40", "juniper:thermostat-2e05", "juniper:thermostat", "online"),
    (80, "192.168.50.45", "juniper:t8-0f06", "juniper:t8", "online"),
];

/// (id, name, type, value): project variables, owned by [`VARIABLES`].
const PROJECT_VARIABLES: &[(u32, &str, u32, &str)] = &[(1001, "Guest Mode", 4, "0"), (1002, "Movie Night", 4, "0"), (1003, "Bedtime Hour", 2, "22")];

/// Programming: (owner, event, lines as (device, command, display)).
const PROGRAMMING: &[(u32, u32, &[(u32, &str, &str)])] = &[
    // Kitchen keypad: button 1 pressed (5000 + 100 × button + 1).
    (51, 5101, &[(31, "TOGGLE", "Toggle Kitchen Pendants")]),
    (51, 5201, &[(33, "TOGGLE", "Toggle Kitchen Cans")]),
    (51, 5301, &[(31, "OFF", "Turn off Kitchen Pendants"), (33, "OFF", "Turn off Kitchen Cans")]),
    (53, 5101, &[(35, "ON", "Turn on Living Room Lamps"), (43, "ON", "Turn on Porch Light")]),
    (53, 5201, &[(35, "OFF", "Turn off Living Room Lamps"), (65, "PLAY", "Play on the Living Room Streamer")]),
    (
        53,
        5301,
        &[
            (35, "OFF", "Turn off Living Room Lamps"),
            (31, "OFF", "Turn off Kitchen Pendants"),
            (33, "OFF", "Turn off Kitchen Cans"),
            (37, "OFF", "Turn off Dining Chandelier"),
            (91, "LOCK", "Lock the Front Door Lock"),
        ],
    ),
    // The lock's Unlocked event.
    (91, 2, &[(43, "ON", "Turn on Porch Light")]),
];

fn write_item(out: &mut String, all: &[Node], n: &Node, with_defs: bool) {
    let _ = write!(out, "<item><id>{}</id><name>{}</name><type>{}</type>", n.id, esc(n.name), n.kind);
    if n.kind == 1 {
        out.push_str("<created_datetime>2026-01-01T00:00:00Z</created_datetime>");
    }
    if n.itemdata.is_empty() {
        out.push_str("<itemdata />");
    } else {
        let _ = write!(out, "<itemdata>{}</itemdata>", n.itemdata);
    }
    if with_defs && let Some(d) = &n.def {
        write_def(out, n, d);
    }
    if n.kind >= 6 || n.kind == 8 {
        if n.state.is_empty() {
            out.push_str("<state />");
        } else {
            let _ = write!(out, "<state>{}</state>", esc(&n.state));
        }
        let _ = write!(out, "<c4i>{}</c4i>", esc(n.driver));
    }
    let kids: Vec<&Node> = all.iter().filter(|c| c.parent == Some(n.id)).collect();
    if !kids.is_empty() {
        out.push_str("<subitems>");
        for k in kids {
            write_item(out, all, k, with_defs);
        }
        out.push_str("</subitems>");
    }
    out.push_str("</item>");
}

fn write_def(out: &mut String, n: &Node, d: &Def) {
    let _ = write!(
        out,
        "<devicedata><manufacturer>{}</manufacturer><model>{}</model><name>{}</name><version>1</version><controlmethod>{}</controlmethod><search_type>{}</search_type>",
        esc(d.manufacturer),
        esc(d.model),
        esc(d.name),
        esc(d.control),
        if d.connections.iter().any(|c| c.kind == 4) { esc(&format!("juniper:{}", n.driver.trim_end_matches(".c4z"))) } else { String::new() },
    );
    if !d.proxies.is_empty() {
        out.push_str("<proxies>");
        for p in &d.proxies {
            let _ = write!(out, "<proxy proxybindingid=\"{}\">{}</proxy>", n.id + 1, esc(p));
        }
        out.push_str("</proxies>");
    }
    out.push_str("<connections>");
    for c in &d.connections {
        let _ = write!(
            out,
            "<connection><id>{}</id><type>{}</type><connectionname>{}</connectionname><consumer>{}</consumer><linelevel>True</linelevel><classes>",
            c.id,
            c.kind,
            esc(c.name),
            if c.consumer { "True" } else { "False" }
        );
        for k in c.classes {
            let _ = write!(out, "<class><classname>{k}</classname></class>");
        }
        out.push_str("</classes></connection>");
    }
    out.push_str("</connections><events>");
    for (id, name) in &d.events {
        let _ = write!(out, "<event><id>{id}</id><name>{}</name></event>", esc(name));
    }
    out.push_str("</events><config><properties>");
    for p in &d.properties {
        let _ = write!(
            out,
            "<property><name>{}</name><type>{}</type><default>{}</default><readonly>{}</readonly>",
            esc(p.name),
            p.kind,
            esc(p.value),
            if p.readonly { "true" } else { "false" }
        );
        if !p.items.is_empty() {
            out.push_str("<items>");
            for i in p.items {
                let _ = write!(out, "<item>{}</item>", esc(i));
            }
            out.push_str("</items>");
        }
        out.push_str("</property>");
    }
    out.push_str("</properties></config><commands>");
    for c in &d.commands {
        let _ = write!(out, "<command><name>{}</name><description>{}</description><params>", c.name, esc(c.description));
        for (name, kind) in c.params {
            let _ = write!(out, "<param><name>{name}</name><type>{kind}</type>");
            if kind.starts_with("RANGED") {
                out.push_str("<minimum>0</minimum><maximum>100</maximum>");
            }
            if *kind == "LIST" {
                out.push_str("<items><item>Off</item><item>Heat</item><item>Cool</item><item>Auto</item></items>");
            }
            out.push_str("</param>");
        }
        out.push_str("</params></command>");
    }
    out.push_str("</commands>");
    if !d.capabilities.is_empty() {
        out.push_str("<capabilities>");
        for (k, v) in &d.capabilities {
            let _ = write!(out, "<{k}>{v}</{k}>");
        }
        out.push_str("</capabilities>");
    }
    out.push_str("</devicedata>");
}

fn command_xml(command: &str) -> String {
    format!(r#"<devicecommand owneridtype="" owneriditem="-1"><command>{command}</command><params /></devicecommand>"#)
}

/// The whole project, as `Upload` answers it.
pub fn upload_xml() -> String {
    let all = items();
    let mut out = String::from("<currentstate><properties><iditemcurrent>200</iditemcurrent></properties><systemitems>");
    write_item(&mut out, &all, &all[0], false);
    out.push_str("</systemitems><bindings>");
    // Grouped by provider end, as Director stores them.
    let mut by_provider: BTreeMap<(u32, u32), Vec<&(u32, u32, u32, u32, &str, &str)>> = BTreeMap::new();
    for b in BINDINGS {
        by_provider.entry((b.0, b.1)).or_default().push(b);
    }
    for ((pd, pb), consumers) in by_provider {
        let _ = write!(out, "<boundbinding><deviceid>{pd}</deviceid><bindingid>{pb}</bindingid><boundconsumers>");
        for (_, _, cd, cb, name, class) in consumers {
            let _ = write!(
                out,
                "<bound><deviceid>{cd}</deviceid><bindingid>{cb}</bindingid><name>{}</name><boundclasses><boundclass>{class}</boundclass></boundclasses></bound>",
                esc(name)
            );
        }
        out.push_str("</boundconsumers></boundbinding>");
    }
    out.push_str("</bindings><networkbindings>");
    for (device, addr, uuid, search, status) in NETWORK_BINDINGS {
        let _ = write!(
            out,
            "<networkbinding><deviceid>{device}</deviceid><networkbindingid>6001</networkbindingid><addresstype>1</addresstype><addr>{addr}</addr><uuid>{uuid}</uuid><ssdptype>{search}</ssdptype><status>{status}</status></networkbinding>"
        );
    }
    out.push_str("</networkbindings><variables>");
    for (id, name, kind, value) in PROJECT_VARIABLES {
        let _ = write!(
            out,
            r#"<variable deviceid="{VARIABLES}" variableid="{id}" name="{}" type="{kind}" readonly="0" hidden="0" description="">{value}</variable>"#,
            esc(name)
        );
    }
    out.push_str("</variables><event_mgr>");
    let mut next = 1;
    for (owner, event, lines) in PROGRAMMING {
        let _ = write!(
            out,
            "<event><deviceid>{owner}</deviceid><eventid>{event}</eventid><codeitem><id>0</id><device>0</device><type>1</type><display /><enabled>1</enabled><creator>0</creator><creatorstate /><cmdcond /><subitems>"
        );
        for (device, command, display) in *lines {
            let _ = write!(
                out,
                "<codeitem><id>{next}</id><device>{device}</device><type>1</type><display>{}</display><enabled>1</enabled><creator>0</creator><creatorstate /><cmdcond>{}</cmdcond><subitems /></codeitem>",
                esc(display),
                command_xml(command)
            );
            next += 1;
        }
        out.push_str("</subitems></codeitem></event>");
    }
    out.push_str("</event_mgr><plugins /></currentstate>");
    out
}

/// Every item with its driver definition, as `GetItems` answers it.
pub fn items_xml() -> String {
    let all = items();
    let mut out = String::from("<systemitems>");
    write_item(&mut out, &all, &all[0], true);
    out.push_str("</systemitems>");
    out
}

/// The item's driver file, if it is in the house.
pub(crate) fn driver_of(id: u32) -> Option<&'static str> {
    items().into_iter().find(|n| n.id == id).map(|n| n.driver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_house_reads_as_a_project() {
        let p = c4_project::Project::parse(&upload_xml()).expect("project");
        assert_eq!(p.name, PROJECT);
        assert!(p.items.len() > 40, "{} items", p.items.len());
        assert_eq!(p.name_of(31), "Kitchen Pendants");
        assert_eq!(p.bindings.len(), BINDINGS.len());
        assert!(p.network_bindings.iter().any(|b| b.device == 66 && b.status == "offline"));
        assert_eq!(p.programming.len(), PROGRAMMING.len());
        assert!(p.variables.iter().any(|v| v.name == "Guest Mode"));
        let rooms = p.items.values().filter(|i| i.kind == c4_project::ItemKind::Room).count();
        assert_eq!(rooms, 6);
    }

    #[test]
    fn the_definitions_read_as_a_catalog() {
        let xml = items_xml();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let cat = c4_project::catalog::Catalog::from_items(&doc, &xml);
        assert!(cat.room_template.is_some());
        assert!(cat.location_templates.contains_key(&4));
        let tv = &cat.devices[&61];
        assert!(tv.connections.iter().any(|c| c.id == 7000 && !c.consumer));
        assert!(cat.devices[&31].commands.iter().any(|c| c.name == "SET_LEVEL"));
        assert!(cat.devices[&85].connections.iter().any(|c| c.conn_type == 4));
    }
}
