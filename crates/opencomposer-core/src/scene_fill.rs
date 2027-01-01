//! Filling an Advanced Lighting scene from the room as it is: each light's level (and colour,
//! when it reports one) read live, and the scene set to that, a light at a time, as one change.
//! Set the room by hand, then capture it. `preview` says what each light would be set to; the
//! same call without it proposes `set_scene_light` for every light that changes.
//!
//! What it is not: changing a scene's settings, or its lights' tracking options (those stay).

use std::sync::Arc;

use c4_ops::Op;
use c4_ops::agents::{self, AgentData, LightColor, LightStep};
use c4_project::{ItemKind, Project, Variable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{actions::outcome, approvals, state::{App, AppError, AppResult}};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneFromRoomArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// The Advanced Lighting agent.
    pub agent: u32,
    /// The scene to fill (its id, from agent_view).
    pub scene: u32,
    /// Also every light in this room the agent can use, besides the scene's own.
    #[serde(default)]
    pub room: Option<u32>,
    /// Only these lights (their light proxies). Omit for the scene's lights (and `room`'s).
    #[serde(default)]
    pub lights: Vec<u32>,
    /// Leave out lights that are off and not in the scene yet (a scene's own lights that are
    /// off are set to off).
    #[serde(default)]
    pub skip_off: bool,
    /// Ramp time (ms) for every light. Omit to keep each light's own (1 s for new ones).
    #[serde(default)]
    pub rate_ms: Option<u32>,
    /// Only say what each light would be set to; propose nothing.
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// One light: what the scene does with it now, what it's at in the room, and what it becomes.
#[derive(Debug, Clone, Serialize)]
pub struct Capture {
    pub light: u32,
    pub name: String,
    pub room: Option<String>,
    /// Already in the scene.
    pub member: bool,
    /// Its steps in the scene now (empty for a new light).
    pub was: Vec<LightStep>,
    /// What it is at right now, as read.
    pub level: Option<u32>,
    pub color: Option<LightColor>,
    /// What the scene would hold: one step at that level and colour.
    pub steps: Vec<LightStep>,
    /// Why it's left as it is, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

fn var<'a>(vars: &'a [Variable], names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| vars.iter().find(|v| v.name.eq_ignore_ascii_case(n)).map(|v| v.value.trim())).filter(|v| !v.is_empty())
}

