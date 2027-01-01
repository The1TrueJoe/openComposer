//! The ops that change built-in agents other than the Scheduler: Advanced Lighting scenes,
//! Announcements, Wake/Sleep rooms, push and email notifications, timers. Their variants live in
//! [`Op`]; this is how each predicts, validates, describes itself and what it sends.
//!
//! Every change is a `SendToDevice` to the agent with the agent's own command
//! (`NEW_SCENE`, `modify_announcement`, `MODIFY_TEMPLATE`, …), checked against the Virtual
//! Director. The agents keep their data in
//! the project (`Project::agent_data`), so a change is verified by reading the project back.
//!
//! Some calls need what the project holds now (how many steps a light has, the parts of an
//! announcement the spec doesn't cover). [`prepare`] fills those in from the snapshot the
//! change is predicted on; ops that weren't prepared fall back to what the op alone says.

use c4_project::Project;
use crate::agents::{self, AgentData, AgentKind, AgentState, LightStep};
use c4_project::ItemKind;
use crate::{Op, OpError};
use c4_soap::soap::Call;
use c4_soap::devicecommand::DeviceCommand;

/// What a light has in a scene now, filled in by [`prepare`] for `SetSceneLight`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberNow {
    /// Not prepared: assume the light is in the scene with as many steps as asked for.
    #[default]
    Unknown,
    Absent,
    Steps(usize),
}

/// Steps a light can have in one scene; Composer has no limit, but more is a mistake.
const MAX_STEPS: usize = 20;

fn send(agent: u32, command: &str, params: &[(&str, &str, &str)]) -> Call {
    Call::new("SendToDevice").num("iddevice", agent).xml("data", DeviceCommand::new(command).params(params.iter().copied()))
}

fn bad(msg: impl Into<String>) -> OpError {
    OpError::BadAgentChange(msg.into())
}

/// The agent's data, or why `agent` isn't that kind of agent. `p` validates the agent's kind;
/// the data itself lives in the `agents` overlay, not on the project.
fn data_of<'a>(p: &Project, agents: &'a mut AgentState, agent: u32, want: AgentKind) -> Result<&'a mut AgentData, OpError> {
    let it = p.item(agent).ok_or(OpError::NoSuchItem(agent))?;
    let kind = it.driver.as_deref().and_then(AgentKind::from_driver);
    if kind != Some(want) {
        return Err(OpError::WrongAgent { id: agent, name: it.name.clone(), want: want.title() });
    }
    Ok(agents.agent_data.entry(agent).or_insert_with(|| AgentData::empty(want).expect("not the Scheduler")))
}

fn data_ref(agents: &AgentState, agent: u32) -> Option<&AgentData> {
    agents.agent_data.get(&agent)
}

fn unique(name: &str, taken: impl Iterator<Item = (u32, String)>, own: Option<u32>, what: &str) -> Result<(), OpError> {
    let n = name.trim();
    if n.is_empty() {
        return Err(OpError::EmptyName);
    }
    if taken.into_iter().any(|(id, t)| Some(id) != own && t.trim().eq_ignore_ascii_case(n)) {
        return Err(bad(format!("there is already {what} named “{n}”")));
    }
    Ok(())
}

/// The lowest id no record uses: what the agents hand out.
fn free_id(used: impl Iterator<Item = u32>, from: u32) -> u32 {
    let used: std::collections::BTreeSet<u32> = used.collect();
    (from..).find(|i| !used.contains(i)).unwrap_or(from)
}

fn driver_of(p: &Project, id: u32) -> String {
    p.item(id).and_then(|i| i.driver.clone()).unwrap_or_default().to_ascii_lowercase()
}

/// The item, if it is a proxy whose driver is one of `drivers` (or starts with a `prefix*`).
fn expect_driver(p: &Project, id: u32, drivers: &[&str], what: &str) -> Result<(), OpError> {
    let it = p.item(id).ok_or(OpError::NoSuchItem(id))?;
    let d = driver_of(p, id);
    let ok = drivers.iter().any(|w| match w.strip_suffix('*') {
        Some(prefix) => d.starts_with(&prefix.to_ascii_lowercase()),
        None => d == w.to_ascii_lowercase(),
    });
    if ok {
        return Ok(());
    }
    let hint = match p.sole_proxy(id) {
        Some(px) => format!("; use its proxy #{} “{}”", px.id, px.name),
        None => String::new(),
    };
    Err(bad(format!("#{id} “{}” isn't {what}{hint}", it.name)))
}

fn drop_programming(p: &mut Project, agent: u32, events: &[u32]) {
    for e in events {
        p.programming.remove(&c4_project::event_key(agent, *e));
    }
}

/// Preview and preflight check the same project without adding a temporary item.
pub fn driver_agent_root(p: &Project, project: u32, driver: &str) -> Result<u32, OpError> {
    if !crate::is_agent_file_name(driver) {
        return Err(OpError::BadDriverFile(driver.into()));
    }
    if let Some(have) = p.devices_running(driver).next() {
        return Err(bad(format!("{driver} is already in the project as #{} “{}”", have.id, have.name)));
    }
    let root = p.root.ok_or(OpError::NoSuchItem(0))?;
    if project != 0 && project != root {
        return Err(bad("The project changed. Refresh the agent list."));
    }
    crate::expect_kind(p, root, &[ItemKind::Project], "an agent", "project")?;
    Ok(root)
}

/// Both kinds of agent are system components. Built-ins name their control
/// in item XML. A DriverWorks agent uses a separate package parameter.
pub(crate) fn add_call(project: u32, name: &str) -> Call {
    Call::new("AddItem")
        .num("idparent", if project != 0 { project } else { 1 })
        .str("name", name.trim())
        .num("type", ItemKind::Agent.code())
}

/// Fill in what the op's calls need from the project it will be applied to.
pub fn prepare(op: &mut Op, p: &Project, agents: &AgentState) {
    match op {
        Op::AddAgent { project, .. } | Op::AddDriverAgent { project, .. } => *project = p.root.unwrap_or(1),
        Op::SetSceneLight { agent, scene, light, now, .. } => {
            *now = match data_ref(agents, *agent) {
                Some(AgentData::Lighting { scenes }) => match scenes.iter().find(|s| s.id == *scene) {
                    Some(s) => match s.members.iter().find(|m| m.device == *light) {
                        Some(m) => MemberNow::Steps(m.steps.len()),
                        None => MemberNow::Absent,
                    },
                    None => MemberNow::Unknown,
                },
                _ => MemberNow::Unknown,
            };
        }
        Op::AddAnnouncement { announcement, xml, .. } => {
            *xml = announcement.to_xml(0, None, |id| room_id(p, id), |id| has_onscreen(p, id));
        }
        Op::ModifyAnnouncement { agent, id, announcement, xml } => {
            let current = match data_ref(agents, *agent) {
                Some(AgentData::Announcements { announcements }) => announcements.iter().find(|a| a.id == *id),
                _ => None,
            };
            *xml = announcement.to_xml(*id, current, |id| room_id(p, id), |id| has_onscreen(p, id));
        }
        Op::ModifyWakeSleepRoom { agent, id, room, .. } => {
            if let Some(AgentData::WakeSleep { rooms }) = data_ref(agents, *agent) {
                if let Some(w) = rooms.iter().find(|w| w.id == *id) {
                    *room = w.room;
                }
            }
        }
        _ => {}
    }
}

/// A touchscreen's navigator: the `uidevice.c4i` proxy of a touchscreen (not the one under
/// a controller, which is the controller's own on-screen UI).
pub fn is_touchscreen(p: &Project, id: u32) -> bool {
    let parent = p.item(id).and_then(|i| i.parent);
    driver_of(p, id) == "uidevice.c4i" && parent.is_some_and(|x| driver_of(p, x).starts_with("uidevice_"))
}

/// What can show an announcement, as Composer stores it: a controller (its `controller.c4i`
/// proxy, shown on its video output) or a touchscreen.
pub fn is_navigator(p: &Project, id: u32) -> bool {
    driver_of(p, id) == "controller.c4i" || is_touchscreen(p, id)
}

fn room_id(p: &Project, id: u32) -> u32 {
    p.room_of(id).map(|r| r.id).unwrap_or(0)
}

/// Controllers show announcements on their video outputs; touchscreens don't have one.
fn has_onscreen(p: &Project, id: u32) -> bool {
    !driver_of(p, id).starts_with("uidevice")
}

