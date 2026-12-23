//! Keypad buttons (Composer Pro's keypad Properties: Assembled Keypad, Button Settings).
//!
//! A Control4 keypad keeps its button layout on its `keypad_proxy`: each button has an id (the
//! top slot it starts in), a name, a height in slots, an LED behavior and its push and release
//! colors. The proxy reports them in its `GET_PROPERTIES` reply and gives each button a
//! BUTTON_LINK connection named "<button name> Button Link", created at runtime, so other
//! drivers' button links can be wired to it.
//!
//! What this module is: reading that layout and the three changes Composer makes to it, as
//! the device commands it sends to the proxy (`NEW_KEYPAD_BUTTON`, `KEYPAD_BUTTON_INFO`,
//! `DELETE_KEYPAD_BUTTON`). What it is not: pressing a button (`KEYPAD_BUTTON_ACTION`, a plain
//! command for `send_command`) or wiring one (`add_connection`).
//!
//! Observed on a Control4 controller (OS 3.4) with a Configurable Keypad that has no hardware:
//! the proxy creates a button only when `NEW_KEYPAD_BUTTON` carries every parameter Composer
//! sends — without `BUTTON_BEHAVIOR` and `LED_BEHAVIOR` the keypad answers "Required parameters
//! are missing" and nothing is created. A `NEW_KEYPAD_BUTTON` for an id that is already a button
//! is ignored, and a button that overlaps another can't be deleted later (the keypad asserts),
//! so both are refused here before anything is sent. Composer's Reconfigure deletes every button
//! and adds the new layout top first; the same batch of changes does that here. A button's
//! connection id was 300 + 3 × its id on that keypad; the read side matches connections by
//! name instead, so it doesn't depend on that.
//!
//! ponytail: `BUTTON_BEHAVIOR` is always 3, as Composer sends for every button it added in
//! that run; what other values mean isn't known. The keypad's own slot count isn't read, so a
//! button past the bottom of a keypad isn't caught here; the keypad refuses it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::soap::Call;

/// What Composer sends as `BUTTON_BEHAVIOR` for every button it adds (see the module note).
const BUTTON_BEHAVIOR: &str = "3";
/// The tallest button part Composer offers (1, 2 and 3 Slots High).
const MAX_SLOTS: u32 = 3;
/// Composer's colors for a new button: blue when pushed or on, off when released.
const DEFAULT_ON_COLOR: &str = "0000ff";
const DEFAULT_OFF_COLOR: &str = "000000";

/// A button as the keypad reports it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeypadButton {
    /// The top slot the button starts in; also the id every button command takes.
    pub id: u32,
    pub name: String,
    pub slots: u32,
    pub led_behavior: u32,
    pub on_color: String,
    pub off_color: String,
    /// The color the keypad last confirmed; a keypad with no hardware never confirms a change.
    pub current_color: String,
    pub engraving: String,
}

impl KeypadButton {
    fn overlaps(&self, top: u32, slots: u32) -> bool {
        top < self.id + self.slots && self.id < top + slots
    }
}

/// A button's LED on one of the older keypads (`control4_keypad_kpz-*.c4i`), which have no
/// `keypad_proxy` and keep these settings in their item's saved state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonLed {
    pub button: u32,
    pub on_color: String,
    pub off_color: String,
    /// The color the driver last recorded, which the LED can differ from; none until it has one.
    pub current_color: Option<String>,
    pub follow_bound_color: bool,
}

