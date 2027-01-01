//! Copying one device's settings to others of the same kind (same driver): the groups ticked
//! (LED colours, button colours, ramp and click rates, levels, the rest), to the devices
//! ticked, as one change. `preview` lists, per target, every setting that would change; the
//! same call without it proposes them all, so one approval covers the batch.
//!
//! Settings are the driver's writable properties, grouped by name; a paddle's LEDs on the older
//! dimmers and switches (crate::light_leds); and button LEDs on keypads, the older ones
//! (crate::keypad_leds) and those with a keypad proxy (c4_ops::keypad), matched by button.
//! Never copied: secrets, and anything that says who or where a device is (address, port,
//! name, network ids), which would make two devices claim the same thing.

use std::sync::Arc;

use c4_ops::Op;
use c4_ops::keypad::{ButtonLed, KeypadButton, KeypadChange};
use c4_project::Project;
use c4_project::catalog::Catalog;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{actions::outcome, approvals, keypad_leds, light_leds, state::{App, AppError, AppResult}};

/// A kind of setting, ticked to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// LED colours: a paddle's LEDs, and properties about an LED or colour.
    LedColors,
    /// A keypad's button LED colours, button by button.
    ButtonColors,
    /// Ramp, click, hold, fade and delay rates and times.
    Rates,
    /// Levels: presets, trims, minimum and maximum.
    Levels,
    /// Every other writable property (never secrets, addresses or names).
    Other,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::LedColors, Group::ButtonColors, Group::Rates, Group::Levels, Group::Other];

    pub fn label(self) -> &'static str {
        match self {
            Group::LedColors => "LED colours",
            Group::ButtonColors => "Button colours",
            Group::Rates => "Ramp and click rates",
            Group::Levels => "Levels",
            Group::Other => "Other settings",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CopySettingsArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// The device to copy from (a dimmer, switch or keypad; any device works).
    pub from: u32,
    /// The devices to copy to; each must run the same driver. Omit to list what can be copied.
    #[serde(default)]
    pub to: Vec<u32>,
    /// What to copy. Omit for every group but `other`, which has to be asked for.
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Only list what would change; propose nothing.
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// One setting that would change on a target.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Setting {
    pub group: Group,
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub device: u32,
    pub name: String,
    pub room: Option<String>,
    pub changes: Vec<Setting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    #[serde(skip)]
    ops: Vec<Op>,
}

const DENY: &[&str] = &[
    "address", "ip", "host", "hostname", "port", "mac", "serial", "url", "uri", "user", "username", "login", "account", "id", "uuid",
    "zigbee", "zwave", "network", "debug", "log", "logging", "trace", "version", "firmware", "driver", "name", "email", "location",
    "latitude", "longitude", "timezone", "ssid", "channel", "pan", "eui", "status", "model",
    // Where a device is or what it's called inside the driver: each device's own.
    "room", "device", "section", "number", "index", "floor", "zone", "area", "label", "title", "node", "house", "building", "site",
];

fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_ascii_lowercase()).collect()
}

/// Which group a property is in, or None when it's never copied.
pub fn group_of(name: &str) -> Option<Group> {
    if c4_project::is_sensitive_property(name) {
        return None;
    }
    let w = words(name);
    let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    if has(DENY) {
        return None;
    }
    if has(&["led", "leds", "color", "colour", "colors", "colours", "backlight"]) {
        return Some(Group::LedColors);
    }
    if has(&["rate", "rates", "ramp", "click", "hold", "fade", "delay", "time", "timeout", "duration", "speed"]) {
        return Some(Group::Rates);
    }
    if has(&["level", "levels", "preset", "trim", "min", "minimum", "max", "maximum", "brightness", "dim", "dimming", "low", "high"]) {
        return Some(Group::Levels);
    }
    Some(Group::Other)
}

/// A value that belongs to this one device: it names the device, or points at something by id
/// ("Left Lamp (LIGHT ID: 5)", a Z-Wave "Front Sconces").
pub fn its_own(value: &str, device_name: &str) -> bool {
    let name = device_name.trim().to_lowercase();
    if name.chars().count() >= 3 && value.to_lowercase().contains(&name) {
        return true;
    }
    let w = words(value);
    w.windows(2).any(|p| p[0] == "id" && p[1].chars().all(|c| c.is_ascii_digit()))
}

