//! Legacy paddle indicators. Composer sends these settings to the physical driver,
//! even when its light proxy lists the commands. Attachment is independent of color.

use std::sync::Arc;

use c4_ops::{CodeParam, Op};
use c4_project::{ItemKind, Project, Variable};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{actions::outcome, approvals, state::{App, AppError, AppResult}};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightLedArgs {
    pub director: Option<String>,
    /// Physical light or switch, or its legacy light proxy.
    pub id: u32,
    /// Six-digit RGB colors, optionally prefixed with #. Omit unchanged fields.
    pub top_on: Option<String>,
    pub top_off: Option<String>,
    pub bottom_on: Option<String>,
    pub bottom_off: Option<String>,
    /// Set LED Attached explicitly. Omit to leave attachment unchanged.
    pub attached: Option<bool>,
    pub reason: Option<String>,
}

fn device(p: &Project, id: u32) -> Option<u32> {
    let item = p.item(id)?;
    let physical = if item.kind == ItemKind::Proxy { item.parent? } else { id };
    let proxy = p.sole_proxy(physical)?;
    proxy.driver.as_deref()?.eq_ignore_ascii_case("light.c4i").then_some(physical)
}

const SLOTS: [(&str, &str); 4] = [("TOP", "ON"), ("TOP", "OFF"), ("BOTTOM", "ON"), ("BOTTOM", "OFF")];

fn colors(vars: &[Variable], id: u32) -> Option<[String; 4]> {
    let mut values: [String; 4] = Default::default();
    for (i, (button, state)) in SLOTS.iter().enumerate() {
        let key = format!("{button}_BUTTON_{state}_COLOR");
        let var = vars.iter().find(|v| v.device == id && v.name == key)?;
        values[i] = c4_ops::keypad::color(&var.value).ok()?;
    }
    Some(values)
}

/// The four slots' names, in [`colors_of`]'s order.
pub const SLOT_NAMES: [&str; 4] = ["top on", "top off", "bottom on", "bottom off"];

/// The physical device that takes the colors, and its colors as the project last read them.
pub fn colors_of(p: &Project, id: u32) -> Option<(u32, [String; 4])> {
    let device = device(p, id)?;
    Some((device, colors(&p.variables, device)?))
}

/// The commands that make `device`'s LEDs `want`, from `now` (copying one paddle's to another).
pub fn match_ops(device: u32, want: &[String; 4], now: &[String; 4]) -> Vec<Op> {
    let [top_on, top_off, bottom_on, bottom_off] = want.clone().map(Some);
    let a = LightLedArgs { director: None, id: device, top_on, top_off, bottom_on, bottom_off, attached: None, reason: None };
    changes(&a, device, now).unwrap_or_default()
}

pub fn settings(p: &Project, id: u32) -> Option<Value> {
    let device = device(p, id)?;
    let [top_on, top_off, bottom_on, bottom_off] = colors(&p.variables, device)?;
    Some(json!({ "device": device, "top_on": top_on, "top_off": top_off, "bottom_on": bottom_on, "bottom_off": bottom_off }))
}