/// The buttons in a keypad's saved state. `None` when any of them is missing a setting, so a
/// layout this doesn't know is never shown, or changed, on a guess.
pub fn parse_button_leds(state: &str) -> Option<Vec<ButtonLed>> {
    let doc = roxmltree::Document::parse(state).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("ButtonSaveData") {
        return None;
    }
    let buttons = root
        .descendants()
        .filter(|n| n.has_tag_name("ButtonInfo"))
        .map(|n| {
            let text = |tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(str::trim);
            let rgb = |tag: &str| color(text(tag)?).ok();
            Some(ButtonLed {
                button: text("ButtonNum")?.parse().ok()?,
                on_color: rgb("LedOnColor")?,
                off_color: rgb("LedOffColor")?,
                current_color: rgb("LedCurColor"),
                follow_bound_color: match text("FollowBoundColor")? {
                    "True" => true,
                    "False" => false,
                    _ => return None,
                },
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!buttons.is_empty()).then_some(buttons)
}

/// When a button's LED lights: the keypad's own names for them.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedBehavior {
    /// The LED shows what the button is connected to says (a light on, a scene active).
    FollowConnection,
    /// The LED shows the push color while the button is held.
    PushRelease,
    /// Programming sets the LED.
    Programmed,
}

impl LedBehavior {
    pub fn code(self) -> u32 {
        match self {
            Self::FollowConnection => 0,
            Self::PushRelease => 2,
            Self::Programmed => 10,
        }
    }

    pub fn name_of(code: u32) -> String {
        match code {
            0 => "follow_connection".into(),
            2 => "push_release".into(),
            10 => "programmed".into(),
            other => other.to_string(),
        }
    }
}

/// A change to a keypad's buttons, sent to its `keypad_proxy`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum KeypadChange {
    /// Add a button whose top is slot `button` (0 = the top of the keypad), `slots` high (1–3),
    /// as dragging a part onto Composer's Assembled Keypad does. Its connection,
    /// "<name> Button Link", appears once it is added; wire it in a later change.
    Add {
        button: u32,
        name: String,
        #[serde(default = "one")]
        slots: u32,
        /// Default push_release, as Composer adds a button.
        #[serde(default)]
        led_behavior: Option<LedBehavior>,
        /// Six hex digits, e.g. `0000ff`. Default blue.
        #[serde(default)]
        on_color: Option<String>,
        /// Six hex digits. Default `000000` (off).
        #[serde(default)]
        off_color: Option<String>,
    },
    /// Change a button's settings (Composer's Button Settings); what is left out stays.
    Set {
        button: u32,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        engraving: Option<String>,
        #[serde(default)]
        led_behavior: Option<LedBehavior>,
        #[serde(default)]
        on_color: Option<String>,
        #[serde(default)]
        off_color: Option<String>,
    },
    /// Remove a button (Composer's right-click delete). What was wired to it is disconnected.
    Remove { button: u32 },
}

fn one() -> u32 {
    1
}

/// A color as the keypad takes it: six hex digits, lower case, no `#`.
pub fn color(c: &str) -> Result<String, String> {
    let c = c.trim().trim_start_matches('#').to_ascii_lowercase();
    if c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(c)
    } else {
        Err(format!("“{c}” isn't a color; give six hex digits, e.g. 0000ff"))
    }
}

impl KeypadChange {
    pub fn button(&self) -> u32 {
        match self {
            Self::Add { button, .. } | Self::Set { button, .. } | Self::Remove { button } => *button,
        }
    }