/// Each writable property of `id` with its value (saved, else the driver's default), by group.
/// Values that are this device's own are left out.
fn properties(p: &Project, cat: &Catalog, id: u32) -> Vec<(Group, String, String)> {
    let (Some(it), Some(info)) = (p.item(id), cat.devices.get(&id)) else { return vec![] };
    let me = p.name_of(id);
    info.properties
        .iter()
        .filter(|d| !d.readonly)
        .filter_map(|d| {
            let g = group_of(&d.name)?;
            let v = it.properties.get(&d.name).cloned().or_else(|| d.default.clone()).unwrap_or_default();
            (!its_own(&v, &me)).then(|| (g, d.name.clone(), v))
        })
        .collect()
}

/// What a keypad's buttons are, read live: its older-keypad LEDs or its proxy's buttons.
#[derive(Debug, Clone, Default)]
pub struct Buttons {
    pub old: Option<Vec<ButtonLed>>,
    /// The keypad proxy and its buttons.
    pub proxied: Option<(u32, Vec<KeypadButton>)>,
}

/// The keypad proxy under a keypad, if it has one.
fn keypad_proxy(p: &Project, id: u32) -> Option<u32> {
    let it = p.item(id)?;
    let is = |i: u32| p.item(i).and_then(|x| x.driver.as_deref()).is_some_and(|d| d.eq_ignore_ascii_case("keypad_proxy.c4i"));
    if is(id) {
        return Some(id);
    }
    it.children.iter().copied().find(|c| is(*c))
}

/// Everything that would change on `to` to match `from`, in the groups asked for.
pub fn plan_one(
    p: &Project,
    cat: &Catalog,
    from: u32,
    to: u32,
    groups: &[Group],
    from_buttons: &Buttons,
    to_buttons: &Buttons,
) -> Target {
    let mut t = Target { device: to, name: p.name_of(to), room: p.room_of(to).map(|r| r.name.clone()), changes: vec![], skipped: None, ops: vec![] };
    let driver = |id: u32| p.item(id).and_then(|i| i.driver.clone()).unwrap_or_default().to_ascii_lowercase();
    if to == from {
        t.skipped = Some("It's the one being copied from".into());
        return t;
    }
    if p.item(to).is_none() {
        t.skipped = Some(format!("There's no item #{to} in the project"));
        return t;
    }
    if driver(to) != driver(from) {
        t.skipped = Some("Runs a different driver".into());
        return t;
    }
    // Other settings only when asked for: they're the likeliest to be a device's own.
    let want = |g: Group| if groups.is_empty() { g != Group::Other } else { groups.contains(&g) };

    // Properties, by name: the same driver declares the same ones.
    let theirs = properties(p, cat, to);
    for (g, name, value) in properties(p, cat, from) {
        if !want(g) {
            continue;
        }
        if let Some((_, _, now)) = theirs.iter().find(|(_, n, _)| *n == name) {
            if *now != value {
                t.changes.push(Setting { group: g, name: name.clone(), from: now.clone(), to: value.clone() });
                t.ops.push(Op::SetProperty { device: to, name, value });
            }
        }
    }

    if want(Group::LedColors) {
        if let (Some(a), Some(b)) = (light_leds::colors_of(p, from), light_leds::colors_of(p, to)) {
            for (slot, (va, vb)) in light_leds::SLOT_NAMES.iter().zip(a.1.iter().zip(b.1.iter())) {
                if va != vb {
                    t.changes.push(Setting { group: Group::LedColors, name: format!("Paddle LED: {slot}"), from: vb.clone(), to: va.clone() });
                }
            }
            t.ops.extend(light_leds::match_ops(b.0, &a.1, &b.1));
        }
    }

    if want(Group::ButtonColors) {
        if let (Some(a), Some(b)) = (&from_buttons.old, &to_buttons.old) {
            for src in a {
                let Some(dst) = b.iter().find(|x| x.button == src.button) else { continue };
                for (what, va, vb) in [("on", &src.on_color, &dst.on_color), ("off", &src.off_color, &dst.off_color)] {
                    if va != vb {
                        t.changes.push(Setting { group: Group::ButtonColors, name: format!("Button {} {what}", src.button), from: vb.clone(), to: va.clone() });
                    }
                }
                if src.follow_bound_color != dst.follow_bound_color {
                    let yn = |b: bool| if b { "on" } else { "off" }.to_string();
                    t.changes.push(Setting { group: Group::ButtonColors, name: format!("Button {} follows its link's colour", src.button),
                        from: yn(dst.follow_bound_color), to: yn(src.follow_bound_color) });
                }
                t.ops.extend(keypad_leds::match_ops(to, src, dst));
            }
        }
        if let (Some((_, a)), Some((proxy, b))) = (&from_buttons.proxied, &to_buttons.proxied) {
            for src in a {
                // The same button: the same slot, and the same height.
                let Some(dst) = b.iter().find(|x| x.id == src.id && x.slots == src.slots) else { continue };
                let on = (src.on_color != dst.on_color).then(|| src.on_color.clone());
                let off = (src.off_color != dst.off_color).then(|| src.off_color.clone());
                if on.is_none() && off.is_none() {
                    continue;
                }
                for (what, v, now) in [("on", &on, &dst.on_color), ("off", &off, &dst.off_color)] {
                    if let Some(v) = v {
                        t.changes.push(Setting { group: Group::ButtonColors, name: format!("“{}” {what}", dst.name), from: now.clone(), to: v.clone() });
                    }
                }
                t.ops.push(Op::KeypadButton {
                    keypad: *proxy,
                    change: KeypadChange::Set { button: dst.id, name: None, engraving: None, led_behavior: None, on_color: on, off_color: off },
                });
            }
        }
    }
    if t.changes.is_empty() {
        t.skipped = Some("Matches already".into());
    }
    t
}