/// One line for an approval card, or `None` for ops that aren't agent ops.
pub fn describe(op: &Op, p: &Project, agents: &AgentState) -> Option<String> {
    let n = |id: u32| format!("“{}”", p.name_of(id));
    let scene_name = |agent: u32, scene: u32| match data_ref(agents, agent) {
        Some(AgentData::Lighting { scenes }) => scenes.iter().find(|s| s.id == scene).map(|s| format!("“{}”", s.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{scene}"));
    let ann_name = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::Announcements { announcements }) => announcements.iter().find(|a| a.id == id).map(|a| format!("“{}”", a.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let ws_room = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::WakeSleep { rooms }) => rooms.iter().find(|w| w.id == id).map(|w| n(w.room)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let push_name = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::Push { templates, .. }) => templates.iter().find(|t| t.id == id).map(|t| format!("“{}”", t.spec.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let email_name = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::Email { templates }) => templates.iter().find(|t| t.id == id).map(|t| format!("“{}”", t.spec.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let timer_name = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::Timers { timers }) => timers.iter().find(|t| t.id == id).map(|t| format!("“{}”", t.spec.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let group_name = |agent: u32, id: u32| match data_ref(agents, agent) {
        Some(AgentData::MediaSessions(m)) => m.groups.iter().find(|g| g.id == id).map(|g| format!("“{}”", g.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"));
    let runs = |t: &agents::TimerSpec| format!("{}{}", agents::interval_text(t.interval_ms), if t.repeating { ", repeating" } else { "" });
    Some(match op {
        Op::AddLightingScene { name, .. } => format!("Add Advanced Lighting scene “{name}”"),
        Op::RenameLightingScene { agent, scene, name } => format!("Rename lighting scene {} to “{name}”", scene_name(*agent, *scene)),
        Op::RemoveLightingScene { agent, scene } => format!("Remove lighting scene {}", scene_name(*agent, *scene)),
        Op::SetSceneLight { agent, scene, light, steps, .. } => {
            let what: Vec<String> = steps.iter().map(LightStep::text).collect();
            format!("Set {} in lighting scene {}: {}", n(*light), scene_name(*agent, *scene), what.join(" → "))
        }
        Op::RemoveSceneLight { agent, scene, light } => format!("Remove {} from lighting scene {}", n(*light), scene_name(*agent, *scene)),
        Op::AddAnnouncement { announcement, .. } => format!("Add announcement “{}”", announcement.name),
        Op::ModifyAnnouncement { agent, id, .. } => format!("Change announcement {}", ann_name(*agent, *id)),
        Op::RemoveAnnouncement { agent, id } => format!("Remove announcement {}", ann_name(*agent, *id)),
        Op::AddWakeSleepRoom { room, .. } => format!("Set up Wake/Sleep in {}", n(*room)),
        Op::ModifyWakeSleepRoom { agent, id, .. } => format!("Change the Wake/Sleep defaults of {}", ws_room(*agent, *id)),
        Op::RemoveWakeSleepRoom { agent, id } => format!("Remove Wake/Sleep from {}", ws_room(*agent, *id)),
        Op::AddPushNotification { template, .. } => format!("Add push notification “{}”", template.name),
        Op::ModifyPushNotification { agent, id, .. } => format!("Change push notification {}", push_name(*agent, *id)),
        Op::RemovePushNotification { agent, id } => format!("Remove push notification {}", push_name(*agent, *id)),
        Op::AddEmailTemplate { template, .. } => format!("Add email notification “{}”", template.name),
        Op::ModifyEmailTemplate { agent, id, .. } => format!("Change email notification {}", email_name(*agent, *id)),
        Op::RemoveEmailTemplate { agent, id } => format!("Remove email notification {}", email_name(*agent, *id)),
        Op::AddTimer { timer, .. } => format!("Add timer “{}” ({})", timer.name.trim(), runs(timer)),
        Op::ModifyTimer { agent, id, timer } => {
            let (was, name) = (timer_name(*agent, *id), format!("“{}”", timer.name.trim()));
            let renamed = if was == name { String::new() } else { format!(" to {name}") };
            format!("Change timer {was}{renamed} ({})", runs(timer))
        }
        Op::RemoveTimer { agent, id } => format!("Remove timer {}", timer_name(*agent, *id)),
        Op::SetSceneSettings { agent, scene, settings } => {
            let toggle = settings.toggle.map_or("no toggle scene".to_string(), |t| format!("toggles to {}", scene_name(*agent, t)));
            format!(
                "Set lighting scene {}: {toggle}, active when {}, hold rates up {} ms down {} ms, keypad LEDs",
                scene_name(*agent, *scene),
                if settings.track { "any light matches" } else { "every light matches" },
                settings.hold_rate_up_ms,
                settings.hold_rate_down_ms
            )
        }
        Op::SetSceneMemberOptions { agent, scene, light, options: o } => format!(
            "Set {} in lighting scene {}: tracking {}",
            n(*light),
            scene_name(*agent, *scene),
            o.text()
        ),
        Op::AddMacro { name, .. } => format!("Add macro “{}”", name.trim()),
        Op::RemoveMacro { agent, id } => {
            let name = match data_ref(agents, *agent) {
                Some(AgentData::Macros { macros, .. }) => macros.iter().find(|m| m.id == *id).map(|m| format!("“{}”", m.name)),
                _ => None,
            };
            format!("Remove macro {} and its steps", name.unwrap_or_else(|| format!("#{id}")))
        }
        Op::SetMediaSessionVolume { upper_volume, .. } => format!("Set the Media Sessions upper volume threshold to {upper_volume}%"),
        Op::AddRoomGroup { name, rooms, .. } => format!("Add room group “{}”: {}", name.trim(), rooms.iter().map(|r| n(*r)).collect::<Vec<_>>().join(", ")),
        Op::ModifyRoomGroup { agent, id, name, rooms } => {
            format!("Change room group {} to “{}”: {}", group_name(*agent, *id), name.trim(), rooms.iter().map(|r| n(*r)).collect::<Vec<_>>().join(", "))
        }
        Op::RemoveRoomGroup { agent, id } => format!("Remove room group {}", group_name(*agent, *id)),
        Op::AddIntercomGroup { name, .. } => format!("Add intercom group “{}”", name.trim()),
        Op::RemoveIntercomGroup { agent, id } => {
            let name = match data_ref(agents, *agent) {
                Some(AgentData::Intercom(i)) => i.groups.iter().find(|g| g.id == *id).map(|g| format!("“{}”", g.name)),
                _ => None,
            };
            format!("Remove intercom group {}", name.unwrap_or_else(|| format!("#{id}")))
        }
        Op::SetIntercomGroupMembers { group, devices, .. } => {
            let who: Vec<String> = devices.iter().map(|d| if p.item(*d).is_some() { n(*d) } else { format!("#{d}") }).collect();
            format!("Set the members of intercom group “{}”: {}", group.trim(), if who.is_empty() { "none".into() } else { who.join(", ") })
        }
        Op::RenameIntercomGroup { agent, id, name } => {
            let was = match data_ref(agents, *agent) {
                Some(AgentData::Intercom(i)) => i.groups.iter().find(|g| g.id == *id).map(|g| format!("“{}”", g.name)),
                _ => None,
            };
            format!("Rename intercom group {} to “{}”", was.unwrap_or_else(|| format!("#{id}")), name.trim())
        }
        Op::SetIntercomRingType { group, ring_type, .. } => format!("Ring intercom group “{}” as {}", group.trim(), ring_type.label()),
        Op::SetIntercomTimeout { seconds, .. } => format!("Ring intercom calls for {seconds} s before they stop"),
        Op::IntercomSetting { change, .. } => format!("{} (untested)", change.describe()),
        Op::AddMediaScene { name, .. } => format!("Add media scene “{}”", name.trim()),
        Op::ModifyMediaScene { scene, .. } => {
            let rooms: Vec<String> = scene.rooms.iter().map(|r| n(r.room)).collect();
            format!("Set media scene “{}”: {}", scene.name.trim(), if rooms.is_empty() { "no rooms".into() } else { rooms.join(", ") })
        }
        Op::RemoveMediaScene { agent, id } => format!("Remove media scene {}", media_scene_name(agents, *agent, *id)),
        Op::SetMediaSceneOptions { agent, id, options: o } => format!(
            "Set media scene {}: {}, {}, starts at {}%",
            media_scene_name(agents, *agent, *id),
            if o.always_active { "always active" } else { "not always active" },
            if o.discrete_volume { "one volume for every room" } else { "each room's own volume" },
            o.initial_volume
        ),
        // Checked on the Virtual Director for the main user only.
        Op::SetAccess { user, change, .. } if user.trim() == crate::user_access::PRIMARY_USER => change.describe(user),
        Op::SetAccess { user, change, .. } => format!("{} (untested for users other than the main one)", change.describe(user)),
        Op::IdentityUser { change, .. } => format!("{} (untested)", change.describe()),
        Op::UiFavorites { change, .. } => change.describe(),
        Op::SetTouchScreenUi { device, setting } => format!("Have {} {} (untested, needs a touch screen)", n(*device), setting.describe()),
        _ => return None,
    })
}

fn media_scene_name(agents: &AgentState, agent: u32, id: u32) -> String {
    match data_ref(agents, agent) {
        Some(AgentData::MediaScenes { scenes }) => scenes.iter().find(|s| s.id == id).map(|s| format!("“{}”", s.name)),
        _ => None,
    }
    .unwrap_or_else(|| format!("#{id}"))
}

/// Apply to a copy of the project, refusing what Composer's editors refuse. `None` for ops
/// that aren't agent ops.
pub fn predict(op: &Op, p: &mut Project, agents: &mut AgentState) -> Option<Result<(), OpError>> {
    Some(match op {
        Op::AddLightingScene { .. }
        | Op::RenameLightingScene { .. }
        | Op::RemoveLightingScene { .. }
        | Op::SetSceneLight { .. }
        | Op::RemoveSceneLight { .. } => lighting(op, p, agents),
        Op::AddAnnouncement { .. } | Op::ModifyAnnouncement { .. } | Op::RemoveAnnouncement { .. } => announcements(op, p, agents),
        Op::AddWakeSleepRoom { .. } | Op::ModifyWakeSleepRoom { .. } | Op::RemoveWakeSleepRoom { .. } => wake_sleep(op, p, agents),
        Op::AddPushNotification { .. } | Op::ModifyPushNotification { .. } | Op::RemovePushNotification { .. } => push(op, p, agents),
        Op::AddEmailTemplate { .. } | Op::ModifyEmailTemplate { .. } | Op::RemoveEmailTemplate { .. } => email(op, p, agents),
        Op::AddTimer { .. } | Op::ModifyTimer { .. } | Op::RemoveTimer { .. } => timer(op, p, agents),
        Op::SetSceneSettings { .. } | Op::SetSceneMemberOptions { .. } => scene_options(op, p, agents),
        Op::AddMacro { .. } | Op::RemoveMacro { .. } => macros(op, p, agents),
        Op::SetMediaSessionVolume { agent, upper_volume } => media_sessions(p, agents, *agent, *upper_volume),
        Op::AddRoomGroup { .. } | Op::ModifyRoomGroup { .. } | Op::RemoveRoomGroup { .. } => room_groups(op, p, agents),
        Op::AddIntercomGroup { .. }
        | Op::RemoveIntercomGroup { .. }
        | Op::SetIntercomGroupMembers { .. }
        | Op::RenameIntercomGroup { .. }
        | Op::SetIntercomRingType { .. }
        | Op::SetIntercomTimeout { .. }
        | Op::IntercomSetting { .. } => intercom(op, p, agents),
        Op::AddMediaScene { .. } | Op::ModifyMediaScene { .. } | Op::RemoveMediaScene { .. } | Op::SetMediaSceneOptions { .. } => media_scenes(op, p, agents),
        Op::SetAccess { agent, user, change } => access(p, agents, *agent, user, change),
        Op::IdentityUser { agent, change } => expect_agent(p, *agent, AgentKind::Identity).and_then(|_| change.validate().map_err(bad)),
        Op::UiFavorites { agent, change } => ui_configuration(p, *agent).and_then(|_| change.validate().map_err(bad)),
        Op::SetTouchScreenUi { device, setting } => touch_screen(p, *device, setting),
        _ => return None,
    })
}

fn lighting(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let agent = match op {
        Op::AddLightingScene { agent, .. }
        | Op::RenameLightingScene { agent, .. }
        | Op::RemoveLightingScene { agent, .. }
        | Op::SetSceneLight { agent, .. }
        | Op::RemoveSceneLight { agent, .. } => *agent,
        _ => unreachable!(),
    };
    // Lights are checked against the project before its agent data is borrowed.
    if let Op::SetSceneLight { light, steps, .. } = op {
        expect_driver(p, *light, &agents::SCENE_LIGHT_DRIVERS, "a light, fan or blind that Advanced Lighting can use")?;
        if steps.is_empty() || steps.len() > MAX_STEPS {
            return Err(bad(format!("a light needs 1–{MAX_STEPS} steps in a scene (got {})", steps.len())));
        }
        for (i, s) in steps.iter().enumerate() {
            s.validate().map_err(|e| bad(format!("step {}: {e}", i + 1)))?;
        }
    }
    let AgentData::Lighting { scenes } = data_of(p, agents, agent, AgentKind::AdvancedLighting)? else { unreachable!() };
    let names = |scenes: &Vec<agents::LightingScene>| scenes.iter().map(|s| (s.id, s.name.clone())).collect::<Vec<_>>();
    let no_scene = |id: u32| bad(format!("Advanced Lighting has no scene #{id}"));
    let mut gone_events = vec![];
    match op {
        Op::AddLightingScene { name, .. } => {
            unique(name, names(scenes).into_iter(), None, "a lighting scene")?;
            let id = free_id(scenes.iter().map(|s| s.id), 0);
            scenes.push(agents::LightingScene { id, name: name.trim().into(), ..Default::default() });
        }
        Op::RenameLightingScene { scene, name, .. } => {
            unique(name, names(scenes).into_iter(), Some(*scene), "a lighting scene")?;
            scenes.iter_mut().find(|s| s.id == *scene).ok_or_else(|| no_scene(*scene))?.name = name.trim().into();
        }
        Op::RemoveLightingScene { scene, .. } => {
            let pos = scenes.iter().position(|s| s.id == *scene).ok_or_else(|| no_scene(*scene))?;
            scenes.remove(pos);
            // A toggle companion pointing at it no longer has one.
            for s in scenes.iter_mut().filter(|s| s.toggle_id == Some(*scene)) {
                s.toggle_id = None;
            }
            gone_events = vec![scene * 5, scene * 5 + 1, scene * 5 + 4];
        }
        Op::SetSceneLight { scene, light, steps, .. } => {
            let s = scenes.iter_mut().find(|s| s.id == *scene).ok_or_else(|| no_scene(*scene))?;
            match s.members.iter_mut().find(|m| m.device == *light) {
                Some(m) => m.steps = steps.clone(),
                None => s.members.push(agents::LightingMember { device: *light, steps: steps.clone(), ..Default::default() }),
            }
        }
        Op::RemoveSceneLight { scene, light, .. } => {
            let s = scenes.iter_mut().find(|s| s.id == *scene).ok_or_else(|| no_scene(*scene))?;
            let pos = s.members.iter().position(|m| m.device == *light).ok_or_else(|| bad(format!("#{light} isn't in scene “{}”", s.name)))?;
            s.members.remove(pos);
        }
        _ => unreachable!(),
    }
    drop_programming(p, agent, &gone_events);
    Ok(())
}

fn announcements(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let (agent, spec) = match op {
        Op::AddAnnouncement { agent, announcement, .. } | Op::ModifyAnnouncement { agent, announcement, .. } => (*agent, Some(announcement)),
        Op::RemoveAnnouncement { agent, .. } => (*agent, None),
        _ => unreachable!(),
    };
    if let Some(s) = spec {
        if !agents::DISPLAY_SECONDS.contains(&s.display_seconds) {
            return Err(bad(format!("an announcement stays on screen for one of {:?} seconds (got {})", agents::DISPLAY_SECONDS, s.display_seconds)));
        }
        if s.audio.as_deref().is_some_and(|a| a.trim().is_empty()) || s.image.as_deref().is_some_and(|a| a.trim().is_empty()) {
            return Err(bad("leave the sound or image out rather than empty"));
        }
        for r in &s.rooms {
            let it = p.item(r.id).ok_or(OpError::NoSuchItem(r.id))?;
            if it.kind != ItemKind::Room {
                return Err(bad(format!("announcements play in rooms; #{} “{}” isn't one", r.id, it.name)));
            }
        }
        for v in s.rooms.iter().chain(&s.touchscreen_audio) {
            if v.volume.is_some_and(|v| v > 100) {
                return Err(bad("a volume is 0–100"));
            }
        }
        let name = |id: u32| p.item(id).map(|i| i.name.clone()).ok_or(OpError::NoSuchItem(id));
        for id in &s.screens {
            if !is_navigator(p, *id) {
                return Err(bad(format!("#{id} “{}” can't show announcements: give a controller's or touchscreen's proxy (agent_view lists them)", name(*id)?)));
            }
        }
        for t in &s.touchscreen_audio {
            if !is_touchscreen(p, t.id) {
                return Err(bad(format!("#{} “{}” isn't a touchscreen's proxy (agent_view lists them)", t.id, name(t.id)?)));
            }
        }
    }
    let AgentData::Announcements { announcements } = data_of(p, agents, agent, AgentKind::Announcements)? else { unreachable!() };
    let names: Vec<(u32, String)> = announcements.iter().map(|a| (a.id, a.name.clone())).collect();
    let no_such = |id: u32| bad(format!("there is no announcement #{id}"));
    let mut gone = vec![];
    match op {
        Op::AddAnnouncement { announcement, xml, .. } => {
            unique(&announcement.name, names.into_iter(), None, "an announcement")?;
            if announcement.image.iter().chain(&announcement.audio).any(|v| v.contains(agents::MASK)) {
                return Err(bad(format!("a new announcement's image or sound can't contain “{}”; give the whole URL", agents::MASK)));
            }
            let id = free_id(announcements.iter().map(|a| a.id), 1);
            announcements.push(model_announcement(id, xml, announcement));
        }
        Op::ModifyAnnouncement { id, announcement, xml, .. } => {
            unique(&announcement.name, names.into_iter(), Some(*id), "an announcement")?;
            let a = announcements.iter_mut().find(|a| a.id == *id).ok_or_else(|| no_such(*id))?;
            *a = model_announcement(*id, xml, announcement);
        }
        Op::RemoveAnnouncement { id, .. } => {
            let pos = announcements.iter().position(|a| a.id == *id).ok_or_else(|| no_such(*id))?;
            announcements.remove(pos);
            gone = vec![*id, *id + agents::ANNOUNCEMENT_COMPLETE];
        }
        _ => unreachable!(),
    }
    drop_programming(p, agent, &gone);
    Ok(())
}

/// The announcement as the agent will store it: parsed back from the XML that is sent
/// (so masking and defaults match a re-read), or from the spec when unprepared.
fn model_announcement(id: u32, xml: &str, s: &agents::AnnouncementSpec) -> agents::Announcement {
    let sent = if xml.is_empty() { s.to_xml(id, None, |_| 0, |_| true) } else { xml.to_string() };
    let mut a = agents::parse_announcements(&format!("<announcements>{sent}</announcements>")).pop().expect("built announcement parses");
    a.id = id;
    a
}

fn wake_sleep(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let agent = match op {
        Op::AddWakeSleepRoom { agent, .. } | Op::ModifyWakeSleepRoom { agent, .. } | Op::RemoveWakeSleepRoom { agent, .. } => *agent,
        _ => unreachable!(),
    };
    match op {
        Op::AddWakeSleepRoom { room, .. } => {
            let it = p.item(*room).ok_or(OpError::NoSuchItem(*room))?;
            if it.kind != ItemKind::Room {
                return Err(bad(format!("Wake/Sleep is set up per room; #{room} “{}” isn't one", it.name)));
            }
        }
        Op::ModifyWakeSleepRoom { settings, .. } => {
            settings.validate().map_err(bad)?;
            if settings.lights.light != 0 {
                expect_driver(p, settings.lights.light, &["light.c4i", "light_v2.c4i", "outlet_light.c4i"], "a light")?;
            }
            if settings.blinds.blind != 0 {
                expect_driver(p, settings.blinds.blind, &["blind.c4i", "blindV2.c4i"], "a blind")?;
            }
            if settings.media.source != 0 {
                p.item(settings.media.source).ok_or(OpError::NoSuchItem(settings.media.source))?;
            }
        }
        _ => {}
    }
    let AgentData::WakeSleep { rooms } = data_of(p, agents, agent, AgentKind::WakeSleep)? else { unreachable!() };
    let no_such = |id: u32| bad(format!("Wake/Sleep has no room setup #{id}"));
    match op {
        Op::AddWakeSleepRoom { room, .. } => {
            if rooms.iter().any(|w| w.room == *room) {
                return Err(bad("that room already has Wake/Sleep"));
            }
            let id = free_id(rooms.iter().map(|w| w.id), 1);
            rooms.push(agents::WakeSleepScene { id, room: *room, settings: agents::WakeSleepSpec::default() });
        }
        Op::ModifyWakeSleepRoom { id, settings, .. } => {
            rooms.iter_mut().find(|w| w.id == *id).ok_or_else(|| no_such(*id))?.settings = settings.clone();
        }
        Op::RemoveWakeSleepRoom { id, .. } => {
            let pos = rooms.iter().position(|w| w.id == *id).ok_or_else(|| no_such(*id))?;
            rooms.remove(pos);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn push(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let (agent, spec) = match op {
        Op::AddPushNotification { agent, template } | Op::ModifyPushNotification { agent, template, .. } => (*agent, Some(template)),
        Op::RemovePushNotification { agent, .. } => (*agent, None),
        _ => unreachable!(),
    };
    for a in spec.iter().flat_map(|s| &s.attachments) {
        p.item(a.owner).ok_or(OpError::NoSuchItem(a.owner))?;
    }
    let AgentData::Push { templates, categories, severities } = data_of(p, agents, agent, AgentKind::PushNotification)? else { unreachable!() };
    if let Some(s) = spec {
        for (what, v, list) in [("category", s.category, &*categories), ("severity", s.severity, &*severities)] {
            if v != 0 && !list.is_empty() && !list.iter().any(|(i, _)| *i == v) {
                let have: Vec<String> = list.iter().map(|(i, n)| format!("{i} {n}")).collect();
                return Err(bad(format!("there is no {what} {v}; the agent has: {}", have.join(", "))));
            }
        }
    }
    let names: Vec<(u32, String)> = templates.iter().map(|t| (t.id, t.spec.name.clone())).collect();
    let no_such = |id: u32| bad(format!("there is no push notification #{id}"));
    match op {
        Op::AddPushNotification { template, .. } => {
            unique(&template.name, names.into_iter(), None, "a push notification")?;
            // The notification agents count up rather than reuse ids.
            let id = templates.iter().map(|t| t.id + 1).max().unwrap_or(1);
            templates.push(agents::NotificationTemplate { id, spec: trimmed_push(template) });
        }
        Op::ModifyPushNotification { id, template, .. } => {
            unique(&template.name, names.into_iter(), Some(*id), "a push notification")?;
            templates.iter_mut().find(|t| t.id == *id).ok_or_else(|| no_such(*id))?.spec = trimmed_push(template);
        }
        Op::RemovePushNotification { id, .. } => {
            let pos = templates.iter().position(|t| t.id == *id).ok_or_else(|| no_such(*id))?;
            templates.remove(pos);
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// Stored text comes back trimmed; predict the same.
fn trimmed_push(s: &agents::PushTemplateSpec) -> agents::PushTemplateSpec {
    agents::PushTemplateSpec { name: s.name.trim().into(), subject: s.subject.trim().into(), message: s.message.trim().into(), ..s.clone() }
}

fn email(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let (agent, spec) = match op {
        Op::AddEmailTemplate { agent, template } | Op::ModifyEmailTemplate { agent, template, .. } => (*agent, Some(template)),
        Op::RemoveEmailTemplate { agent, .. } => (*agent, None),
        _ => unreachable!(),
    };
    if let Some(s) = spec {
        if let Some(bad_addr) = s.to.split([',', ';']).map(str::trim).find(|a| !a.is_empty() && !a.contains('@')) {
            return Err(bad(format!("“{bad_addr}” isn't an email address")));
        }
    }
    let AgentData::Email { templates } = data_of(p, agents, agent, AgentKind::EmailNotification)? else { unreachable!() };
    let names: Vec<(u32, String)> = templates.iter().map(|t| (t.id, t.spec.name.clone())).collect();
    let no_such = |id: u32| bad(format!("there is no email notification #{id}"));
    let trimmed = |s: &agents::EmailTemplateSpec| agents::EmailTemplateSpec {
        name: s.name.trim().into(),
        to: s.to.trim().into(),
        subject: s.subject.trim().into(),
        body: s.body.trim().into(),
        timestamp: s.timestamp,
    };
    match op {
        Op::AddEmailTemplate { template, .. } => {
            unique(&template.name, names.into_iter(), None, "an email notification")?;
            let id = templates.iter().map(|t| t.id + 1).max().unwrap_or(1);
            templates.push(agents::EmailTemplate { id, spec: trimmed(template) });
        }
        Op::ModifyEmailTemplate { id, template, .. } => {
            unique(&template.name, names.into_iter(), Some(*id), "an email notification")?;
            templates.iter_mut().find(|t| t.id == *id).ok_or_else(|| no_such(*id))?.spec = trimmed(template);
        }
        Op::RemoveEmailTemplate { id, .. } => {
            let pos = templates.iter().position(|t| t.id == *id).ok_or_else(|| no_such(*id))?;
            templates.remove(pos);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn timer(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let (agent, spec) = match op {
        Op::AddTimer { agent, timer } | Op::ModifyTimer { agent, timer, .. } => (*agent, Some(timer)),
        Op::RemoveTimer { agent, .. } => (*agent, None),
        _ => unreachable!(),
    };
    if let Some(s) = spec {
        s.validate().map_err(bad)?;
    }
    let AgentData::Timers { timers } = data_of(p, agents, agent, AgentKind::Timer)? else { unreachable!() };
    let names: Vec<(u32, String)> = timers.iter().map(|t| (t.id, t.spec.name.clone())).collect();
    let no_such = |id: u32| bad(format!("there is no timer #{id}"));
    let trimmed = |s: &agents::TimerSpec| agents::TimerSpec { name: s.name.trim().into(), ..s.clone() };
    match op {
        Op::AddTimer { timer, .. } => {
            unique(&timer.name, names.into_iter(), None, "a timer")?;
            let id = free_id(timers.iter().map(|t| t.id), 1);
            timers.push(agents::Timer { id, spec: trimmed(timer), state: agents::TimerState::Stopped });
        }
        Op::ModifyTimer { id, timer, .. } => {
            unique(&timer.name, names.into_iter(), Some(*id), "a timer")?;
            timers.iter_mut().find(|t| t.id == *id).ok_or_else(|| no_such(*id))?.spec = trimmed(timer);
        }
        Op::RemoveTimer { id, .. } => {
            let pos = timers.iter().position(|t| t.id == *id).ok_or_else(|| no_such(*id))?;
            let uses = timer_uses(p, agent, *id);
            if !uses.is_empty() {
                return Err(bad(format!("“{}” is used in programming ({}); remove those lines first", timers[pos].spec.name, uses.join("; "))));
            }
            timers.remove(pos);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn scene_options(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let (agent, scene) = match op {
        Op::SetSceneSettings { agent, scene, settings } => {
            settings.validate().map_err(bad)?;
            (*agent, *scene)
        }
        Op::SetSceneMemberOptions { agent, scene, options, .. } => {
            options.validate().map_err(bad)?;
            (*agent, *scene)
        }
        _ => unreachable!(),
    };
    let AgentData::Lighting { scenes } = data_of(p, agents, agent, AgentKind::AdvancedLighting)? else { unreachable!() };
    if let Op::SetSceneSettings { settings: agents::SceneSettings { toggle: Some(t), .. }, .. } = op {
        if *t == scene || !scenes.iter().any(|s| s.id == *t) {
            return Err(bad(format!("a scene toggles to another scene Advanced Lighting has (got #{t})")));
        }
    }
    let s = scenes.iter_mut().find(|s| s.id == scene).ok_or_else(|| bad(format!("Advanced Lighting has no scene #{scene}")))?;
    match op {
        Op::SetSceneSettings { settings, .. } => settings.apply(s),
        Op::SetSceneMemberOptions { light, options, .. } => {
            let name = s.name.clone();
            let m = s.members.iter_mut().find(|m| m.device == *light).ok_or_else(|| bad(format!("#{light} isn't in scene “{name}”")))?;
            options.apply(m);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn macros(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let agent = match op {
        Op::AddMacro { agent, .. } | Op::RemoveMacro { agent, .. } => *agent,
        _ => unreachable!(),
    };
    let AgentData::Macros { macros, last_id } = data_of(p, agents, agent, AgentKind::Macros)? else { unreachable!() };
    let mut gone = vec![];
    match op {
        Op::AddMacro { name, .. } => {
            unique(name, macros.iter().map(|m| (m.id, m.name.clone())), None, "a macro")?;
            // The agent counts on from the last id it gave, so a removed macro's id isn't reused.
            let id = (*last_id).max(macros.iter().map(|m| m.id).max().unwrap_or(0)) + 1;
            *last_id = id;
            macros.push(agents::Macro { id, name: name.trim().into() });
        }
        Op::RemoveMacro { id, .. } => {
            let pos = macros.iter().position(|m| m.id == *id).ok_or_else(|| bad(format!("there is no macro #{id}")))?;
            macros.remove(pos);
            gone.push(*id);
        }
        _ => unreachable!(),
    }
    drop_programming(p, agent, &gone);
    Ok(())
}

fn media_sessions(p: &mut Project, agents: &mut AgentState, agent: u32, upper: u32) -> Result<(), OpError> {
    let AgentData::MediaSessions(m) = data_of(p, agents, agent, AgentKind::MediaSessions)? else { unreachable!() };
    let (lo, hi) = (m.upper_volume_min.unwrap_or(10), m.upper_volume_max.unwrap_or(100));
    if upper < lo || upper > hi {
        return Err(bad(format!("the upper volume threshold is {lo}–{hi}% (got {upper})")));
    }
    m.upper_volume = Some(upper);
    Ok(())
}

fn room_groups(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let agent = match op {
        Op::AddRoomGroup { agent, rooms, .. } | Op::ModifyRoomGroup { agent, rooms, .. } => {
            if rooms.is_empty() {
                return Err(bad("a room group needs at least one room"));
            }
            for r in rooms {
                let it = p.item(*r).ok_or(OpError::NoSuchItem(*r))?;
                if it.kind != ItemKind::Room {
                    return Err(bad(format!("#{r} “{}” isn't a room", it.name)));
                }
            }
            *agent
        }
        Op::RemoveRoomGroup { agent, .. } => *agent,
        _ => unreachable!(),
    };
    let AgentData::MediaSessions(m) = data_of(p, agents, agent, AgentKind::MediaSessions)? else { unreachable!() };
    let names: Vec<(u32, String)> = m.groups.iter().map(|g| (g.id, g.name.clone())).collect();
    let no_such = |id: u32| bad(format!("there is no room group #{id}"));
    // Each room once, in the order given.
    let sorted = |rooms: &[u32]| rooms.iter().fold(Vec::new(), |mut v: Vec<u32>, r| {
        if !v.contains(r) {
            v.push(*r);
        }
        v
    });
    match op {
        Op::AddRoomGroup { name, rooms, .. } => {
            unique(name, names.into_iter(), None, "a room group")?;
            let id = m.groups.iter().map(|g| g.id).max().map_or(1, |x| x + 1);
            m.groups.push(agents::MediaGroup { id, name: name.trim().into(), rooms: sorted(rooms) });
        }
        Op::ModifyRoomGroup { id, name, rooms, .. } => {
            unique(name, names.into_iter(), Some(*id), "a room group")?;
            let g = m.groups.iter_mut().find(|g| g.id == *id).ok_or_else(|| no_such(*id))?;
            g.name = name.trim().into();
            g.rooms = sorted(rooms);
        }
        Op::RemoveRoomGroup { id, .. } => {
            let pos = m.groups.iter().position(|g| g.id == *id).ok_or_else(|| no_such(*id))?;
            m.groups.remove(pos);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn intercom(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    use crate::intercom::{TIMEOUT_MAX, TIMEOUT_MIN, group_name_problem};
    let agent = match op {
        Op::AddIntercomGroup { agent, .. }
        | Op::RemoveIntercomGroup { agent, .. }
        | Op::SetIntercomGroupMembers { agent, .. }
        | Op::RenameIntercomGroup { agent, .. }
        | Op::SetIntercomRingType { agent, .. }
        | Op::SetIntercomTimeout { agent, .. }
        | Op::IntercomSetting { agent, .. } => *agent,
        _ => unreachable!(),
    };
    let AgentData::Intercom(i) = data_of(p, agents, agent, AgentKind::Communication)? else { unreachable!() };
    let named = |groups: &[agents::IntercomGroup], name: &str| groups.iter().position(|g| g.name.trim().eq_ignore_ascii_case(name.trim()));
    let no_group = |name: &str| bad(format!("there is no intercom group named “{}” (other than All)", name.trim()));
    match op {
        Op::AddIntercomGroup { name, .. } => {
            if let Some(why) = group_name_problem(name) {
                return Err(bad(why));
            }
            unique(name, i.groups.iter().map(|g| (g.id, g.name.clone())), None, "an intercom group")?;
            let id = i.next_group_id.unwrap_or_else(|| i.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1);
            i.next_group_id = Some(id + 1);
            i.groups.push(agents::IntercomGroup { id, name: name.trim().into(), ring_type: None, members: Some(vec![]) });
        }
        Op::RemoveIntercomGroup { id, .. } => {
            let pos = i.groups.iter().position(|g| g.id == *id).ok_or_else(|| bad(format!("there is no intercom group #{id}")))?;
            i.groups.remove(pos);
        }
        Op::SetIntercomGroupMembers { group, devices, .. } => {
            let pos = named(&i.groups, group).ok_or_else(|| no_group(group))?;
            let mut seen = std::collections::BTreeSet::new();
            if let Some(d) = devices.iter().find(|d| !seen.insert(**d)) {
                return Err(bad(format!("#{d} is in the list twice")));
            }
            i.groups[pos].members = Some(devices.clone());
        }
        Op::RenameIntercomGroup { id, name, .. } => {
            if let Some(why) = group_name_problem(name) {
                return Err(bad(why));
            }
            unique(name, i.groups.iter().map(|g| (g.id, g.name.clone())), Some(*id), "an intercom group")?;
            // The agent makes a new group for an id it doesn't have (seen on the Virtual
            // Director), so only a listed id goes out.
            let g = i.groups.iter_mut().find(|g| g.id == *id).ok_or_else(|| bad(format!("there is no intercom group #{id} (All can't be renamed)")))?;
            g.name = name.trim().into();
        }
        Op::SetIntercomRingType { group, ring_type, .. } => {
            let pos = named(&i.groups, group).ok_or_else(|| no_group(group))?;
            i.groups[pos].ring_type = Some(*ring_type);
        }
        Op::SetIntercomTimeout { seconds, .. } => {
            if !(TIMEOUT_MIN..=TIMEOUT_MAX).contains(seconds) {
                return Err(bad(format!("the answer timeout is {TIMEOUT_MIN}–{TIMEOUT_MAX} s (got {seconds})")));
            }
        }
        Op::IntercomSetting { change, .. } => change.validate().map_err(bad)?,
        _ => unreachable!(),
    }
    Ok(())
}

fn expect_agent(p: &Project, agent: u32, want: AgentKind) -> Result<(), OpError> {
    let it = p.item(agent).ok_or(OpError::NoSuchItem(agent))?;
    if it.driver.as_deref().and_then(AgentKind::from_driver) != Some(want) {
        return Err(OpError::WrongAgent { id: agent, name: it.name.clone(), want: want.title() });
    }
    Ok(())
}

/// `agent` is the UI Configuration agent (not one `AgentKind` models: it has no editor here).
fn ui_configuration(p: &Project, agent: u32) -> Result<(), OpError> {
    let it = p.item(agent).ok_or(OpError::NoSuchItem(agent))?;
    if !it.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(crate::user_access::UI_CONFIGURATION_DRIVER)) {
        return Err(OpError::WrongAgent { id: agent, name: it.name.clone(), want: "UI Configuration" });
    }
    Ok(())
}

fn media_scenes(op: &Op, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
    let agent = match op {
        Op::AddMediaScene { agent, .. } | Op::ModifyMediaScene { agent, .. } | Op::RemoveMediaScene { agent, .. } | Op::SetMediaSceneOptions { agent, .. } => *agent,
        _ => unreachable!(),
    };
    if let Op::ModifyMediaScene { scene, .. } = op {
        scene.validate().map_err(bad)?;
        for r in &scene.rooms {
            let it = p.item(r.room).ok_or(OpError::NoSuchItem(r.room))?;
            if it.kind != ItemKind::Room {
                return Err(bad(format!("#{} “{}” isn't a room", r.room, it.name)));
            }
        }
    }
    let AgentData::MediaScenes { scenes } = data_of(p, agents, agent, AgentKind::MediaScenes)? else { unreachable!() };
    let no_such = |id: u32| bad(format!("there is no media scene #{id}"));
    match op {
        Op::AddMediaScene { name, .. } => {
            unique(name, scenes.iter().map(|s| (s.id, s.name.clone())), None, "a media scene")?;
            let id = scenes.iter().map(|s| s.id).max().unwrap_or(0) + 1;
            scenes.push(agents::MediaScene { id, name: name.trim().into(), always_active: false, discrete_volume: false, initial_volume: 0, rooms: vec![] });
        }
        Op::ModifyMediaScene { id, scene, .. } => {
            unique(&scene.name, scenes.iter().map(|s| (s.id, s.name.clone())), Some(*id), "a media scene")?;
            let s = scenes.iter_mut().find(|s| s.id == *id).ok_or_else(|| no_such(*id))?;
            s.name = scene.name.trim().into();
            s.rooms = scene.rooms.clone();
        }
        Op::RemoveMediaScene { id, .. } => {
            let pos = scenes.iter().position(|s| s.id == *id).ok_or_else(|| no_such(*id))?;
            scenes.remove(pos);
        }
        Op::SetMediaSceneOptions { id, options: o, .. } => {
            if o.initial_volume > 100 {
                return Err(bad(format!("a scene's volume is 0–100 (got {})", o.initial_volume)));
            }
            let s = scenes.iter_mut().find(|s| s.id == *id).ok_or_else(|| no_such(*id))?;
            s.always_active = o.always_active;
            s.discrete_volume = o.discrete_volume;
            s.initial_volume = o.initial_volume as i64;
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// The Access agent's stored settings are the main user's; another user's change is checked
/// but leaves them as they are.
fn access(p: &mut Project, agents: &mut AgentState, agent: u32, user: &str, change: &crate::user_access::AccessChange) -> Result<(), OpError> {
    use crate::user_access::{AccessChange, PRIMARY_USER};
    change.validate().map_err(bad)?;
    if user.trim().is_empty() {
        return Err(bad("say whose access settings these are (primaryuser for the main user)"));
    }
    let AgentData::Access(a) = data_of(p, agents, agent, AgentKind::Access)? else { unreachable!() };
    if user.trim() != PRIMARY_USER {
        return Ok(());
    }
    match change {
        AccessChange::Active { on } => a.active = *on,
        AccessChange::HideDigits { on } => a.hide_digits = *on,
        AccessChange::Code { .. } => a.code_set = true,
        AccessChange::LockTimeout { value } => a.lock_timeout = Some(*value as i64),
        AccessChange::Feature { feature, mode } => {
            let f = feature.trim().to_ascii_lowercase();
            match a.features.iter_mut().find(|(n, _)| *n == f) {
                Some(x) => x.1 = mode.wire().into(),
                None => a.features.push((f, mode.wire().into())),
            }
        }
    }
    Ok(())
}

/// A touch screen's UI settings go to its navigator, or a controller's on-screen one.
fn touch_screen(p: &Project, device: u32, setting: &crate::user_access::TouchScreenSetting) -> Result<(), OpError> {
    let it = p.item(device).ok_or(OpError::NoSuchItem(device))?;
    if driver_of(p, device) != "uidevice.c4i" {
        let hint = p.items.values().find(|c| c.parent == Some(device) && driver_of(p, c.id) == "uidevice.c4i").map(|c| format!("; use its navigator #{} “{}”", c.id, c.name)).unwrap_or_default();
        return Err(bad(format!("#{device} “{}” isn't a navigator (uidevice.c4i){hint}", it.name)));
    }
    setting.validate().map_err(bad)
}

/// A line sent to the Timer agent names a timer it has: a new timer can take a removed one's id,
/// and a line left naming that id would then run the wrong one.
pub(crate) fn check_timer_line(agents: &AgentState, target: u32, params: &[crate::CodeParam]) -> Result<(), OpError> {
    let Some(AgentData::Timers { timers }) = data_ref(agents, target) else { return Ok(()) };
    match params.iter().find(|p| p.name.eq_ignore_ascii_case("id")) {
        Some(p) if !timers.iter().any(|t| t.id.to_string() == p.value.trim()) => Err(bad(format!("there is no timer #{}", p.value.trim()))),
        _ => Ok(()),
    }
}

/// Where programming uses a timer: lines under its own events, and lines elsewhere that start,
/// stop or test it (sent to the agent with the timer's id as `id`).
fn timer_uses(p: &Project, agent: u32, timer: u32) -> Vec<String> {
    fn names_it(lines: &[c4_project::CodeItem], agent: u32, timer: u32) -> bool {
        lines.iter().any(|l| {
            (l.device == agent && line_id(&l.cmdcond) == Some(timer)) || names_it(&l.expression, agent, timer) || names_it(&l.children, agent, timer)
        })
    }
    let own: Vec<u32> = agents::TimerEvent::ALL.iter().map(|e| e.id(timer)).collect();
    p.programming
        .iter()
        .filter_map(|(k, code)| {
            let (d, e) = k.split_once(':')?;
            let (d, e): (u32, u32) = (d.parse().ok()?, e.parse().ok()?);
            let under = d == agent && own.contains(&e) && !code.is_empty();
            (under || names_it(code, agent, timer)).then(|| crate::event_label(p, d, e))
        })
        .collect()
}

/// The `id` param of a line's command or condition.
fn line_id(cmdcond: &str) -> Option<u32> {
    let doc = roxmltree::Document::parse(cmdcond).ok()?;
    let param = doc.descendants().find(|n| n.has_tag_name("param") && c4_soap::xml::child_text(*n, "name").is_some_and(|t| t.trim().eq_ignore_ascii_case("id")))?;
    let value = param.children().find(|n| n.has_tag_name("value"))?;
    value.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).find_map(|t| t.trim().parse().ok())
}

/// What the agent is sent, or `None` for ops that aren't agent ops.
pub fn calls(op: &Op) -> Option<Vec<Call>> {
    let int = |v: u32| v.to_string();
    Some(match op {
        Op::AddLightingScene { agent, name } => vec![send(*agent, "NEW_SCENE", &[("name", "STRING", name.trim())])],
        Op::RenameLightingScene { agent, scene, name } => {
            vec![send(*agent, "EDIT_SCENE", &[("SCENE_ID", "INTEGER", &int(*scene)), ("RENAME", "STRING", name.trim())])]
        }
        Op::RemoveLightingScene { agent, scene } => vec![send(*agent, "DELETE_SCENE", &[("SCENE_ID", "INTEGER", &int(*scene))])],
        Op::SetSceneLight { agent, scene, light, steps, now } => scene_light_calls(*agent, *scene, *light, steps, *now),
        Op::RemoveSceneLight { agent, scene, light } => {
            vec![send(*agent, "DELETE_MEMBER", &[("SCENE_ID", "INTEGER", &int(*scene)), ("MEMBER_ID", "INTEGER", &int(*light))])]
        }
        Op::AddAnnouncement { agent, announcement, xml } => {
            let x = if xml.is_empty() { announcement.to_xml(0, None, |_| 0, |_| true) } else { xml.clone() };
            vec![send(*agent, "add_announcement", &[("announcement", "XML", &x)])]
        }
        Op::ModifyAnnouncement { agent, id, announcement, xml } => {
            let x = if xml.is_empty() { announcement.to_xml(*id, None, |_| 0, |_| true) } else { xml.clone() };
            vec![send(*agent, "modify_announcement", &[("announcement", "XML", &x)])]
        }
        Op::RemoveAnnouncement { agent, id } => vec![send(*agent, "remove_announcement", &[("id", "INTEGER", &int(*id))])],
        Op::AddWakeSleepRoom { agent, room } => {
            vec![send(*agent, "ADD_WAKEUPGOODNIGHTSCENE", &[("scene", "STRING", &agents::WakeSleepSpec::default().to_xml(0, *room, false))])]
        }
        Op::ModifyWakeSleepRoom { agent, id, settings, room } => {
            vec![send(*agent, "MODIFY_WAKEUPGOODNIGHTSCENE", &[("scene", "STRING", &settings.to_xml(*id, *room, true))])]
        }
        Op::RemoveWakeSleepRoom { agent, id } => vec![send(*agent, "DELETE_WAKEUPGOODNIGHTSCENE", &[("sceneid", "INTEGER", &int(*id))])],
        Op::AddPushNotification { agent, template } => {
            vec![send(*agent, "ADD_TEMPLATE", &[("TEMPLATE_XML", "XML", &trimmed_push(template).to_xml(0))])]
        }
        Op::ModifyPushNotification { agent, id, template } => {
            vec![send(*agent, "MODIFY_TEMPLATE", &[("TEMPLATE_XML", "XML", &trimmed_push(template).to_xml(*id))])]
        }
        Op::RemovePushNotification { agent, id } | Op::RemoveEmailTemplate { agent, id } => {
            vec![send(*agent, "DELETE_TEMPLATE", &[("TEMPLATE_ID", "INT", &int(*id))])]
        }
        Op::AddEmailTemplate { agent, template } => vec![send(*agent, "ADD_TEMPLATE", &[("TEMPLATE_XML", "XML", &template.to_xml(0))])],
        Op::ModifyEmailTemplate { agent, id, template } => vec![send(
            *agent,
            "MODIFY_TEMPLATE",
            &[("TEMPLATE_ID", "INT", &int(*id)), ("TEMPLATE_XML", "XML", &template.to_xml(*id))],
        )],
        Op::AddTimer { agent, timer } => vec![send(*agent, "AddTimer", &timer_params(timer, &int(timer.interval_ms)))],
        Op::ModifyTimer { agent, id, timer } => {
            let (id, ms) = (int(*id), int(timer.interval_ms));
            let mut ps = vec![("id", "INTEGER", id.as_str())];
            ps.extend(timer_params(timer, &ms));
            vec![send(*agent, "ModifyTimer", &ps)]
        }
        Op::RemoveTimer { agent, id } => vec![send(*agent, "DeleteTimer", &[("id", "INTEGER", &int(*id))])],
        // As the 3.3.3 Virtual Director takes them: EDIT_SCENE one property at a time, LEDs by
        // button (0 top, 1 bottom, 2 toggle), 65535 for no toggle scene.
        Op::SetSceneSettings { agent, scene, settings: st } => {
            let sid = int(*scene);
            let edit = |props: &[(&str, &str)]| {
                let mut ps = vec![("SCENE_ID", "INTEGER", sid.as_str())];
                ps.extend(props.iter().map(|(k, v)| (*k, "STRING", *v)));
                send(*agent, "EDIT_SCENE", &ps)
            };
            let toggle = st.toggle.map_or(agents::NO_SCENE.to_string(), int);
            let l = &st.leds;
            let mut out = vec![
                edit(&[("TOGGLE_ID", &toggle)]),
                edit(&[("TRACK_MODE", if st.track { "1" } else { "0" })]),
                edit(&[("HOLD_RATE_UP", &int(st.hold_rate_up_ms))]),
                edit(&[("HOLD_RATE_DOWN", &int(st.hold_rate_down_ms))]),
            ];
            for (button, on, off) in [
                (agents::LED_TOP, &l.top_active, &l.top_inactive),
                (agents::LED_BOTTOM, &l.bottom_active, &l.bottom_inactive),
                (agents::LED_TOGGLE, &l.toggle_active, &l.toggle_inactive),
            ] {
                let b = int(button);
                out.push(edit(&[("BUTTON_ID", &b), ("ACTIVE_COLOR", &on.to_ascii_lowercase())]));
                out.push(edit(&[("BUTTON_ID", &b), ("INACTIVE_COLOR", &off.to_ascii_lowercase())]));
            }
            out
        }
        Op::SetSceneMemberOptions { agent, scene, light, options: o } => {
            let (sid, lid) = (int(*scene), int(*light));
            let tf = |b: bool| if b { "True" } else { "False" };
            let mut fields = vec![
                ("flash", tf(o.flash).to_string()),
                ("ignore_ramp", tf(o.ignore_ramp).to_string()),
                ("track_level_tracking", int(o.level_tracking)),
                ("track_level", int(o.track_level)),
                ("track_color_tracking", int(o.color_tracking)),
            ];
            // A specific colour is tracked against x/y in its mode (0 colour, 1 white).
            if let (1, Some(c)) = (o.color_tracking, o.track_color) {
                let (x, y, mode) = c.to_xy();
                fields.extend([("track_color_mode", mode.to_string()), ("track_color_x", agents::coord(x)), ("track_color_y", agents::coord(y))]);
            }
            fields
                .iter()
                .map(|(k, v)| send(*agent, "EDIT_MEMBER", &[("SCENE_ID", "INTEGER", &sid), ("MEMBER_ID", "INTEGER", &lid), (*k, "STRING", v.as_str())]))
                .collect()
        }
        Op::AddMacro { agent, name } => vec![send(*agent, "ADD_MACRO", &[("name", "STRING", name.trim())])],
        Op::RemoveMacro { agent, id } => vec![send(*agent, "DELETE_MACRO", &[("id", "INTEGER", &int(*id))])],
        Op::SetMediaSessionVolume { agent, upper_volume } => {
            vec![send(*agent, "SET_UPPER_VOLUME_THRESHOLD", &[("upper_volume_threshold", "INTEGER", &int(*upper_volume))])]
        }
        // Room groups and intercom groups as the 3.3.3 Virtual Director took them.
        Op::AddRoomGroup { agent, name, rooms } => {
            vec![send(*agent, "CREATE_GROUP", &[("name", "STRING", name.trim()), ("rooms", "STRING", &agents::rooms_param(rooms))])]
        }
        Op::ModifyRoomGroup { agent, id, name, rooms } => vec![send(
            *agent,
            "MODIFY_GROUP",
            &[("group_id", "INTEGER", &int(*id)), ("name", "STRING", name.trim()), ("rooms", "STRING", &agents::rooms_param(rooms))],
        )],
        Op::RemoveRoomGroup { agent, id } => vec![send(*agent, "DELETE_GROUP", &[("group_id", "INTEGER", &int(*id))])],
        Op::AddIntercomGroup { agent, name } => vec![send(*agent, "CREATE_GROUP", &[("name", "STRING", name.trim())])],
        Op::RemoveIntercomGroup { agent, id } => vec![send(*agent, "DELETE_GROUP", &[("groupId", "INTEGER", &int(*id))])],
        // Members by group name, ids only: the agent fills in the rest from its own records.
        Op::SetIntercomGroupMembers { agent, group, devices } => {
            vec![send(*agent, "SET_GROUP_DEVICES", &[("name", "STRING", group.trim()), ("xml", "XML", &crate::intercom::members_xml(devices))])]
        }
        Op::RenameIntercomGroup { agent, id, name } => vec![send(*agent, "RENAME_GROUP", &[("groupId", "INT", &int(*id)), ("name", "STRING", name.trim())])],
        Op::SetIntercomRingType { agent, group, ring_type } => {
            vec![send(*agent, "SET_GROUP_RING_TYPE", &[("name", "STRING", group.trim()), ("ringType", "STRING", ring_type.wire())])]
        }
        Op::SetIntercomTimeout { agent, seconds, .. } => vec![send(*agent, "SET_TIMEOUT", &[("timeout", "INT", &int(*seconds))])],
        Op::IntercomSetting { agent, change } => send_all(*agent, change.commands()),
        Op::AddMediaScene { agent, name } => {
            let x = format!("<scene><name>{}</name></scene>", c4_soap::xml::escape(name.trim()));
            vec![send(*agent, "ADD_SCENE", &[("SCENE_XML", "XML", &x)])]
        }
        Op::ModifyMediaScene { agent, id, scene } => {
            vec![send(*agent, "MODIFY_SCENE", &[("SCENE_ID", "INT", &int(*id)), ("SCENE_XML", "XML", &scene.to_xml(*id))])]
        }
        Op::RemoveMediaScene { agent, id } => vec![send(*agent, "DELETE_SCENE", &[("SCENE_ID", "INT", &int(*id))])],
        Op::SetMediaSceneOptions { agent, id, options: o } => {
            let (sid, tf) = (int(*id), |b: bool| if b { "True" } else { "False" });
            vec![
                send(*agent, "SET_SCENE_ALWAYS_ACTIVE", &[("ALWAYS_ACTIVE", "BOOLEAN", tf(o.always_active)), ("SCENE_ID", "INT", &sid)]),
                send(*agent, "SET_SCENE_DISCRETE", &[("SCENE_ID", "INT", &sid), ("DISCRETE_VALUE", "BOOLEAN", tf(o.discrete_volume))]),
                send(*agent, "SET_INITIAL_VOLUME", &[("SCENE_ID", "INT", &sid), ("INITIAL_SCENE_VOLUME", "INT", &int(o.initial_volume))]),
            ]
        }
        Op::SetAccess { agent, user, change } => send_all(*agent, change.commands(user.trim())),
        Op::IdentityUser { agent, change } => send_all(*agent, change.commands()),
        Op::UiFavorites { agent, change } => send_all(*agent, vec![change.command()]),
        Op::SetTouchScreenUi { device, setting } => send_all(*device, vec![setting.command()]),
        _ => return None,
    })
}

/// Agent or device commands built elsewhere, each as one `SendToDevice`.
fn send_all(device: u32, commands: Vec<crate::intercom::Command>) -> Vec<Call> {
    commands
        .iter()
        .map(|c| {
            let ps: Vec<(&str, &str, &str)> = c.params.iter().map(|(n, t, v)| (*n, *t, v.as_str())).collect();
            send(device, c.name, &ps)
        })
        .collect()
}

fn timer_params<'a>(t: &'a agents::TimerSpec, ms: &'a str) -> [(&'static str, &'static str, &'a str); 3] {
    [("repeating", "INTEGER", if t.repeating { "1" } else { "0" }), ("timeval", "INTEGER", ms), ("name", "STRING", t.name.trim())]
}

/// Composer's scene editor, one property at a time: add the light if it isn't in the
/// scene (which gives it one step), add or delete steps to match, then set every step.
fn scene_light_calls(agent: u32, scene: u32, light: u32, steps: &[LightStep], now: MemberNow) -> Vec<Call> {
    let (sid, lid) = (scene.to_string(), light.to_string());
    let mut out = Vec::new();
    let have = match now {
        MemberNow::Unknown => steps.len(),
        MemberNow::Absent => {
            out.push(send(agent, "ADD_MEMBERS", &[("SCENE_ID", "INTEGER", &sid), ("members", "STRING", &format!("<MEMBER_ID>{light}</MEMBER_ID>"))]));
            1
        }
        MemberNow::Steps(n) => n,
    };
    for _ in have..steps.len() {
        out.push(send(agent, "ADD_ELEMENT", &[("SCENE_ID", "INTEGER", &sid), ("MEMBER_ID", "INTEGER", &lid)]));
    }
    for i in (steps.len()..have).rev() {
        out.push(send(agent, "DELETE_ELEMENT", &[("SCENE_ID", "INTEGER", &sid), ("MEMBER_ID", "INTEGER", &lid), ("ELEMENT_ID", "INTEGER", &i.to_string())]));
    }
    let tf = |b: bool| if b { "True" } else { "False" };
    for (i, s) in steps.iter().enumerate() {
        let eid = i.to_string();
        let edit = |props: &[(&str, &str)]| {
            let mut ps = vec![("SCENE_ID", "INTEGER", sid.as_str()), ("MEMBER_ID", "INTEGER", lid.as_str()), ("ELEMENT_ID", "INTEGER", eid.as_str())];
            ps.extend(props.iter().map(|(k, v)| (*k, "STRING", *v)));
            send(agent, "EDIT_ELEMENT", &ps)
        };
        out.push(edit(&[("delay", &s.delay_ms.to_string())]));
        out.push(edit(&[("level_enabled", tf(s.level.is_some()))]));
        if let Some(l) = s.level {
            out.push(edit(&[("level", &l.to_string())]));
        }
        // The agent sets the colour's rate along with the level's; the colour's own is set too
        // for a step that only changes colour.
        out.push(edit(&[("level_rate", &s.rate_ms.to_string())]));
        out.push(edit(&[("color_enabled", tf(s.color.is_some()))]));
        if let Some(c) = s.color {
            let (x, y, mode) = c.to_xy();
            out.push(edit(&[("color_mode", &mode.to_string())]));
            out.push(edit(&[("color_x", &agents::coord(x)), ("color_y", &agents::coord(y))]));
            out.push(edit(&[("color_rate", &s.rate_ms.to_string())]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{LightColor, LightStep};
    use crate::diff::{Change, DiffOptions, diff};
    use c4_project::{Item, Names};

    fn project() -> Project {
        let mut p = Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap();
        let mut add = |id: u32, name: &str, kind: ItemKind, parent: Option<u32>, driver: &str| {
            p.items.insert(id, Item { id, name: name.into(), kind, parent, children: vec![], driver: Some(driver.into()), properties: Default::default() });
            if let Some(pp) = parent.and_then(|x| p.items.get_mut(&x)) {
                pp.children.push(id);
            }
        };
        add(3, "Advanced Lighting", ItemKind::Agent, None, "control4_agent_adv_lighting.c4i");
        add(4, "Announcements", ItemKind::Agent, None, "control4_agent_announcements.c4i");
        add(5, "Wake/Sleep", ItemKind::Agent, None, "control4_agent_wakeup_goodnight.c4i");
        add(6, "Push Notification", ItemKind::Agent, None, "control4_agent_notification.c4i");
        add(7, "Email Notification", ItemKind::Agent, None, "control4_agent_emailnotification.c4i");
        add(8, "Timer Agent", ItemKind::Agent, None, "control4_agent_timer.c4i");
        add(900, "Lamp", ItemKind::Proxy, Some(11), "light_v2.c4i");
        add(902, "T3 Touch Screen", ItemKind::Device, Some(11), "uidevice_glassedge7.c4i");
        add(901, "Kitchen Touchscreen", ItemKind::Proxy, Some(902), "uidevice.c4i");
        p
    }

    fn apply(p: &mut Project, ag: &mut AgentState, mut op: Op) -> Result<(), OpError> {
        prepare(&mut op, p, ag);
        op.predict(p, ag)
    }

    fn step(level: u32, kelvin: Option<u32>) -> LightStep {
        LightStep { delay_ms: 0, level: Some(level), rate_ms: 2000, color: kelvin.map(|kelvin| LightColor::Temperature { kelvin }) }
    }

    #[test]
    fn lighting_scenes_are_made_lit_and_removed() {
        let before = project();
        let mut p = before.clone();
        let mut ag = AgentState::default();
        apply(&mut p, &mut ag, Op::AddLightingScene { agent: 3, name: "Evening".into() }).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddLightingScene { agent: 3, name: "evening".into() }).is_err(), "names are unique");
        let mut set = Op::SetSceneLight { agent: 3, scene: 0, light: 900, steps: vec![step(40, Some(2700))], now: MemberNow::Unknown };
        prepare(&mut set, &p, &ag);
        // Not in the scene yet: added (one step), then set.
        let calls: Vec<String> = set.calls(None).iter().map(|c| c.encode(false)).collect();
        assert!(calls[0].contains("ADD_MEMBERS") && calls.iter().any(|c| c.contains("level&lt;/name") || c.contains("<name>level</name>")), "{calls:?}");
        set.predict(&mut p, &mut ag).unwrap();
        let d = diff(&before, &p, &AgentState::default(), &ag, &Names::default(), DiffOptions::default());
        let [Change::AgentRecordAdded { what, name, details, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        assert_eq!((what.as_str(), name.as_str()), ("lighting scene", "Evening"));
        assert_eq!(details[0], ("Lamp (Kitchen)".to_string(), "40%, 2700 K over 2 s".to_string()));

        // Two steps where it had one: one ADD_ELEMENT.
        let mut two = Op::SetSceneLight { agent: 3, scene: 0, light: 900, steps: vec![step(40, None), step(0, None)], now: MemberNow::Unknown };
        prepare(&mut two, &p, &ag);
        assert_eq!(two.calls(None).iter().filter(|c| c.encode(false).contains("ADD_ELEMENT")).count(), 1);
        // Only lights.
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::SetSceneLight { agent: 3, scene: 0, light: 901, steps: vec![step(1, None)], now: MemberNow::Unknown }).is_err());
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::SetSceneLight { agent: 3, scene: 0, light: 900, steps: vec![step(101, None)], now: MemberNow::Unknown }).is_err());

        let lit = p.clone();
        let lit_ag = ag.clone();
        apply(&mut p, &mut ag, Op::RemoveSceneLight { agent: 3, scene: 0, light: 900 }).unwrap();
        let d = diff(&lit, &p, &lit_ag, &ag, &Names::default(), DiffOptions::default());
        let [Change::AgentRecordChanged { field, to, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        assert_eq!((field.as_str(), to.as_str()), ("Lamp (Kitchen)", "none"));
        apply(&mut p, &mut ag, Op::RemoveLightingScene { agent: 3, scene: 0 }).unwrap();
        assert!(matches!(apply(&mut p, &mut ag, Op::RemoveLightingScene { agent: 4, scene: 0 }), Err(OpError::WrongAgent { .. })));
    }

    #[test]
    fn scene_settings_member_options_and_macros() {
        let mut p = project();
        let mut ag = AgentState::default();
        apply(&mut p, &mut ag, Op::AddLightingScene { agent: 3, name: "Evening".into() }).unwrap();
        apply(&mut p, &mut ag, Op::AddLightingScene { agent: 3, name: "Evening (Toggle)".into() }).unwrap();
        apply(&mut p, &mut ag, Op::SetSceneLight { agent: 3, scene: 0, light: 900, steps: vec![step(40, None)], now: MemberNow::Unknown }).unwrap();

        let mut st = agents::SceneSettings { toggle: Some(1), track: true, hold_rate_up_ms: 4000, hold_rate_down_ms: 3000, leds: agents::SceneSettings::default_leds() };
        st.leds.top_active = "FF8800".into();
        let set = Op::SetSceneSettings { agent: 3, scene: 0, settings: st.clone() };
        let calls: Vec<String> = set.calls(None).iter().map(|c| c.encode(false)).collect();
        assert!(calls.iter().all(|c| c.contains("EDIT_SCENE")) && calls.len() == 10, "{calls:?}");
        assert!(calls.iter().any(|c| c.contains("ACTIVE_COLOR") && c.contains("ff8800")), "{calls:?}");
        apply(&mut p, &mut ag, set).unwrap();
        let Some(AgentData::Lighting { scenes }) = ag.agent_data.get(&3) else { panic!() };
        assert_eq!(agents::SceneSettings::of(&scenes[0]).leds.top_active, "ff8800");
        assert_eq!((scenes[0].toggle_id, scenes[0].hold_rate_up_ms), (Some(1), Some(4000)));
        let toggle_self = Op::SetSceneSettings { agent: 3, scene: 0, settings: agents::SceneSettings { toggle: Some(0), ..st.clone() } };
        assert!(apply(&mut p.clone(), &mut ag.clone(), toggle_self).is_err());
        let bad_led = Op::SetSceneSettings { agent: 3, scene: 0, settings: agents::SceneSettings { leds: agents::SceneLeds { top_active: "red".into(), ..st.leds.clone() }, ..st } };
        assert!(apply(&mut p.clone(), &mut ag.clone(), bad_led).is_err());

        let o = agents::MemberOptions { flash: true, ignore_ramp: false, level_tracking: 1, track_level: 80, color_tracking: 0, track_color: None };
        let set = Op::SetSceneMemberOptions { agent: 3, scene: 0, light: 900, options: o };
        assert_eq!(set.calls(None).iter().filter(|c| c.encode(false).contains("EDIT_MEMBER")).count(), 5);
        apply(&mut p, &mut ag, set).unwrap();
        let Some(AgentData::Lighting { scenes }) = ag.agent_data.get(&3) else { panic!() };
        assert_eq!(agents::MemberOptions::of(&scenes[0].members[0]), o);
        let too_far = Op::SetSceneMemberOptions { agent: 3, scene: 0, light: 900, options: agents::MemberOptions { level_tracking: 5, ..o } };
        assert!(apply(&mut p.clone(), &mut ag.clone(), too_far).is_err());

        p.items.insert(9, c4_project::Item { id: 9, name: "Macros".into(), kind: ItemKind::Agent, parent: None, children: vec![], driver: Some("control4_agent_macros.c4i".into()), properties: Default::default() });
        ag.agent_data.insert(9, AgentData::parse(AgentKind::Macros, "<agent_macro><last_event_id>4</last_event_id><macros><macro><id>2</id><name>Away</name></macro></macros></agent_macro>").unwrap());
        apply(&mut p, &mut ag, Op::AddMacro { agent: 9, name: " Goodnight ".into() }).unwrap();
        let Some(AgentData::Macros { macros, .. }) = ag.agent_data.get(&9) else { panic!() };
        assert_eq!(macros.last().map(|m| (m.id, m.name.as_str())), Some((5, "Goodnight")), "ids aren't reused");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddMacro { agent: 9, name: "away".into() }).is_err());
        p.programming.insert(c4_project::event_key(9, 2), vec![]);
        apply(&mut p, &mut ag, Op::RemoveMacro { agent: 9, id: 2 }).unwrap();
        assert!(!p.programming.contains_key(&c4_project::event_key(9, 2)), "its steps go with it");
        assert!(Op::AddMacro { agent: 9, name: "x".into() }.calls(None)[0].encode(false).contains("ADD_MACRO"));
    }

    #[test]
    fn room_groups_and_intercom_groups() {
        let mut p = project();
        let mut ag = AgentState::default();
        let mut add = |id: u32, name: &str, driver: &str| {
            p.items.insert(id, c4_project::Item { id, name: name.into(), kind: ItemKind::Agent, parent: None, children: vec![], driver: Some(driver.into()), properties: Default::default() });
        };
        add(9, "Media Sessions", "control4_agent_media_sessions.c4i");
        add(10, "Communication", "control4_agent_videointercom.c4i");
        let room = *p.items.values().find(|i| i.kind == ItemKind::Room).map(|i| &i.id).unwrap();
        let create = Op::AddRoomGroup { agent: 9, name: "Down".into(), rooms: vec![room, room] };
        let call = create.calls(None)[0].encode(false);
        assert!(call.contains("CREATE_GROUP") && call.contains(&format!("{room},{room}")), "{call}");
        apply(&mut p, &mut ag, create).unwrap();
        let Some(AgentData::MediaSessions(m)) = ag.agent_data.get(&9) else { panic!() };
        assert_eq!((m.groups[0].id, m.groups[0].rooms.clone()), (1, vec![room]), "each room once");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddRoomGroup { agent: 9, name: "Lamp".into(), rooms: vec![900] }).is_err(), "rooms only");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddRoomGroup { agent: 9, name: "Empty".into(), rooms: vec![] }).is_err());
        assert!(Op::ModifyRoomGroup { agent: 9, id: 1, name: "Down".into(), rooms: vec![room] }.calls(None)[0].encode(false).contains("MODIFY_GROUP"));
        apply(&mut p, &mut ag, Op::RemoveRoomGroup { agent: 9, id: 1 }).unwrap();

        ag.agent_data.insert(10, AgentData::parse(AgentKind::Communication, "<intercom_agent><groups/><nextGroupId>4</nextGroupId></intercom_agent>").unwrap());
        apply(&mut p, &mut ag, Op::AddIntercomGroup { agent: 10, name: "Upstairs".into() }).unwrap();
        let Some(AgentData::Intercom(i)) = ag.agent_data.get(&10) else { panic!() };
        assert_eq!((i.groups[0].id, i.next_group_id), (4, Some(5)));
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddIntercomGroup { agent: 10, name: "All".into() }).is_err());
        let del = Op::RemoveIntercomGroup { agent: 10, id: 4 };
        assert!(del.calls(None)[0].encode(false).contains("groupId"));
        apply(&mut p, &mut ag, del).unwrap();
    }

    #[test]
    fn intercom_members_rename_ring_type_and_timeout() {
        use crate::intercom::RingType;
        let mut p = project();
        let mut ag = AgentState::default();
        p.items.insert(10, c4_project::Item { id: 10, name: "Communication".into(), kind: ItemKind::Agent, parent: None, children: vec![], driver: Some("control4_agent_videointercom.c4i".into()), properties: Default::default() });
        ag.agent_data.insert(10, AgentData::parse(AgentKind::Communication, "<intercom_agent><groups/><nextGroupId>4</nextGroupId></intercom_agent>").unwrap());
        apply(&mut p, &mut ag, Op::AddIntercomGroup { agent: 10, name: "Upstairs".into() }).unwrap();
        let members = Op::SetIntercomGroupMembers { agent: 10, group: "upstairs".into(), devices: vec![536, 540] };
        let x = members.calls(None)[0].encode(false);
        assert!(x.contains("SET_GROUP_DEVICES") && x.contains("deviceId") && x.contains("536"), "{x}");
        apply(&mut p, &mut ag, members).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::SetIntercomGroupMembers { agent: 10, group: "Nope".into(), devices: vec![] }).is_err(), "by an existing group's name");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::SetIntercomGroupMembers { agent: 10, group: "Upstairs".into(), devices: vec![536, 536] }).is_err());
        let ring = Op::SetIntercomRingType { agent: 10, group: "Upstairs".into(), ring_type: RingType::Hunt };
        assert!(ring.calls(None)[0].encode(false).contains("SET_GROUP_RING_TYPE"));
        apply(&mut p, &mut ag, ring).unwrap();
        apply(&mut p, &mut ag, Op::RenameIntercomGroup { agent: 10, id: 4, name: "Up".into() }).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::RenameIntercomGroup { agent: 10, id: 4, name: "".into() }).is_err());
        let Some(AgentData::Intercom(i)) = ag.agent_data.get(&10) else { panic!() };
        assert_eq!((i.groups[0].name.as_str(), i.groups[0].ring_type, i.groups[0].members.clone()), ("Up", Some(RingType::Hunt), Some(vec![536, 540])));
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::SetIntercomTimeout { agent: 10, seconds: 5, before: None }).is_err());
        let t = Op::SetIntercomTimeout { agent: 10, seconds: 60, before: Some(40) };
        assert!(t.calls(None)[0].encode(false).contains("SET_TIMEOUT"));
        apply(&mut p, &mut ag, t).unwrap();
    }

    #[test]
    fn media_scenes_access_and_touch_screens() {
        use crate::user_access::{AccessChange, FeatureMode, TouchScreenSetting};
        let mut p = project();
        let mut ag = AgentState::default();
        let mut add = |id: u32, name: &str, driver: &str| {
            p.items.insert(id, c4_project::Item { id, name: name.into(), kind: ItemKind::Agent, parent: None, children: vec![], driver: Some(driver.into()), properties: Default::default() });
        };
        add(12, "Media Scenes", "control4_agent_audioscenes.c4i");
        add(13, "Access", "control4_agent_access.c4i");
        let room = *p.items.values().find(|i| i.kind == ItemKind::Room).map(|i| &i.id).unwrap();
        let a = Op::AddMediaScene { agent: 12, name: "Party".into() };
        assert!(a.calls(None)[0].encode(false).contains("ADD_SCENE"));
        apply(&mut p, &mut ag, a).unwrap();
        let spec = agents::MediaSceneSpec { name: "Party".into(), rooms: vec![agents::MediaSceneRoom { room, volume: 30, ..Default::default() }] };
        let m = Op::ModifyMediaScene { agent: 12, id: 1, scene: spec.clone() };
        assert!(m.calls(None)[0].encode(false).contains("MODIFY_SCENE"));
        apply(&mut p, &mut ag, m).unwrap();
        let bad_room = agents::MediaSceneSpec { rooms: vec![agents::MediaSceneRoom { room: 900, ..Default::default() }], ..spec };
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::ModifyMediaScene { agent: 12, id: 1, scene: bad_room }).is_err(), "rooms only");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddMediaScene { agent: 12, name: "party".into() }).is_err());
        apply(&mut p, &mut ag, Op::RemoveMediaScene { agent: 12, id: 1 }).unwrap();

        let feature = Op::SetAccess { agent: 13, user: "primaryuser".into(), change: AccessChange::Feature { feature: "back_button".into(), mode: FeatureMode::Locked } };
        apply(&mut p, &mut ag, feature).unwrap();
        let Some(AgentData::Access(acc)) = ag.agent_data.get(&13) else { panic!() };
        assert!(acc.features.iter().any(|(f, m)| f == "back_button" && m == "Locked"));
        let code = Op::SetAccess { agent: 13, user: "primaryuser".into(), change: AccessChange::Code { code: "1234".into() } };
        assert!(!serde_json::to_string(&code).unwrap().contains("1234"), "the code is never shown back");

        let tui = Op::SetTouchScreenUi { device: 901, setting: TouchScreenSetting::ReturnHomeTimeout { seconds: 300 } };
        apply(&mut p, &mut ag, tui.clone()).unwrap();
        assert!(tui.calls(None)[0].encode(false).contains("SET_RETURN_HOME_TIMEOUT"));
        let parent = Op::SetTouchScreenUi { device: 902, setting: TouchScreenSetting::ReturnHomeTimeout { seconds: 300 } };
        assert!(matches!(apply(&mut p.clone(), &mut ag.clone(), parent), Err(e) if e.to_string().contains("#901")), "points at its navigator");
        assert!(apply(&mut p, &mut ag, Op::SetTouchScreenUi { device: 901, setting: TouchScreenSetting::ReturnHomeTimeout { seconds: 7 } }).is_err());
    }

    #[test]
    fn agents_are_added_once() {
        let mut p = project();
        let mut ag = AgentState::default();
        let mut add = Op::AddAgent { kind: AgentKind::Macros, name: "Macros".into(), project: 0 };
        prepare(&mut add, &p, &ag);
        let call = add.calls(None)[0].encode(false);
        assert!(call.contains("AddItem") && call.contains("<control>control4_agent_macros</control>") && call.contains(r#"name="idagent" type="number">0<"#), "{call}");
        let cb = Op::AddAgent { kind: AgentKind::CustomButtons, name: "Custom Buttons".into(), project: 1 }.calls(None)[0].encode(false);
        assert!(cb.contains("<control>control4_agent_custombuttons</control>"), "{cb}");
        add.predict(&mut p, &mut ag).unwrap();
        assert!(matches!(ag.agent_data.values().last(), Some(AgentData::Macros { .. })));
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddAgent { kind: AgentKind::Macros, name: "Macros 2".into(), project: 0 }).is_err());
        assert!(apply(&mut p, &mut ag, Op::AddAgent { kind: AgentKind::AdvancedLighting, name: "AL".into(), project: 0 }).is_err(), "the fixture has one");
    }

    #[test]
    fn driver_agents_use_a_single_package_at_the_project_root() {
        let mut p = project();
        let mut ag = AgentState::default();
        let mut op: Op = serde_json::from_str(r#"{"op":"add_driver_agent","driver":"A & B.c4z","name":"  Project service  ","project":11}"#).unwrap();
        assert!(op.creates_item());
        prepare(&mut op, &p, &ag);
        let root = p.root.unwrap();
        assert!(matches!(op, Op::AddDriverAgent { project, .. } if project == root));
        // Composer on OS 4.3 used this single request, including the empty string.
        let calls = op.calls(None);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].encode(false), format!(concat!(
            r#"<c4soap name="AddItem" session="0" operation="RWX" category="composer" async="False">"#,
            r#"<param name="idparent" type="number">{}</param>"#,
            r#"<param name="name" type="string">Project service</param>"#,
            r#"<param name="type" type="number">9</param>"#,
            r#"<param name="data" type="string"></param>"#,
            r#"<param name="idagent" type="number">0</param>"#,
            r#"<param name="c4z_name" type="string">A &amp; B.c4z</param></c4soap>"#,
        ), root));
        op.predict(&mut p, &mut ag).unwrap();
        let id = *p.item(root).unwrap().children.last().unwrap();
        let added = p.item(id).unwrap();
        assert_eq!(added.parent, Some(root));
        assert_eq!(added.kind, ItemKind::Agent);
        assert_eq!(added.name, "Project service");
        assert_eq!(added.driver.as_deref(), Some("A & B.c4z"));
        assert!(!ag.agent_data.contains_key(&id));
        let room = p.items.values().find(|i| i.kind == ItemKind::Room).unwrap().id;
        let wrong_kind = Op::AddDevice { room, driver: "a & b.C4Z".into(), name: "Second copy".into() };
        assert!(matches!(wrong_kind.predict(&mut p, &mut ag), Err(OpError::BadAgentChange(_))));
        for bad in ["a & b.C4Z", "control4_agent_timer.c4z", "folder/device.c4z", r"..\file.c4z", ".c4z", "xm<l.c4z", "file.c4i", "bad\nfile.c4z"] {
            let duplicate = Op::AddDriverAgent { driver: bad.into(), name: "Other".into(), project: 0, from_library: false };
            assert!(apply(&mut p, &mut ag, duplicate).is_err(), "{bad}");
        }
        for (project, name) in [(11, "Wrong parent"), (root, "   ")] {
            let bad = Op::AddDriverAgent { driver: "different.c4z".into(), name: name.into(), project, from_library: false };
            assert!(bad.predict(&mut p, &mut ag).is_err());
        }
    }

    #[test]
    fn announcements_keep_hidden_logins() {
        let mut p = project();
        let mut ag = AgentState::default();
        ag.agent_data.insert(4, AgentData::Announcements {
            announcements: agents::parse_announcements(r#"<announcements><announcement id="1" name="Doorbell" dynamic="false" advanced="true"><audio isurl="false" file="bell.mp3" delay="700" delayStop="0"/><video file="http://cam/snap.cgi?password=secret" text="At the door" delay="0" timeout="30000" displayID="0" variableID="0" variableName="" OKButton="true"/><rooms/><navigators/><touchscreens/></announcement></announcements>"#),
        });
        let AgentData::Announcements { announcements } = &ag.agent_data[&4] else { unreachable!() };
        let mut spec = agents::AnnouncementSpec::of(&announcements[0]);
        spec.text = "Someone's here".into();
        spec.screens = vec![901];
        let mut op = Op::ModifyAnnouncement { agent: 4, id: 1, announcement: spec, xml: String::new() };
        prepare(&mut op, &p, &ag);
        let call = op.calls(None)[0].encode(false);
        assert!(call.contains("password=secret") && call.contains("700"), "the login and the audio delay are kept: {call}");
        assert!(!serde_json::to_string(&op).unwrap().contains("secret"), "the login never leaves in the op");
        let before = p.clone();
        let before_ag = ag.clone();
        op.predict(&mut p, &mut ag).unwrap();
        let d = diff(&before, &p, &before_ag, &ag, &Names::default(), DiffOptions::default());
        let fields: Vec<&str> = d.changes.iter().map(|c| match c { Change::AgentRecordChanged { field, .. } => field.as_str(), _ => "?" }).collect();
        assert_eq!(fields, ["text", "shows on"]);
        let mut bad_room = agents::AnnouncementSpec::of(&announcements_of(&ag)[0]);
        bad_room.rooms = vec![agents::AnnouncementVolume { id: 900, volume: None }];
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::ModifyAnnouncement { agent: 4, id: 1, announcement: bad_room, xml: String::new() }).is_err());
    }

    fn announcements_of(ag: &AgentState) -> Vec<agents::Announcement> {
        match &ag.agent_data[&4] {
            AgentData::Announcements { announcements } => announcements.clone(),
            _ => vec![],
        }
    }

    #[test]
    fn wake_sleep_and_notifications() {
        let mut p = project();
        let mut ag = AgentState::default();
        apply(&mut p, &mut ag, Op::AddWakeSleepRoom { agent: 5, room: 11 }).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddWakeSleepRoom { agent: 5, room: 11 }).is_err(), "one per room");
        let mut s = agents::WakeSleepSpec::default();
        s.wake_time = "07:15".into();
        let mut op = Op::ModifyWakeSleepRoom { agent: 5, id: 1, settings: s, room: 0 };
        prepare(&mut op, &p, &ag);
        assert!(op.calls(None)[0].encode(false).contains("roomid=&quot;11&quot;"), "{}", op.calls(None)[0].encode(false));
        op.predict(&mut p, &mut ag).unwrap();

        let t = agents::PushTemplateSpec { name: "Gate".into(), category: 0, severity: 0, subject: "Gate open".into(), message: String::new(), timestamp: true, attachments: vec![] };
        apply(&mut p, &mut ag, Op::AddPushNotification { agent: 6, template: t.clone() }).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddPushNotification { agent: 6, template: t }).is_err());
        let e = agents::EmailTemplateSpec { name: "Leak".into(), to: "not-an-address".into(), subject: String::new(), body: String::new(), timestamp: true };
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddEmailTemplate { agent: 7, template: e }).is_err());
    }

    fn code(id: u32, device: u32, cmdcond: &str) -> c4_project::CodeItem {
        c4_project::CodeItem { id, kind: 1, device, display: String::new(), enabled: true, cmdcond: cmdcond.into(), children: vec![], expression: vec![] }
    }

    #[test]
    fn timers_are_added_changed_and_kept_while_used() {
        let spec = |name: &str, interval_ms: u32| agents::TimerSpec { name: name.into(), interval_ms, repeating: false };
        let mut p = project();
        let mut ag = AgentState::default();
        // The ids are the agent's own: the lowest free one (seen: 1 and 2 beside 4, 8, 12, 20, 24).
        ag.agent_data.insert(8, AgentData::Timers {
            timers: agents::parse_timers(r#"<timers><lastid>20</lastid><version>3</version><timer name="Heater" id="1" timeval="10800000" repeating="0" status="1" paused_remaining="0" expired="0"/></timers>"#),
        });
        let (before, before_ag) = (p.clone(), ag.clone());
        apply(&mut p, &mut ag, Op::AddTimer { agent: 8, timer: spec(" Porch ", 5000) }).unwrap();
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddTimer { agent: 8, timer: spec("heater", 5000) }).is_err(), "names are unique");
        assert!(apply(&mut p.clone(), &mut ag.clone(), Op::AddTimer { agent: 8, timer: spec("Short", 999) }).is_err());
        assert!(matches!(apply(&mut p.clone(), &mut ag.clone(), Op::AddTimer { agent: 7, timer: spec("x", 5000) }), Err(OpError::WrongAgent { .. })));
        let set = Op::ModifyTimer { agent: 8, id: 1, timer: spec("Heater", 14_400_000) };
        assert_eq!(set.describe(&p, &ag), "Change timer “Heater” (4 h)");
        let sent = set.calls(None)[0].encode(false);
        for part in ["ModifyTimer", "timeval", "14400000", "repeating", "Heater"] {
            assert!(sent.contains(part), "{part}: {sent}");
        }
        set.predict(&mut p, &mut ag).unwrap();
        let d = diff(&before, &p, &before_ag, &ag, &Names::default(), DiffOptions::default());
        assert!(d.changes.iter().any(|c| matches!(c, Change::AgentRecordChanged { field, from, to, .. } if field == "interval" && from == "3 h" && to == "4 h")), "{:?}", d.changes);
        assert!(d.changes.iter().any(|c| matches!(c, Change::AgentRecordAdded { what, name, .. } if what == "timer" && name == "Porch")), "{:?}", d.changes);
        assert_eq!(d.changes.len(), 2, "{:?}", d.changes);

        // A running timer that starts or stops on its own is no change to the project.
        let mut ticked = ag.clone();
        let Some(AgentData::Timers { timers }) = ticked.agent_data.get_mut(&8) else { unreachable!() };
        timers[0].state = agents::TimerState::Stopped;
        assert!(diff(&p, &p, &ag, &ticked, &Names::default(), DiffOptions::default()).changes.is_empty());

        // Under its own event, or started from another device's: it stays.
        let remove = |p: &Project, id: u32| apply(&mut p.clone(), &mut ag.clone(), Op::RemoveTimer { agent: 8, id });
        assert!(remove(&p, 1).is_ok() && remove(&p, 2).is_ok() && remove(&p, 3).is_err());
        let mut own = p.clone();
        own.programming.insert(c4_project::event_key(8, 100_002), vec![code(1, 900, "<devicecommand><command>OFF</command></devicecommand>")]);
        assert!(remove(&own, 2).is_err() && remove(&own, 1).is_ok());
        let start = r#"<devicecommand owneridtype="" owneriditem="-1"><command>StartTimer</command><params><param><name>id</name><value type="INTEGER"><static>2</static></value></param></params></devicecommand>"#;
        let mut parent = code(1, 900, "");
        parent.children.push(code(2, 8, start));
        let mut started = p.clone();
        started.programming.insert(c4_project::event_key(900, 1), vec![parent]);
        let why = remove(&started, 2).unwrap_err().to_string();
        assert!(why.contains("Porch") && why.contains("remove those lines"), "{why}");
        assert!(remove(&started, 1).is_ok());

        // The same within one change, in either order; and a line can't name a timer that isn't there.
        let line = |id: &str| Op::AddCode {
            device: 8, event: 100_001, parent: 0, before: 0, target: 8, command: "StartTimer".into(), display: "Start Timer 'Porch'".into(),
            params: vec![crate::CodeParam { name: "id".into(), r#type: "INTEGER".into(), value: id.into() }],
        };
        let gone = Op::RemoveTimer { agent: 8, id: 2 };
        let both = |a: Op, b: Op| {
            let (mut p, mut ag) = (p.clone(), ag.clone());
            apply(&mut p, &mut ag, a).unwrap();
            apply(&mut p, &mut ag, b).map(|_| ())
        };
        assert!(both(line("2"), gone.clone()).is_err() && both(gone, line("2")).is_err());
        assert!(apply(&mut p.clone(), &mut ag.clone(), line("99")).is_err());
    }
}