    /// The device command Composer sends the keypad's proxy for this change.
    pub fn calls(&self, keypad: u32) -> Vec<Call> {
        let id = self.button().to_string();
        let cmd = match self {
            Self::Add { name, slots, led_behavior, on_color, off_color, .. } => {
                let led = led_behavior.unwrap_or(LedBehavior::PushRelease).code().to_string();
                let on = on_color.as_deref().and_then(|c| color(c).ok()).unwrap_or_else(|| DEFAULT_ON_COLOR.into());
                let off = off_color.as_deref().and_then(|c| color(c).ok()).unwrap_or_else(|| DEFAULT_OFF_COLOR.into());
                crate::devicecommand::device_command(
                    "NEW_KEYPAD_BUTTON",
                    &[
                        ("BUTTON_ID", "INTEGER", &id),
                        ("NAME", "STRING", name),
                        ("SLOTS", "INTEGER", &slots.to_string()),
                        ("LED_BEHAVIOR", "INTEGER", &led),
                        ("BUTTON_BEHAVIOR", "INTEGER", BUTTON_BEHAVIOR),
                        ("ON_COLOR", "STRING", &on),
                        ("OFF_COLOR", "STRING", &off),
                    ],
                )
            }
            Self::Set { name, engraving, led_behavior, on_color, off_color, .. } => {
                let led = led_behavior.map(|l| l.code().to_string());
                let on = on_color.as_deref().and_then(|c| color(c).ok());
                let off = off_color.as_deref().and_then(|c| color(c).ok());
                let mut ps: Vec<(&str, &str, &str)> = vec![("BUTTON_ID", "STRING", &id)];
                if let Some(v) = name {
                    ps.push(("NAME", "STRING", v));
                }
                if let Some(v) = engraving {
                    ps.push(("ENGRAVING", "STRING", v));
                }
                // Composer sends it as text here, though NEW_KEYPAD_BUTTON takes it as a number.
                if let Some(v) = &led {
                    ps.push(("LED_BEHAVIOR", "STRING", v));
                }
                if let Some(v) = &on {
                    ps.push(("ON_COLOR", "STRING", v));
                }
                if let Some(v) = &off {
                    ps.push(("OFF_COLOR", "STRING", v));
                }
                crate::devicecommand::device_command("KEYPAD_BUTTON_INFO", &ps)
            }
            Self::Remove { .. } => crate::devicecommand::device_command("DELETE_KEYPAD_BUTTON", &[("BUTTON_ID", "STRING", &id)]),
        };
        vec![Call::new("SendToDevice").num("iddevice", keypad).xml("data", cmd)]
    }

    /// One line for an approval card; `keypad` is the keypad's name.
    pub fn describe(&self, keypad: &str) -> String {
        match self {
            Self::Add { button, name, slots, .. } => {
                let high = if *slots == 1 { "1 slot".to_string() } else { format!("{slots} slots") };
                format!("Add button “{name}” to {keypad} at slot {button} ({high} high)")
            }
            Self::Set { button, .. } => format!("Change button {button} on {keypad}"),
            Self::Remove { button } => format!("Remove button {button} from {keypad}"),
        }
    }

    /// Checks that need nothing but the change itself.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Add { name, slots, on_color, off_color, .. } => {
                if name.trim().is_empty() {
                    return Err("a new keypad button needs a name".into());
                }
                if !(1..=MAX_SLOTS).contains(slots) {
                    return Err(format!("a keypad button is 1 to {MAX_SLOTS} slots high, not {slots}"));
                }
                on_color.iter().chain(off_color).try_for_each(|c| color(c).map(drop))
            }
            Self::Set { name, engraving, led_behavior, on_color, off_color, .. } => {
                if name.as_deref().is_some_and(|n| n.trim().is_empty()) {
                    return Err("a keypad button's name can't be empty".into());
                }
                if name.is_none() && engraving.is_none() && led_behavior.is_none() && on_color.is_none() && off_color.is_none() {
                    return Err("say what to change on the keypad button (name, engraving, led_behavior, on_color or off_color)".into());
                }
                on_color.iter().chain(off_color).try_for_each(|c| color(c).map(drop))
            }
            Self::Remove { .. } => Ok(()),
        }
    }

    /// Apply the change to the keypad's buttons as they are, refusing what the keypad would
    /// refuse or get wrong: a button that isn't there, or one that would overlap another.
    pub fn apply(&self, buttons: &mut Vec<KeypadButton>) -> Result<(), String> {
        self.validate()?;
        let at = |id: u32, bs: &[KeypadButton]| bs.iter().position(|b| b.id == id);
        match self {
            Self::Add { button, name, slots, led_behavior, on_color, off_color } => {
                if let Some(b) = buttons.iter().find(|b| b.overlaps(*button, *slots)) {
                    return Err(format!(
                        "button “{name}” at slot {button} would overlap “{}” (slots {} to {}); remove or move that one first",
                        b.name,
                        b.id,
                        b.id + b.slots - 1
                    ));
                }
                buttons.push(KeypadButton {
                    id: *button,
                    name: name.clone(),
                    slots: *slots,
                    led_behavior: led_behavior.unwrap_or(LedBehavior::PushRelease).code(),
                    on_color: on_color.as_deref().map_or(Ok(DEFAULT_ON_COLOR.into()), color)?,
                    off_color: off_color.as_deref().map_or(Ok(DEFAULT_OFF_COLOR.into()), color)?,
                    current_color: DEFAULT_OFF_COLOR.into(),
                    engraving: String::new(),
                });
                buttons.sort_by_key(|b| b.id);
            }
            Self::Set { button, name, engraving, led_behavior, on_color, off_color } => {
                let i = at(*button, buttons).ok_or_else(|| missing(*button, buttons))?;
                let b = &mut buttons[i];
                if let Some(v) = name {
                    b.name = v.clone();
                }
                if let Some(v) = engraving {
                    b.engraving = v.clone();
                }
                if let Some(v) = led_behavior {
                    b.led_behavior = v.code();
                }
                if let Some(v) = on_color {
                    b.on_color = color(v)?;
                }
                if let Some(v) = off_color {
                    b.off_color = color(v)?;
                }
            }
            Self::Remove { button } => {
                let i = at(*button, buttons).ok_or_else(|| missing(*button, buttons))?;
                buttons.remove(i);
            }
        }
        Ok(())
    }
}