fn changes(a: &LightLedArgs, device: u32, current: &[String; 4]) -> AppResult<Vec<Op>> {
    let command = |command, name: &str, ty: &str, value| Op::SendCommand {
        device, command, params: vec![CodeParam { name: name.into(), r#type: ty.into(), value }],
    };
    let mut ops = Vec::new();
    let input = [&a.top_on, &a.top_off, &a.bottom_on, &a.bottom_off];
    for (i, (button, state)) in SLOTS.iter().enumerate() {
        let Some(raw) = input[i] else { continue };
        let color = c4_ops::keypad::color(raw).map_err(|_| AppError::Other(format!("Use six RGB digits for {button} {state}, for example #0088ff.")))?;
        if color != current[i] {
            ops.push(command(format!("SET_{button}_LED_{state}"), "RGB", "STRING", color));
        }
    }
    if let Some(attached) = a.attached {
        ops.push(command("SET_LED_ATTACHED".into(), "ATTACHED", "BOOL", if attached { "True" } else { "False" }.into()));
    } else if input.iter().all(|v| v.is_none()) {
        return Err(AppError::Other("Choose an LED color or set LED Attached.".into()));
    }
    Ok(ops)
}

pub async fn set_light_leds(app: &Arc<App>, a: LightLedArgs, source: &str) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    // Approval refreshes the project before applying. Only the colors need a live read here.
    let snap = s.snapshot(false).await?;
    let id = device(&snap.project, a.id).ok_or_else(|| AppError::Other("Choose a legacy light or switch with a light proxy.".into()))?;
    let vars = s.director.live_variables(id).await?;
    let current = colors(&vars, id).ok_or_else(|| AppError::Other("This device does not report all four paddle LED colors.".into()))?;
    let ops = changes(&a, id, &current)?;
    if ops.is_empty() {
        return Ok(json!({"status":"unchanged", "message":"The LED colors already match."}));
    }
    let approval = approvals::propose(app, Some(&s.id), ops, a.reason, source).await?;
    Ok(outcome(&approval))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Project {
        let mut p = Project::parse(r#"<currentstate><systemitems>
          <item><id>10</id><type>6</type><subitems>
          <item><id>11</id><type>7</type><c4i>light.c4i</c4i></item>
          </subitems></item></systemitems></currentstate>"#).unwrap();
        // Deliberately out of display order: Director identifies colors by name.
        for (index, (name, value)) in [
            ("BOTTOM_BUTTON_OFF_COLOR", "445566"),
            ("TOP_BUTTON_ON_COLOR", "112233"),
            ("BOTTOM_BUTTON_ON_COLOR", "334455"),
            ("TOP_BUTTON_OFF_COLOR", "223344"),
        ].into_iter().enumerate() {
            p.variables.push(Variable {
                device: 10, id: index as u32, name: name.into(),
                value: value.into(), var_type: 1, readonly: true, hidden: false, description: String::new(),
            });
        }
        p
    }

    #[test]
    fn physical_device_owns_the_colors_even_for_a_proxy_selection() {
        let mut p = fixture();
        assert_eq!(device(&p, 11), Some(10));
        assert_eq!(settings(&p, 10).unwrap(), json!({
            "device":10, "top_on":"112233", "top_off":"223344", "bottom_on":"334455", "bottom_off":"445566"
        }));
        p.variables.pop();
        assert!(settings(&p, 10).is_none());
        p.items.get_mut(&11).unwrap().driver = Some("light_v2.c4i".into());
        assert_eq!(device(&p, 10), None);
        assert_eq!(device(&p, 11), None);
    }

    #[test]
    fn four_independent_colors_and_explicit_attachment() {
        let p = fixture();
        let args: LightLedArgs = serde_json::from_value(json!({
            "id":11, "top_on":"#AB1234", "top_off":"000000", "bottom_on":"cc5500", "bottom_off":"987654", "attached":false
        })).unwrap();
        let id = device(&p, args.id).unwrap();
        let ops = changes(&args, id, &colors(&p.variables, id).unwrap()).unwrap();
        let expected = [
            ("SET_TOP_LED_ON", "RGB", "STRING", "ab1234"),
            ("SET_TOP_LED_OFF", "RGB", "STRING", "000000"),
            ("SET_BOTTOM_LED_ON", "RGB", "STRING", "cc5500"),
            ("SET_BOTTOM_LED_OFF", "RGB", "STRING", "987654"),
            ("SET_LED_ATTACHED", "ATTACHED", "BOOL", "False"),
        ];
        assert_eq!(ops.len(), expected.len());
        for (op, (command, name, ty, value)) in ops.iter().zip(expected) {
            assert_eq!(*op, Op::SendCommand { device: 10, command: command.into(),
                params: vec![CodeParam { name: name.into(), r#type: ty.into(), value: value.into() }] });
        }
    }

    #[test]
    fn color_only_keeps_attachment_and_invalid_changes_fail_before_submission() {
        let current = colors(&fixture().variables, 10).unwrap();
        let mut a: LightLedArgs = serde_json::from_value(json!({"id":10, "top_on":"112233"})).unwrap();
        assert!(changes(&a, 10, &current).unwrap().is_empty());
        a.bottom_on = Some("#FF0000".into());
        assert_eq!(changes(&a, 10, &current).unwrap().len(), 1);
        a.bottom_off = Some("zzzzzz".into());
        assert!(changes(&a, 10, &current).is_err());
        assert!(serde_json::from_value::<LightLedArgs>(json!({"id":10, "buttons_attached":true})).is_err());
    }
}