/// What the source has to copy, by group: each group's setting names.
fn offer(p: &Project, cat: &Catalog, from: u32, b: &Buttons) -> Vec<Value> {
    let props = properties(p, cat, from);
    Group::ALL
        .iter()
        .filter_map(|&g| {
            let mut names: Vec<String> = props.iter().filter(|(x, _, _)| *x == g).map(|(_, n, _)| n.clone()).collect();
            if g == Group::LedColors && light_leds::colors_of(p, from).is_some() {
                names.insert(0, "Paddle LEDs".into());
            }
            if g == Group::ButtonColors {
                if let Some(old) = &b.old {
                    names.extend(old.iter().map(|x| format!("Button {}", x.button)));
                }
                if let Some((_, bs)) = &b.proxied {
                    names.extend(bs.iter().map(|x| x.name.clone()));
                }
            }
            (!names.is_empty()).then(|| json!({ "group": g, "label": g.label(), "settings": names }))
        })
        .collect()
}

async fn buttons(s: &crate::state::Session, p: &Project, id: u32) -> Buttons {
    let mut b = Buttons::default();
    if keypad_leds::is_keypad(p, id) {
        b.old = s.director.item_state(id).await.ok().flatten().as_deref().and_then(c4_ops::keypad::parse_button_leds);
    }
    if let Some(proxy) = keypad_proxy(p, id) {
        if let Ok(reply) = s.director.agent_read(proxy, "GET_PROPERTIES", &[]).await {
            b.proxied = c4_ops::keypad::parse_buttons(&reply).map(|x| (proxy, x));
        }
    }
    b
}