fn missing(id: u32, buttons: &[KeypadButton]) -> String {
    let have: Vec<String> = buttons.iter().map(|b| format!("{} “{}”", b.id, b.name)).collect();
    if have.is_empty() {
        format!("the keypad has no button {id}; it has no buttons")
    } else {
        format!("the keypad has no button {id}; its buttons are {}", have.join(", "))
    }
}

/// The buttons in a keypad proxy's `GET_PROPERTIES` reply, top first. `None` when the reply has
/// no button list: the device isn't a keypad proxy.
pub fn parse_buttons(xml: &str) -> Option<Vec<KeypadButton>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let list = doc.descendants().find(|n| n.has_tag_name("BUTTON_LIST_INFO"))?;
    let text = |n: roxmltree::Node, tag: &str| {
        n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).unwrap_or("").trim().to_string()
    };
    let num = |n: roxmltree::Node, tag: &str| text(n, tag).parse::<u32>().unwrap_or(0);
    let mut buttons: Vec<KeypadButton> = list
        .children()
        .filter(|n| n.has_tag_name("KEYPAD_BUTTON_INFO"))
        .map(|n| KeypadButton {
            id: num(n, "BUTTON_ID"),
            name: text(n, "NAME"),
            slots: num(n, "SLOTS").max(1),
            led_behavior: num(n, "LED_BEHAVIOR"),
            on_color: text(n, "ON_COLOR"),
            off_color: text(n, "OFF_COLOR"),
            current_color: text(n, "CURRENT_COLOR"),
            engraving: text(n, "ENGRAVING"),
        })
        .collect();
    buttons.sort_by_key(|b| b.id);
    Some(buttons)
}

