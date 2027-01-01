//! House-wide lighting defaults: the LED colours and ramp rates new dimmers and keypads get.
//!
//! Director keeps project colours in the root item's data (`top_on`, `bottom_off`, `toggle_on`…)
//! but has no call that changes them, and on the 3.3.3 Virtual Director it applied them only to
//! newer dimmers (light_v2 proxies): a legacy dimmer (light.c4i proxy) was added with its paddle
//! LEDs empty. So openComposer keeps its own defaults per project (with the owner and notes,
//! project_settings.rs) and sends them through the normal approval, right after a device is
//! added with add_driver or on request. What each device takes, as seen there:
//!
//! - legacy dimmers and switches: `SET_{TOP,BOTTOM}_LED_{ON,OFF}` {RGB} and
//!   `SET_{CLICK,HOLD}_RAMP_RATE_{UP,DOWN}` {RATE} (ms) to the device; its state keeps
//!   `ClickRampRateUp` and friends. A click rate above the hold rate is cut to it and a hold rate
//!   below the click rate is ignored, so the two are sent in the order that keeps them apart.
//! - newer dimmers (light_v2 proxy): `SET_{CLICK,HOLD}_RATE_{UP,DOWN}` {RATE} to the proxy,
//!   whose state keeps `CLICK_RATE_UP` and friends. Their button colours aren't sent: they come
//!   from Director's project colours, and a change didn't hold on a dimmer with no hardware.
//! - keypads with a keypad_proxy: each button's on and off colours, as Button Settings sends.
//! - Control4's older keypads (kpz): `SET_LED_ON`/`SET_LED_OFF` {COLOR, BUTTON_ID}. With Follow
//!   Bound Color on, the button's link colours win; that setting is left as it is.

use std::sync::Arc;

