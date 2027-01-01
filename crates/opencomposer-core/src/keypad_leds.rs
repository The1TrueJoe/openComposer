//! Button LEDs on Control4's older keypads (`control4_keypad_kpz-*.c4i`): Composer's LED
//! properties for a button, On Color, Off Color and Follow Bound Color. These keypads have no
//! `keypad_proxy`, so `keypad_buttons` can't read them. They keep the settings in their item's
//! saved state, and Composer changes each one with its own command to the keypad.
//!
//! What it is not: turning an LED on or off. Only the button's link does that. A write to the
//! `LED_<n>_STATE` variable changes the state and current color the driver reports, but sends the
//! keypad nothing, as the Zigbee log of a real one showed. So the current color reported here is
//! what the driver last recorded, and the LED can differ. Colors do reach the keypad.
//!
//! Seen on a two-button keypad without hardware (OS 3.4.3): with Follow Bound Color on, colors
//! from the button's link replace these; with it off they are ignored, but the link still turns
//! the LED on and off. Turning it on makes the keypad ask the link for its colors again. The
//! keypad raised a very dim color when saving it (`0a0a0a` became `0f0f0f`).

use std::sync::Arc;

use c4_ops::{CodeParam, Op, keypad::ButtonLed};
use c4_project::Project;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{actions::outcome, approvals, state::{App, AppError, AppResult}};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeypadLedArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The keypad.
    pub id: u32,
    /// The button's `button` from the keypad's keypad_leds (get_item). It is not the number in the
    /// button's name: a two-button keypad's are 0 and 2.
    pub button: u32,
    /// Six-digit RGB colors, optionally prefixed with #. Omit unchanged fields.
    #[serde(default)]
    pub on_color: Option<String>,
    #[serde(default)]
    pub off_color: Option<String>,
    /// Take the colors from what the button is linked to. Omit to leave it unchanged.
    #[serde(default)]
    pub follow_bound_color: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Whether the item is one of these keypads.
pub fn is_keypad(p: &Project, id: u32) -> bool {
    p.item(id).and_then(|i| i.driver.as_deref()).is_some_and(|d| d.to_ascii_lowercase().starts_with("control4_keypad_kpz-"))
}