/// The Programming events a keypad proxy offers for the buttons it has now, by event id. The
/// proxy declares only one generic event per action; Composer stores each button's under
/// 5000 + 100 × button id + the `KEYPAD_BUTTON_ACTION` code. Read back on OS 3.4.3 from a double
/// tap on button 3 (5303) and a single tap on button 2 (5202); the others follow the formula.
pub fn button_events(buttons: &[KeypadButton]) -> BTreeMap<u32, String> {
    const ACTIONS: [&str; 5] = ["Released", "Pressed", "Single Tap", "Double Tap", "Triple Tap"];
    buttons
        .iter()
        .flat_map(|b| (0..).zip(ACTIONS).map(move |(code, action)| (5000 + 100 * b.id + code, format!("{} {action}", b.name))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A two-button keypad's saved state on a controller. Button 2 was never lit.
    const STATE: &str = "<ButtonSaveData><KPDVersion>1.0.0.1</KPDVersion><ButtonsInfo>\
        <ButtonInfo><ButtonNum>0</ButtonNum><LedOnColor>000058</LedOnColor><LedOffColor>000000</LedOffColor>\
        <LedCurColor>000058</LedCurColor><ManagedFlag>False</ManagedFlag><CurState>False</CurState>\
        <LedSetColor>False</LedSetColor><FollowBoundColor>False</FollowBoundColor></ButtonInfo>\
        <ButtonInfo><ButtonNum>2</ButtonNum><LedOnColor>b00000</LedOnColor><LedOffColor>0000b0</LedOffColor>\
        <LedCurColor></LedCurColor><ManagedFlag>True</ManagedFlag><CurState>False</CurState>\
        <LedSetColor>False</LedSetColor><FollowBoundColor>True</FollowBoundColor></ButtonInfo>\
        </ButtonsInfo></ButtonSaveData>";

    #[test]
    fn reads_each_button_and_refuses_a_state_it_does_not_know() {
        let b = parse_button_leds(STATE).unwrap();
        assert_eq!(serde_json::to_value(&b).unwrap(), serde_json::json!([
            {"button":0, "on_color":"000058", "off_color":"000000", "current_color":"000058", "follow_bound_color":false},
            {"button":2, "on_color":"b00000", "off_color":"0000b0", "current_color":null, "follow_bound_color":true},
        ]));
        for bad in [
            STATE.replace("<FollowBoundColor>True</FollowBoundColor>", ""),
            STATE.replace("b00000", "red"),
            "<ButtonSaveData><ButtonsInfo/></ButtonSaveData>".into(),
            "<lua_gen_persisting/>".into(),
            String::new(),
        ] {
            assert_eq!(parse_button_leds(&bad), None, "{bad}");
        }
    }

    // Trimmed from a Configurable Keypad's GET_PROPERTIES reply on a Control4 controller.
    const REPLY: &str = "<State><FINISH>0</FINISH><BUTTON_LIST_INFO>\
        <KEYPAD_BUTTON_INFO><BUTTON_ID>3</BUTTON_ID><NAME>Frank</NAME><ENGRAVING/><LED_BEHAVIOR>2</LED_BEHAVIOR>\
        <ON_COLOR>0000ff</ON_COLOR><OFF_COLOR>000000</OFF_COLOR><CURRENT_COLOR>000000</CURRENT_COLOR>\
        <BUTTON_BEHAVIOR>3</BUTTON_BEHAVIOR><SLOTS>3</SLOTS><BINDING>True</BINDING></KEYPAD_BUTTON_INFO>\
        <KEYPAD_BUTTON_INFO><BUTTON_ID>0</BUTTON_ID><NAME>Rocker Top Button</NAME><ENGRAVING/><LED_BEHAVIOR>0</LED_BEHAVIOR>\
        <ON_COLOR>0000ff</ON_COLOR><OFF_COLOR>000000</OFF_COLOR><CURRENT_COLOR>000000</CURRENT_COLOR>\
        <BUTTON_BEHAVIOR>3</BUTTON_BEHAVIOR><SLOTS>3</SLOTS><BINDING>True</BINDING></KEYPAD_BUTTON_INFO>\
        </BUTTON_LIST_INFO></State>";

    fn add(button: u32, slots: u32) -> KeypadChange {
        KeypadChange::Add { button, name: "Lamp".into(), slots, led_behavior: None, on_color: None, off_color: None }
    }

    #[test]
    fn each_button_has_its_own_events() {
        let events = button_events(&parse_buttons(REPLY).unwrap());
        assert_eq!(events.len(), 10);
        assert_eq!(events[&5000], "Rocker Top Button Released");
        assert_eq!(events[&5001], "Rocker Top Button Pressed");
        assert_eq!(events[&5303], "Frank Double Tap");
        assert_eq!(events[&5304], "Frank Triple Tap");
        assert!(button_events(&[]).is_empty());
    }

    #[test]
    fn buttons_are_read_top_first() {
        let bs = parse_buttons(REPLY).unwrap();
        assert_eq!(bs.iter().map(|b| (b.id, b.name.as_str(), b.slots)).collect::<Vec<_>>(), [(0, "Rocker Top Button", 3), (3, "Frank", 3)]);
        assert_eq!(bs[0].led_behavior, 0);
        assert!(parse_buttons("<State><FINISH>0</FINISH></State>").is_none(), "not a keypad");
    }

    #[test]
    fn a_new_button_carries_every_parameter_the_keypad_requires() {
        let xml = add(2, 1).calls(491)[0].encode(false);
        assert!(xml.contains(r#"<param name="iddevice" type="number">491</param>"#), "{xml}");
        assert!(xml.contains("<command>NEW_KEYPAD_BUTTON</command>"), "{xml}");
        for p in ["BUTTON_ID", "NAME", "SLOTS", "LED_BEHAVIOR", "BUTTON_BEHAVIOR", "ON_COLOR", "OFF_COLOR"] {
            assert!(xml.contains(&format!("<name>{p}</name>")), "{p} missing: {xml}");
        }
    }

    #[test]
    fn a_change_sends_only_what_changes() {
        let set = KeypadChange::Set { button: 3, name: Some("Lamp".into()), engraving: None, led_behavior: None, on_color: None, off_color: None };
        let xml = set.calls(491)[0].encode(false);
        assert!(xml.contains("<command>KEYPAD_BUTTON_INFO</command>") && xml.contains("<name>NAME</name>"), "{xml}");
        assert!(!xml.contains("ON_COLOR") && !xml.contains("LED_BEHAVIOR"), "{xml}");
        let rm = KeypadChange::Remove { button: 3 }.calls(491)[0].encode(false);
        assert!(rm.contains("<command>DELETE_KEYPAD_BUTTON</command>") && rm.contains("<name>BUTTON_ID</name>"), "{rm}");
    }

    #[test]
    fn overlaps_and_missing_buttons_are_refused() {
        let mut bs = parse_buttons(REPLY).unwrap();
        assert!(add(2, 1).apply(&mut bs).unwrap_err().contains("overlap “Rocker Top Button”"));
        assert!(add(5, 1).apply(&mut bs).unwrap_err().contains("overlap “Frank”"));
        assert!(KeypadChange::Remove { button: 1 }.apply(&mut bs).unwrap_err().contains("its buttons are 0 “Rocker Top Button”, 3 “Frank”"));
        // Removing one frees its slots for the next change in the same batch.
        KeypadChange::Remove { button: 3 }.apply(&mut bs).unwrap();
        add(3, 2).apply(&mut bs).unwrap();
        add(5, 1).apply(&mut bs).unwrap();
        assert_eq!(bs.iter().map(|b| b.id).collect::<Vec<_>>(), [0, 3, 5]);
    }

    #[test]
    fn bad_values_are_refused_before_anything_is_sent() {
        assert!(add(0, 4).validate().is_err());
        assert!(KeypadChange::Add { button: 0, name: " ".into(), slots: 1, led_behavior: None, on_color: None, off_color: None }.validate().is_err());
        let blue = |c: &str| KeypadChange::Add { button: 0, name: "A".into(), slots: 1, led_behavior: None, on_color: Some(c.into()), off_color: None };
        assert!(blue("blue").validate().is_err());
        assert!(blue("#0000FF").validate().is_ok());
        assert!(blue("#0000FF").calls(1)[0].encode(false).contains("<static>0000ff</static>"));
        let nothing = KeypadChange::Set { button: 0, name: None, engraving: None, led_behavior: None, on_color: None, off_color: None };
        assert!(nothing.validate().is_err());
    }
}