pub async fn copy_settings(app: &Arc<App>, a: CopySettingsArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let p = &snap.project;
    if p.item(a.from).is_none() {
        return Err(AppError::Other(format!("There's no item #{} in the project.", a.from)));
    }
    let want_buttons = a.groups.is_empty() || a.groups.contains(&Group::ButtonColors);
    let from_buttons = if want_buttons { buttons(&s, p, a.from).await } else { Buttons::default() };
    let mut targets = Vec::new();
    for &to in &a.to {
        let tb = if want_buttons && to != a.from { buttons(&s, p, to).await } else { Buttons::default() };
        targets.push(plan_one(p, &cat, a.from, to, &a.groups, &from_buttons, &tb));
    }
    let changing = targets.iter().filter(|t| t.skipped.is_none()).count();
    let base = json!({ "from": { "id": a.from, "name": p.name_of(a.from) }, "groups": offer(p, &cat, a.from, &from_buttons) });
    if a.preview || a.to.is_empty() {
        let mut out = base;
        out["targets"] = json!(targets);
        out["changing"] = json!(changing);
        return Ok(out);
    }
    let ops: Vec<Op> = targets.iter_mut().flat_map(|t| std::mem::take(&mut t.ops)).collect();
    if ops.is_empty() {
        return Ok(json!({ "status": "unchanged", "message": "Every target matches already.", "targets": targets }));
    }
    app.ensure_writable(&app.resolve_director(Some(&s.id))?)?;
    let reason = a.reason.or_else(|| {
        Some(format!("Copy {}'s settings to {changing} {}", p.name_of(a.from), if changing == 1 { "device" } else { "devices" }))
    });
    let approval = approvals::propose(app, Some(&s.id), ops, reason, source).await?;
    let mut out = outcome(&approval);
    out["targets"] = json!(targets);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_settings_by_name_and_never_copies_identity() {
        assert_eq!(group_of("Ramp Rate"), Some(Group::Rates));
        assert_eq!(group_of("Click Rate Up"), Some(Group::Rates));
        assert_eq!(group_of("LED On Color"), Some(Group::LedColors));
        assert_eq!(group_of("Preset Level"), Some(Group::Levels));
        assert_eq!(group_of("Minimum On Level"), Some(Group::Levels));
        assert_eq!(group_of("Load Type"), Some(Group::Other));
        for never in ["IP Address", "Port", "Password", "Device ID", "Zigbee Node", "Debug Mode", "Room Name", "API Key", "Room", "Device", "Section", "Camera Number"] {
            assert_eq!(group_of(never), None, "{never}");
        }
    }

    #[test]
    fn leaves_out_values_that_belong_to_the_device() {
        assert!(its_own("Left Lamp (LIGHT ID: 5)", "Left Lamp"));
        assert!(its_own("Bulb id 12", "Porch"));
        assert!(its_own("Front Sconces", "Sconces"));
        assert!(!its_own("1000", "Sconces"));
        assert!(!its_own("Incandescent", "Den"));
        assert!(!its_own("Identify on boot", "Kitchen Lights"));
    }

    fn project() -> (Project, Catalog) {
        let p = Project::parse(r#"<currentstate><systemitems>
          <item><id>1</id><name>House</name><type>1</type><subitems>
            <item><id>3</id><name>Kitchen</name><type>8</type><subitems>
              <item><id>10</id><name>Dimmer A</name><type>6</type><c4i>dimmer.c4z</c4i></item>
              <item><id>11</id><name>Dimmer B</name><type>6</type><c4i>dimmer.c4z</c4i></item>
              <item><id>12</id><name>Fan</name><type>6</type><c4i>fan.c4z</c4i></item>
            </subitems></item>
          </subitems></item>
        </systemitems></currentstate>"#)
        .unwrap();
        let mut p = p;
        p.items.get_mut(&10).unwrap().properties.extend([("Ramp Rate".to_string(), "500".to_string()), ("IP Address".into(), "10.0.0.5".into())]);
        p.items.get_mut(&11).unwrap().properties.extend([("Ramp Rate".to_string(), "1000".to_string()), ("IP Address".into(), "10.0.0.6".into())]);
        let def = |name: &str, default: Option<&str>| c4_project::catalog::PropertyDef {
            name: name.into(), prop_type: "STRING".into(), default: default.map(String::from), readonly: false,
            items: vec![], labels: vec![], minimum: None, maximum: None,
        };
        let mut cat = Catalog::default();
        for id in [10, 11] {
            let d = c4_project::catalog::DeviceInfo {
                properties: vec![def("Ramp Rate", Some("1000")), def("IP Address", None), def("Preset Level", Some("100"))],
                ..Default::default()
            };
            cat.devices.insert(id, d);
        }
        (p, cat)
    }

    #[test]
    fn copies_the_groups_asked_for_to_the_same_driver_only() {
        let (p, cat) = project();
        let none = Buttons::default();
        let t = plan_one(&p, &cat, 10, 11, &[Group::Rates], &none, &none);
        assert_eq!(t.changes, vec![Setting { group: Group::Rates, name: "Ramp Rate".into(), from: "1000".into(), to: "500".into() }]);
        assert_eq!(t.ops, vec![Op::SetProperty { device: 11, name: "Ramp Rate".into(), value: "500".into() }]);
        assert_eq!(plan_one(&p, &cat, 10, 11, &[Group::Levels], &none, &none).skipped.as_deref(), Some("Matches already"));
        assert_eq!(plan_one(&p, &cat, 10, 12, &[], &none, &none).skipped.as_deref(), Some("Runs a different driver"));
        assert_eq!(plan_one(&p, &cat, 10, 10, &[], &none, &none).skipped.as_deref(), Some("It's the one being copied from"));
    }

    #[test]
    fn copies_proxied_keypad_buttons_by_slot() {
        let (p, cat) = project();
        let btn = |id: u32, name: &str, on: &str| KeypadButton {
            id, name: name.into(), slots: 1, led_behavior: 0, on_color: on.into(), off_color: "000000".into(), current_color: String::new(), engraving: String::new(),
        };
        let a = Buttons { old: None, proxied: Some((20, vec![btn(0, "Top", "0000ff"), btn(1, "Mid", "ff0000")])) };
        let b = Buttons { old: None, proxied: Some((21, vec![btn(0, "Up", "00ff00"), btn(2, "Low", "ff0000")])) };
        let t = plan_one(&p, &cat, 10, 11, &[Group::ButtonColors], &a, &b);
        assert_eq!(t.ops, vec![Op::KeypadButton { keypad: 21, change: KeypadChange::Set {
            button: 0, name: None, engraving: None, led_behavior: None, on_color: Some("0000ff".into()), off_color: None } }]);
        assert_eq!(t.changes[0].name, "“Up” on");
    }
}