use c4_ops::keypad::{KeypadChange, color};
use c4_ops::{CodeParam, Op};
use c4_project::{ItemKind, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::outcome;
use crate::approvals;
use crate::project_settings::{key, load_notes, root_value, save_notes};
use crate::state::{App, AppError, AppResult, Session};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PaddleColors {
    pub top_on: String,
    pub top_off: String,
    pub bottom_on: String,
    pub bottom_off: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ButtonColors {
    pub on: String,
    pub off: String,
}

/// Ramp rates in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rates {
    pub click_up: u32,
    pub click_down: u32,
    pub hold_up: u32,
    pub hold_down: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LightingDefaults {
    /// Offer them, on an approval card, right after add_driver adds a dimmer or keypad.
    #[serde(default)]
    pub offer_on_add: bool,
    /// Legacy dimmers' and switches' paddle LEDs. None leaves them.
    #[serde(default)]
    pub paddle: Option<PaddleColors>,
    /// Keypad buttons' LEDs. None leaves them.
    #[serde(default)]
    pub keypad: Option<ButtonColors>,
    /// Dimmers' ramp rates. None leaves them.
    #[serde(default)]
    pub rates: Option<Rates>,
}

/// The longest rate a dimmer keeps: it stores the value in 16 bits.
const MAX_RATE_MS: u32 = 65_535;

impl LightingDefaults {
    /// The same defaults with colours in the form devices take, or what is wrong.
    pub fn checked(mut self) -> Result<Self, String> {
        let c = |what: &str, v: &mut String| -> Result<(), String> {
            *v = color(v).map_err(|e| format!("{what}: {e}"))?;
            Ok(())
        };
        if let Some(p) = &mut self.paddle {
            c("top LED when on", &mut p.top_on)?;
            c("top LED when off", &mut p.top_off)?;
            c("bottom LED when on", &mut p.bottom_on)?;
            c("bottom LED when off", &mut p.bottom_off)?;
        }
        if let Some(k) = &mut self.keypad {
            c("keypad button when on", &mut k.on)?;
            c("keypad button when off", &mut k.off)?;
        }
        if let Some(r) = &self.rates {
            for (what, v) in [("click up", r.click_up), ("click down", r.click_down), ("hold up", r.hold_up), ("hold down", r.hold_down)] {
                if v > MAX_RATE_MS {
                    return Err(format!("the {what} rate is at most {MAX_RATE_MS} ms (got {v})"));
                }
            }
            if r.click_up > r.hold_up || r.click_down > r.hold_down {
                return Err("a click rate can't be longer than the hold rate in the same direction: dimmers cut it to the hold rate".into());
            }
        }
        Ok(self)
    }

    fn is_empty(&self) -> bool {
        self.paddle.is_none() && self.keypad.is_none() && self.rates.is_none()
    }
}

/// What a device is, for the defaults.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    /// A light.c4i proxy's physical device.
    Legacy { device: u32 },
    /// A light_v2.c4i proxy.
    Newer { proxy: u32 },
    Keypad { proxy: u32 },
    Kpz { device: u32 },
}

fn driver_is(p: &Project, id: u32, driver: &str) -> bool {
    p.item(id).and_then(|i| i.driver.as_deref()).is_some_and(|d| d.eq_ignore_ascii_case(driver))
}

/// Which kind of lighting device an item (a device or one of its proxies) is.
fn kind_of(p: &Project, id: u32) -> Option<Kind> {
    let item = p.item(id)?;
    let device = if item.kind == ItemKind::Proxy { item.parent? } else { id };
    if crate::keypad_leds::is_keypad(p, device) {
        return Some(Kind::Kpz { device });
    }
    let proxies: Vec<u32> = p.item(device)?.children.iter().copied().filter(|c| p.item(*c).is_some_and(|i| i.kind == ItemKind::Proxy)).collect();
    let mine = |driver: &str| proxies.iter().copied().find(|c| driver_is(p, *c, driver));
    if let Some(proxy) = mine("keypad_proxy.c4i") {
        return Some(Kind::Keypad { proxy });
    }
    if let Some(proxy) = mine("light_v2.c4i") {
        return Some(Kind::Newer { proxy });
    }
    if mine("light.c4i").is_some() {
        return Some(Kind::Legacy { device });
    }
    None
}

fn send(device: u32, command: &str, params: &[(&str, &str, String)]) -> Op {
    Op::SendCommand {
        device,
        command: command.into(),
        params: params.iter().map(|(n, t, v)| CodeParam { name: (*n).into(), r#type: (*t).into(), value: v.clone() }).collect(),
    }
}

/// The text of a tag in a device's saved state.
fn state_value(state: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let i = state.find(&open)? + open.len();
    let j = i + state[i..].find(&format!("</{tag}>"))?;
    Some(state[i..j].trim().to_string())
}

/// Rate commands for one direction, in the order the dimmer keeps: a click rate is never
/// above the hold rate it lands beside.
fn rate_ops(device: u32, [click_cmd, hold_cmd]: [&str; 2], want: (u32, u32), now: (Option<u32>, Option<u32>)) -> Vec<Op> {
    let (click, hold) = want;
    let click_op = (now.0 != Some(click)).then(|| send(device, click_cmd, &[("RATE", "STRING", click.to_string())]));
    let hold_op = (now.1 != Some(hold)).then(|| send(device, hold_cmd, &[("RATE", "STRING", hold.to_string())]));
    // The new click rate fits under today's hold rate: send it first. Else raise the hold first.
    let click_first = now.1.is_none_or(|h| click <= h);
    let mut out = vec![];
    if click_first {
        out.extend(click_op);
        out.extend(hold_op);
    } else {
        out.extend(hold_op);
        out.extend(click_op);
    }
    out
}

fn rates_for(device: u32, state: &str, r: &Rates, newer: bool) -> Vec<Op> {
    let num = |tag: &str| state_value(state, tag).and_then(|v| v.parse::<u32>().ok());
    let (tags, cmds): ([[&str; 2]; 2], [[&str; 2]; 2]) = if newer {
        (
            [["CLICK_RATE_UP", "HOLD_RATE_UP"], ["CLICK_RATE_DOWN", "HOLD_RATE_DOWN"]],
            [["SET_CLICK_RATE_UP", "SET_HOLD_RATE_UP"], ["SET_CLICK_RATE_DOWN", "SET_HOLD_RATE_DOWN"]],
        )
    } else {
        (
            [["ClickRampRateUp", "HoldRampRateUp"], ["ClickRampRateDown", "HoldRampRateDown"]],
            [["SET_CLICK_RAMP_RATE_UP", "SET_HOLD_RAMP_RATE_UP"], ["SET_CLICK_RAMP_RATE_DOWN", "SET_HOLD_RAMP_RATE_DOWN"]],
        )
    };
    let mut out = rate_ops(device, cmds[0], (r.click_up, r.hold_up), (num(tags[0][0]), num(tags[0][1])));
    out.extend(rate_ops(device, cmds[1], (r.click_down, r.hold_down), (num(tags[1][0]), num(tags[1][1]))));
    out
}

fn paddle_ops(device: u32, state: &str, c: &PaddleColors) -> Vec<Op> {
    [("TOP", "ON", "TopLEDOnColor", &c.top_on), ("TOP", "OFF", "TopLEDOffColor", &c.top_off), ("BOTTOM", "ON", "BotLEDOnColor", &c.bottom_on), ("BOTTOM", "OFF", "BotLEDOffColor", &c.bottom_off)]
        .into_iter()
        .filter(|(_, _, tag, want)| state_value(state, tag).and_then(|v| color(&v).ok()).as_deref() != Some(want.as_str()))
        .map(|(button, on, _, want)| send(device, &format!("SET_{button}_LED_{on}"), &[("RGB", "STRING", want.clone())]))
        .collect()
}

/// The ops that bring one device to the defaults, and a note when it takes nothing.
async fn device_ops(s: &Session, p: &Project, id: u32, d: &LightingDefaults) -> Result<Vec<Op>, String> {
    let name = p.item(id).map(|i| i.name.clone()).unwrap_or_else(|| format!("#{id}"));
    let Some(kind) = kind_of(p, id) else { return Err(format!("“{name}” isn't a dimmer, switch or keypad openComposer knows")) };
    let state = |id: u32| async move { s.director.item_state(id).await.ok().flatten().unwrap_or_default() };
    let mut ops = vec![];
    match kind {
        Kind::Legacy { device } => {
            let st = state(device).await;
            if let Some(c) = &d.paddle {
                ops.extend(paddle_ops(device, &st, c));
            }
            if let Some(r) = &d.rates {
                ops.extend(rates_for(device, &st, r, false));
            }
        }
        Kind::Newer { proxy } => {
            if let Some(r) = &d.rates {
                ops.extend(rates_for(proxy, &state(proxy).await, r, true));
            }
        }
        Kind::Keypad { proxy } => {
            if let Some(k) = &d.keypad {
                let reply = s.director.agent_read(proxy, "GET_PROPERTIES", &[]).await.map_err(|e| e.to_string())?;
                for b in c4_ops::keypad::parse_buttons(&reply).unwrap_or_default() {
                    let on = (b.on_color != k.on).then(|| k.on.clone());
                    let off = (b.off_color != k.off).then(|| k.off.clone());
                    if on.is_some() || off.is_some() {
                        let change = KeypadChange::Set { button: b.id, name: None, engraving: None, led_behavior: None, on_color: on, off_color: off };
                        ops.push(Op::KeypadButton { keypad: proxy, change });
                    }
                }
            }
        }
        Kind::Kpz { device } => {
            if let Some(k) = &d.keypad {
                let buttons = c4_ops::keypad::parse_button_leds(&state(device).await).unwrap_or_default();
                for b in buttons {
                    for (cmd, now, want) in [("SET_LED_ON", &b.on_color, &k.on), ("SET_LED_OFF", &b.off_color, &k.off)] {
                        if now != want {
                            ops.push(send(device, cmd, &[("COLOR", "STRING", want.clone()), ("BUTTON_ID", "INTEGER", b.button.to_string())]));
                        }
                    }
                }
            }
        }
    }
    Ok(ops)
}

/// Every dimmer, switch and keypad in the project, by its device id.
fn lighting_devices(p: &Project) -> Vec<u32> {
    p.items.values().filter(|i| i.kind == ItemKind::Device && kind_of(p, i.id).is_some()).map(|i| i.id).collect()
}

async fn project(app: &Arc<App>, director: Option<&str>, fresh: bool) -> AppResult<(Arc<Session>, Arc<c4_ops::snapshot::Snapshot>, String)> {
    let s = app.session(director).await?;
    let snap = s.snapshot(fresh).await?;
    let k = key(&root_value(&snap.xml, "uuid").unwrap_or_default(), &s.id);
    Ok((s, snap, k))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LightingDefaultsArgs {
    #[serde(default)]
    pub director: Option<String>,
}

/// openComposer's defaults for the project, and the colours Director keeps beside them.
pub async fn lighting_defaults(app: &Arc<App>, a: LightingDefaultsArgs) -> AppResult<Value> {
    let (_, snap, k) = project(app, a.director.as_deref(), false).await?;
    let v = |t: &str| root_value(&snap.xml, t).unwrap_or_default();
    Ok(json!({
        "defaults": load_notes(app, &k).lighting,
        "director": {
            "top_on": v("top_on"), "top_off": v("top_off"), "bottom_on": v("bottom_on"), "bottom_off": v("bottom_off"),
            "toggle_on": v("toggle_on"), "toggle_off": v("toggle_off"), "backlight": v("backlight"),
        },
        "devices": lighting_devices(&snap.project).len(),
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetLightingDefaultsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The whole set (replaces what was kept). Colours are six hex digits.
    pub defaults: LightingDefaults,
}

/// Keep new defaults for the project (on this computer; nothing is sent).
pub async fn set_lighting_defaults(app: &Arc<App>, a: SetLightingDefaultsArgs) -> AppResult<Value> {
    let d = a.defaults.checked().map_err(AppError::Other)?;
    let (_, _, k) = project(app, a.director.as_deref(), false).await?;
    let mut kept = load_notes(app, &k);
    kept.lighting = d.clone();
    save_notes(app, &k, &kept)?;
    Ok(json!({ "saved": true, "defaults": d }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ApplyLightingDefaultsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Devices (or their proxies); omit for every dimmer, switch and keypad in the project.
    #[serde(default)]
    pub devices: Option<Vec<u32>>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Bring devices to the project's defaults: one approval card for all of them.
pub async fn apply_lighting_defaults(app: &Arc<App>, a: ApplyLightingDefaultsArgs, source: &str) -> AppResult<Value> {
    let (s, snap, k) = project(app, a.director.as_deref(), true).await?;
    let d = load_notes(app, &k).lighting;
    if d.is_empty() {
        return Err(AppError::Other("This project has no lighting defaults yet; set them first (set_lighting_defaults).".into()));
    }
    let devices = a.devices.unwrap_or_else(|| lighting_devices(&snap.project));
    let (mut ops, mut notes) = (vec![], vec![]);
    for id in devices {
        match device_ops(&s, &snap.project, id, &d).await {
            Ok(more) => ops.extend(more),
            Err(e) => notes.push(e),
        }
    }
    if ops.is_empty() {
        return Ok(json!({ "status": "unchanged", "message": "Everything already matches the lighting defaults.", "changes": [], "notes": notes }));
    }
    let reason = a.reason.or_else(|| Some("Lighting defaults".into()));
    let mut out = outcome(&approvals::propose(app, Some(&s.id), ops, reason, source).await?);
    out["notes"] = json!(notes);
    Ok(out)
}

/// After add_driver: offer the defaults for what it added, when the project asks for that.
/// Never fails the add; a problem is returned as a note.
pub async fn after_add(app: &Arc<App>, director: &str, created: &[u32], source: &str) -> Option<Value> {
    let (_, snap, k) = project(app, Some(director), true).await.ok()?;
    let d = load_notes(app, &k).lighting;
    if !d.offer_on_add || d.is_empty() {
        return None;
    }
    let devices: Vec<u32> = created.iter().copied().filter(|id| snap.project.item(*id).is_some_and(|i| i.kind == ItemKind::Device) && kind_of(&snap.project, *id).is_some()).collect();
    if devices.is_empty() {
        return None;
    }
    let a = ApplyLightingDefaultsArgs { director: Some(director.to_string()), devices: Some(devices), reason: Some("Lighting defaults for the new device".into()) };
    Some(match Box::pin(apply_lighting_defaults(app, a, source)).await {
        Ok(v) => v,
        Err(e) => json!({ "status": "failed", "message": format!("The device was added, but its lighting defaults weren't offered: {e}") }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project::parse(r#"<currentstate><systemitems>
          <item><id>10</id><type>6</type><c4i>light_ip_control4_ldz-101-w.c4i</c4i><subitems>
            <item><id>11</id><type>7</type><c4i>light.c4i</c4i></item></subitems></item>
          <item><id>20</id><type>6</type><c4i>adaptive_phase_dimmer.c4i</c4i><subitems>
            <item><id>21</id><type>7</type><c4i>light_v2.c4i</c4i></item></subitems></item>
          <item><id>30</id><type>6</type><c4i>configurable_keypad.c4i</c4i><subitems>
            <item><id>31</id><type>7</type><c4i>keypad_proxy.c4i</c4i></item></subitems></item>
          <item><id>40</id><type>6</type><c4i>control4_keypad_kpz-31-w.c4i</c4i></item>
          <item><id>50</id><type>6</type><c4i>tv.c4z</c4i></item>
        </systemitems></currentstate>"#)
        .unwrap()
    }

    #[test]
    fn devices_are_told_apart_by_their_proxies() {
        let p = project();
        assert_eq!(kind_of(&p, 10), Some(Kind::Legacy { device: 10 }));
        assert_eq!(kind_of(&p, 11), Some(Kind::Legacy { device: 10 }), "a proxy means its device");
        assert_eq!(kind_of(&p, 20), Some(Kind::Newer { proxy: 21 }));
        assert_eq!(kind_of(&p, 30), Some(Kind::Keypad { proxy: 31 }));
        assert_eq!(kind_of(&p, 40), Some(Kind::Kpz { device: 40 }));
        assert_eq!(kind_of(&p, 50), None);
        assert_eq!(lighting_devices(&p), vec![10, 20, 30, 40]);
    }

    fn cmd(op: &Op) -> (String, String) {
        match op {
            Op::SendCommand { command, params, .. } => (command.clone(), params[0].value.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rates_go_in_the_order_the_dimmer_keeps() {
        // As the 3.3.3 Virtual Director's ldz-101 started: click 750, hold 5000.
        let st = "<control4_light_properties><ClickRampRateUp>750</ClickRampRateUp><ClickRampRateDown>750</ClickRampRateDown>\
            <TopLEDOnColor/><HoldRampRateUp>5000</HoldRampRateUp><HoldRampRateDown>5000</HoldRampRateDown></control4_light_properties>";
        // Up: a click rate above today's hold rate needs the hold raised first. Down: click first.
        let r = Rates { click_up: 6000, hold_up: 8000, click_down: 400, hold_down: 3000 };
        let ops: Vec<_> = rates_for(10, st, &r, false).iter().map(cmd).collect();
        assert_eq!(ops, [
            ("SET_HOLD_RAMP_RATE_UP".into(), "8000".into()), ("SET_CLICK_RAMP_RATE_UP".into(), "6000".into()),
            ("SET_CLICK_RAMP_RATE_DOWN".into(), "400".into()), ("SET_HOLD_RAMP_RATE_DOWN".into(), "3000".into()),
        ]);
        let same = Rates { click_up: 750, hold_up: 5000, click_down: 750, hold_down: 5000 };
        assert!(rates_for(10, st, &same, false).is_empty(), "nothing sent for what already matches");
        let v2 = "<State><CLICK_RATE_UP>250</CLICK_RATE_UP><CLICK_RATE_DOWN>750</CLICK_RATE_DOWN><HOLD_RATE_UP>5000</HOLD_RATE_UP><HOLD_RATE_DOWN>5000</HOLD_RATE_DOWN></State>";
        let ops: Vec<_> = rates_for(21, v2, &same, true).iter().map(cmd).collect();
        assert_eq!(ops, [("SET_CLICK_RATE_UP".into(), "750".into())]);
    }

    #[test]
    fn paddle_leds_are_sent_where_they_differ() {
        let st = "<control4_light_properties><TopLEDOnColor>0000ff</TopLEDOnColor><TopLEDOffColor/><BotLEDOnColor/><BotLEDOffColor>0000FF</BotLEDOffColor></control4_light_properties>";
        let c = PaddleColors { top_on: "0000ff".into(), top_off: "000000".into(), bottom_on: "000000".into(), bottom_off: "0000ff".into() };
        let ops: Vec<_> = paddle_ops(10, st, &c).iter().map(cmd).collect();
        assert_eq!(ops, [("SET_TOP_LED_OFF".into(), "000000".into()), ("SET_BOTTOM_LED_ON".into(), "000000".into())]);
    }

    #[test]
    fn defaults_are_checked_before_they_are_kept() {
        let d = LightingDefaults { keypad: Some(ButtonColors { on: "#00FF00".into(), off: "000000".into() }), ..Default::default() };
        assert_eq!(d.checked().unwrap().keypad.unwrap().on, "00ff00");
        let bad = LightingDefaults { keypad: Some(ButtonColors { on: "green".into(), off: "000000".into() }), ..Default::default() };
        assert!(bad.checked().is_err());
        let slow = LightingDefaults { rates: Some(Rates { click_up: 6000, hold_up: 5000, click_down: 0, hold_down: 0 }), ..Default::default() };
        assert!(slow.checked().unwrap_err().contains("hold rate"));
        let long = LightingDefaults { rates: Some(Rates { click_up: 0, hold_up: 70_000, click_down: 0, hold_down: 0 }), ..Default::default() };
        assert!(long.checked().is_err(), "wraps at 65536 on the dimmer");
    }
}