fn changes(a: &KeypadLedArgs, buttons: &[ButtonLed]) -> AppResult<Vec<Op>> {
    let now = buttons.iter().find(|b| b.button == a.button).ok_or_else(|| {
        let have: Vec<String> = buttons.iter().map(|b| b.button.to_string()).collect();
        AppError::Other(format!("This keypad has no button {}; its buttons are {}.", a.button, have.join(", ")))
    })?;
    if a.on_color.is_none() && a.off_color.is_none() && a.follow_bound_color.is_none() {
        return Err(AppError::Other("Choose an on color, an off color or Follow Bound Color to change.".into()));
    }
    let command = |command: &str, name: &str, ty: &str, value: String| Op::SendCommand {
        device: a.id,
        command: command.into(),
        params: vec![
            CodeParam { name: name.into(), r#type: ty.into(), value },
            CodeParam { name: "BUTTON_ID".into(), r#type: "INTEGER".into(), value: a.button.to_string() },
        ],
    };
    let mut ops = Vec::new();
    // First, so that turning it off keeps the link from replacing the colors that follow.
    if let Some(follow) = a.follow_bound_color.filter(|f| *f != now.follow_bound_color) {
        ops.push(command("SET_FOLLOW_BOUND_COLOR", "FOLLOW", "BOOL", if follow { "True" } else { "False" }.into()));
    }
    for (raw, current, name) in [(&a.on_color, &now.on_color, "SET_LED_ON"), (&a.off_color, &now.off_color, "SET_LED_OFF")] {
        let Some(raw) = raw else { continue };
        let color = c4_ops::keypad::color(raw).map_err(AppError::Other)?;
        if color != *current {
            ops.push(command(name, "COLOR", "STRING", color));
        }
    }
    Ok(ops)
}

/// The commands that make button `now` on `keypad` look like `want` (copying between keypads).
pub fn match_ops(keypad: u32, want: &ButtonLed, now: &ButtonLed) -> Vec<Op> {
    let a = KeypadLedArgs {
        director: None, id: keypad, button: now.button, on_color: Some(want.on_color.clone()), off_color: Some(want.off_color.clone()),
        follow_bound_color: Some(want.follow_bound_color), reason: None,
    };
    changes(&a, std::slice::from_ref(now)).unwrap_or_default()
}

pub async fn set_keypad_leds(app: &Arc<App>, a: KeypadLedArgs, source: &str) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    // Approval refreshes the project before applying. Only the LEDs need a live read here.
    let snap = s.snapshot(false).await?;
    if !is_keypad(&snap.project, a.id) {
        return Err(AppError::Other(format!(
            "#{} isn't one of Control4's older keypads (control4_keypad_kpz-…). For a keypad with a keypad_proxy, use keypad_buttons.", a.id
        )));
    }
    let buttons = s.director.item_state(a.id).await?.as_deref().and_then(c4_ops::keypad::parse_button_leds)
        .ok_or_else(|| AppError::Other("This keypad does not report its button LEDs.".into()))?;
    let ops = changes(&a, &buttons)?;
    if ops.is_empty() {
        return Ok(json!({"status":"unchanged", "message":"The button's LED settings already match."}));
    }
    let approval = approvals::propose(app, Some(&s.id), ops, a.reason, source).await?;
    Ok(outcome(&approval))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buttons() -> Vec<ButtonLed> {
        [(0, "000058", "000000", false), (2, "b00000", "0000b0", true)]
            .map(|(button, on, off, follow_bound_color)| ButtonLed {
                button, on_color: on.into(), off_color: off.into(), current_color: None, follow_bound_color,
            })
            .into()
    }

    fn args(v: Value) -> KeypadLedArgs {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn sends_the_commands_composer_sends_and_only_for_what_changes() {
        let b = buttons();
        let ops = changes(&args(json!({
            "id":9, "button":2, "on_color":"#FF8040", "off_color":"112233", "follow_bound_color":false
        })), &b).unwrap();
        let expected = [
            ("SET_FOLLOW_BOUND_COLOR", "FOLLOW", "BOOL", "False"),
            ("SET_LED_ON", "COLOR", "STRING", "ff8040"),
            ("SET_LED_OFF", "COLOR", "STRING", "112233"),
        ];
        assert_eq!(ops.len(), expected.len());
        for (op, (command, name, ty, value)) in ops.iter().zip(expected) {
            assert_eq!(*op, Op::SendCommand { device: 9, command: command.into(), params: vec![
                CodeParam { name: name.into(), r#type: ty.into(), value: value.into() },
                CodeParam { name: "BUTTON_ID".into(), r#type: "INTEGER".into(), value: "2".into() },
            ] });
        }
        assert!(changes(&args(json!({"id":9, "button":2, "on_color":"B00000", "follow_bound_color":true})), &b).unwrap().is_empty());
    }

    #[test]
    fn refuses_an_unknown_button_a_bad_color_and_an_empty_change() {
        let b = buttons();
        let err = |v| changes(&args(v), &b).unwrap_err().to_string();
        assert!(err(json!({"id":9, "button":1, "on_color":"000000"})).contains("its buttons are 0, 2"));
        assert!(err(json!({"id":9, "button":0, "on_color":"blue"})).contains("six hex digits"));
        assert!(err(json!({"id":9, "button":0})).contains("Choose"));
        assert!(serde_json::from_value::<KeypadLedArgs>(json!({"id":9, "button":0, "color":"000000"})).is_err());
    }

    #[test]
    fn only_the_older_keypads() {
        let p = Project::parse(r#"<currentstate><systemitems>
          <item><id>9</id><type>7</type><c4i>control4_keypad_kpz-11-w.c4i</c4i></item>
          <item><id>10</id><type>7</type><c4i>keypad_proxy.c4i</c4i></item>
          </systemitems></currentstate>"#).unwrap();
        assert!(is_keypad(&p, 9));
        assert!(!is_keypad(&p, 10) && !is_keypad(&p, 11));
    }
}