fn num(vars: &[Variable], names: &[&str]) -> Option<f64> {
    var(vars, names)?.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// A light's level 0-100 from its variables. Drivers name it differently (Control4's
/// LIGHT_LEVEL, a Hue's "Brightness Percent"); a light that's off is 0 whatever its level says.
pub fn level_of(vars: &[Variable]) -> Option<u32> {
    let level = num(vars, &["LIGHT_LEVEL", "BRIGHTNESS PERCENT", "LEVEL", "BRIGHTNESS", "LIGHT_BRIGHTNESS_CURRENT"]);
    let state = var(vars, &["LIGHT_STATE", "POWER_STATE", "STATE"]);
    let off = state.is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
    match (level, off) {
        (_, true) => Some(0),
        (Some(l), _) => Some(l.round().clamp(0.0, 100.0) as u32),
        (None, false) => state.map(|s| if matches!(s.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes") { 100 } else { 0 }),
    }
}

/// The colour a light shows, when it reports one: xy with its mode, a colour temperature, or a
/// hue and saturation.
pub fn color_of(vars: &[Variable]) -> Option<LightColor> {
    let x = num(vars, &["LIGHT_COLOR_CURRENT_X", "CURRENT COLOR X"]);
    let y = num(vars, &["LIGHT_COLOR_CURRENT_Y", "CURRENT COLOR Y"]);
    let mode = num(vars, &["LIGHT_COLOR_CURRENT_MODE"]).map(|m| m as i64);
    if let (Some(x), Some(y)) = (x, y) {
        if y > 0.0 {
            return Some(LightColor::from_xy(x, y, mode.unwrap_or(0)));
        }
    }
    if let Some(k) = num(vars, &["LIGHT_COLOR_CURRENT_CCT", "CURRENT CCT", "COLOR_TEMPERATURE", "CCT", "KELVIN"]) {
        let kelvin = (k.round() as u32).clamp(agents::KELVIN_MIN, agents::KELVIN_MAX);
        return Some(LightColor::Temperature { kelvin });
    }
    let hue = num(vars, &["LIGHT_COLOR_CURRENT_HUE", "CURRENT COLOR HUE", "COLOR_HUE", "HUE"])?;
    let sat = num(vars, &["LIGHT_COLOR_CURRENT_SATURATION", "CURRENT COLOR SATURATION", "COLOR_SATURATION", "SATURATION"])?;
    let saturation = if sat <= 1.0 { sat * 100.0 } else { sat };
    Some(LightColor::Hue { hue: (hue.rem_euclid(360.0).round() as u32) % 360, saturation: saturation.round().clamp(0.0, 100.0) as u32 })
}

/// The lights to capture: `lights` if given, else the scene's, and the usable lights in `room`.
fn targets(p: &Project, scene: &agents::LightingScene, room: Option<u32>, lights: &[u32]) -> AppResult<Vec<u32>> {
    let usable = |id: u32| {
        p.item(id).is_some_and(|i| {
            i.driver.as_deref().is_some_and(|d| agents::SCENE_LIGHT_DRIVERS.iter().any(|w| w.eq_ignore_ascii_case(d)))
        })
    };
    let mut out: Vec<u32> = Vec::new();
    if !lights.is_empty() {
        for &l in lights {
            if !usable(l) {
                return Err(AppError::Other(format!("“{}” isn't a light the lighting agent can use (pick its light proxy).", p.name_of(l))));
            }
            if !out.contains(&l) {
                out.push(l);
            }
        }
        return Ok(out);
    }
    out.extend(scene.members.iter().map(|m| m.device));
    if let Some(r) = room {
        if p.item(r).map(|i| i.kind) != Some(ItemKind::Room) {
            return Err(AppError::Other(format!("“{}” isn't a room.", p.name_of(r))));
        }
        for id in p.subtree(r) {
            if usable(id) && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        return Err(AppError::Other(format!("“{}” has no lights yet: pick a room to capture.", scene.name)));
    }
    Ok(out)
}

/// What each light becomes, from its variables as read (`None`: couldn't be read, and why).
pub fn plan(
    p: &Project,
    scene: &agents::LightingScene,
    ids: &[u32],
    read: &[Result<Vec<Variable>, String>],
    skip_off: bool,
    rate_ms: Option<u32>,
) -> Vec<Capture> {
    ids.iter()
        .zip(read)
        .map(|(&light, vars)| {
            let member = scene.members.iter().find(|m| m.device == light);
            let was = member.map(|m| m.steps.clone()).unwrap_or_default();
            let rate = rate_ms.or_else(|| was.first().map(|s| s.rate_ms)).unwrap_or(1000);
            let (level, color) = match vars {
                Ok(v) => (level_of(v), color_of(v)),
                Err(_) => (None, None),
            };
            // A light that's off has no colour to keep.
            let color = color.filter(|_| level != Some(0));
            let steps = vec![LightStep { delay_ms: 0, level, rate_ms: rate, color: color.clone() }];
            let skipped = match vars {
                Err(e) => Some(format!("Couldn't read it: {e}")),
                Ok(_) if level.is_none() => Some("It doesn't report a level".into()),
                Ok(_) if level == Some(0) && skip_off && member.is_none() => Some("Off, and not in the scene".into()),
                Ok(_) if was == steps => Some("The scene has it like this already".into()),
                Ok(_) => None,
            };
            Capture {
                light,
                name: p.name_of(light),
                room: p.room_of(light).map(|r| r.name.clone()),
                member: member.is_some(),
                was,
                level,
                color,
                steps,
                skipped,
            }
        })
        .collect()
}

pub async fn scene_from_room(app: &Arc<App>, a: SceneFromRoomArgs, source: &str) -> AppResult<Value> {
    if let Some(r) = a.rate_ms {
        if r > agents::MAX_STEP_MS {
            return Err(AppError::Other("A ramp is at most an hour.".into()));
        }
    }
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let Some(AgentData::Lighting { scenes }) = snap.agents.agent_data.get(&a.agent) else {
        return Err(AppError::Other(format!("“{}” isn't an Advanced Lighting agent.", p.name_of(a.agent))));
    };
    let scene = scenes
        .iter()
        .find(|x| x.id == a.scene)
        .ok_or_else(|| AppError::Other(format!("The lighting agent has no scene #{}.", a.scene)))?;
    let ids = targets(p, scene, a.room, &a.lights)?;
    let mut read = Vec::with_capacity(ids.len());
    for &id in &ids {
        read.push(s.director.live_variables(id).await.map_err(|e| e.to_string()));
    }
    let lights = plan(p, scene, &ids, &read, a.skip_off, a.rate_ms);
    let changing: Vec<&Capture> = lights.iter().filter(|c| c.skipped.is_none()).collect();
    if a.preview {
        return Ok(json!({ "scene": { "id": scene.id, "name": scene.name }, "lights": lights, "changing": changing.len() }));
    }
    if changing.is_empty() {
        return Ok(json!({ "status": "unchanged", "message": "The scene matches the room already.", "lights": lights }));
    }
    app.ensure_writable(&app.resolve_director(Some(&s.id))?)?;
    let ops: Vec<Op> = changing
        .iter()
        .map(|c| Op::SetSceneLight { agent: a.agent, scene: a.scene, light: c.light, steps: c.steps.clone(), now: Default::default() })
        .collect();
    let n = ops.len();
    let reason = a.reason.or_else(|| Some(format!("Set {n} {} in “{}” to how the room is now", if n == 1 { "light" } else { "lights" }, scene.name)));
    let approval = approvals::propose(app, Some(&s.id), ops, reason, source).await?;
    let mut out = outcome(&approval);
    out["lights"] = json!(lights);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(name: &str, value: &str) -> Variable {
        Variable { device: 1, id: 0, name: name.into(), value: value.into(), var_type: 1, readonly: true, hidden: false, description: String::new() }
    }

    #[test]
    fn reads_levels_under_their_many_names() {
        assert_eq!(level_of(&[v("LIGHT_LEVEL", "42")]), Some(42));
        assert_eq!(level_of(&[v("Brightness Percent", "73.6")]), Some(74));
        // Off wins over a stale level.
        assert_eq!(level_of(&[v("LIGHT_LEVEL", "60"), v("LIGHT_STATE", "0")]), Some(0));
        assert_eq!(level_of(&[v("POWER_STATE", "on")]), Some(100));
        assert_eq!(level_of(&[v("SOMETHING", "1")]), None);
    }

    #[test]
    fn reads_colours() {
        assert_eq!(color_of(&[v("LIGHT_COLOR_CURRENT_CCT", "2700")]), Some(LightColor::Temperature { kelvin: 2700 }));
        assert_eq!(color_of(&[v("Current Color Hue", "-30"), v("Current Color Saturation", "0.5")]), Some(LightColor::Hue { hue: 330, saturation: 50 }));
        assert!(matches!(color_of(&[v("LIGHT_COLOR_CURRENT_X", "0.45"), v("LIGHT_COLOR_CURRENT_Y", "0.41"), v("LIGHT_COLOR_CURRENT_MODE", "1")]),
            Some(LightColor::Temperature { .. })));
        assert_eq!(color_of(&[v("LIGHT_LEVEL", "40")]), None);
    }

    #[test]
    fn plans_one_step_per_light_and_skips_what_matches() {
        let p = Project::default();
        let step = |level| LightStep { delay_ms: 0, level: Some(level), rate_ms: 2000, color: None };
        let scene = agents::LightingScene {
            id: 1, name: "Evening".into(), toggle_id: None, active: false,
            members: vec![agents::LightingMember { device: 10, steps: vec![step(30)], tracking: None, flash: false, ignore_ramp: false }],
            ..Default::default()
        };
        let read = vec![Ok(vec![v("LIGHT_LEVEL", "30")]), Ok(vec![v("LIGHT_LEVEL", "0")]), Ok(vec![v("LIGHT_LEVEL", "80")]), Err("offline".into())];
        let out = plan(&p, &scene, &[10, 11, 12, 13], &read, true, None);
        assert_eq!(out[0].skipped.as_deref(), Some("The scene has it like this already"));
        assert_eq!(out[1].skipped.as_deref(), Some("Off, and not in the scene"));
        assert_eq!(out[2].skipped, None);
        assert_eq!(out[2].steps, vec![LightStep { delay_ms: 0, level: Some(80), rate_ms: 1000, color: None }]);
        assert!(out[3].skipped.as_deref().unwrap().contains("offline"));
        // A forced ramp makes the matching light change too.
        let out = plan(&p, &scene, &[10], &read[..1], true, Some(500));
        assert_eq!(out[0].skipped, None);
    }
}
