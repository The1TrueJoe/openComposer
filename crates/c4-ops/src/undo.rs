//! Undo: the ops that take a project back from what an applied change left to what it was.
//!
//! Worked out from the change's own ops and the project before and after it, so new ids
//! (a device, a programming line, a scene) are the ones Director really gave. The result is
//! an ordinary list of [`Op`]s, proposed and approved like any other change; this module
//! sends nothing.
//!
//! Not everything can be undone with ops. A removed device or programming line can't be put
//! back as it was (Director gives new ids and re-adding loses its settings and programming);
//! commands, actions, Zigbee and driver installs act on the world, not the project. Those
//! are listed in [`Undo::not_undone`] and the caller points at the restore point instead.

use std::collections::BTreeSet;

use c4_project::Project;
use crate::agents::{AgentData, AgentState, AnnouncementSpec};
use c4_project::{CodeItem, event_key, is_sensitive_property};
use crate::Op;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undo {
    /// What to propose, in order.
    pub ops: Vec<Op>,
    /// What these ops won't put back, worded for a person.
    pub not_undone: Vec<String>,
}

/// The project and agents at one moment.
pub struct State<'a> {
    pub project: &'a Project,
    pub agents: &'a AgentState,
}

/// Plan the undo of `ops`, which took `before` to `after`.
pub fn plan(ops: &[Op], before: State<'_>, after: State<'_>) -> Undo {
    let live = after.agents;
    plan_on(ops, before, after, live)
}

/// [`plan`], numbering re-added scenes against `live`: the agents as they are now, which is
/// what the undo is predicted and applied against. Numbered against `after` instead, a scene
/// added since would take the id and the undo's lights would land in it.
pub fn plan_on(ops: &[Op], before: State<'_>, after: State<'_>, live: &AgentState) -> Undo {
    let mut u = Undo::default();
    // Items the undo removes take their connections, bindings and programming with them;
    // undoing those separately would fail on the missing item.
    let removed = removed_items(ops, &before, &after);
    // Code lines are found per event, once, however many ops added to it.
    let mut code_events = BTreeSet::new();
    // The scenes as this undo's own ops leave them, in order, so each re-added scene gets the
    // id it is predicted (and remapped) to have when the ops run.
    let mut scenes = live.clone();
    for op in ops.iter().rev() {
        inverse(op, &before, &after, &removed, &mut code_events, &mut scenes, &mut u);
    }
    for item in &removed {
        u.ops.push(Op::RemoveItem { id: *item });
    }
    u
}

fn inverse(
    op: &Op,
    b: &State<'_>,
    a: &State<'_>,
    removed: &[u32],
    code_events: &mut BTreeSet<(u32, u32)>,
    scenes: &mut AgentState,
    u: &mut Undo,
) {
    let bp = b.project;
    let gone = |id: u32| removed.iter().any(|r| *r == id || a.project.subtree(*r).contains(&id));
    let name = |id: u32| bp.name_of(id);
    let mut skip = |why: String| u.not_undone.push(why);
    match op {
        Op::AddDevice { .. } | Op::AddRoom { .. } | Op::AddLocation { .. } | Op::AddAgent { .. } | Op::AddDriverAgent { .. } => {} // in `removed`
        Op::RemoveItem { id } => skip(format!("“{}” was removed; Director can't put it back as it was", name(*id))),
        Op::SetRoomVisibility { room, list, device, .. } => {
            if gone(*room) || gone(*device) {
                return;
            }
            // Put back each menu's own setting: an `ALL` change may have flipped menus that differed.
            let lists = bp.rooms.get(room).map(|r| &r.lists);
            let before: Vec<(&String, bool)> = lists
                .into_iter()
                .flatten()
                .filter(|(k, _)| list == crate::ROOM_LISTS_ALL || *k == list)
                .filter_map(|(k, es)| es.iter().find(|e| e.device == *device).map(|e| (k, e.hidden)))
                .collect();
            if before.is_empty() {
                skip(format!("“{}” in “{}”'s menus had no setting before", name(*device), name(*room)));
            }
            for (k, hidden) in before {
                u.ops.push(Op::SetRoomVisibility { room: *room, list: k.clone(), device: *device, hidden });
            }
        }
        Op::SetRoomMenuOrder { room, list, .. } => {
            if gone(*room) {
                return;
            }
            // The order navigators showed; hand-set numbers come back as plain positions.
            match bp.rooms.get(room).and_then(|r| r.lists.get(list)) {
                Some(es) => u.ops.push(Op::SetRoomMenuOrder {
                    room: *room,
                    list: list.clone(),
                    devices: c4_project::navigator::display_order(es, |d| bp.name_of(d)),
                    hidden: vec![],
                }),
                None => skip(format!("the order of “{}”'s {} menu (it had none)", name(*room), c4_project::room_menu_label(list))),
            }
        }
        Op::RefreshNavigators => skip("refreshing the navigators (nothing to put back)".into()),
        Op::AddButtonMenu { agent, menu, .. } => u.ops.push(Op::RemoveButtonMenu { agent: *agent, room: menu.room, name: menu.name.clone(), was: None }),
        Op::ModifyButtonMenu { agent, room, menu, screens, .. } => match screens {
            Some((was, now)) => {
                if was.buttons.iter().any(|b| !now.buttons.iter().any(|n| n.id == b.id)) {
                    skip(format!("programming on the buttons removed from Custom Buttons menu “{}”", was.name));
                }
                u.ops.push(Op::ModifyButtonMenu { agent: *agent, room: *room, name: menu.name.clone(), menu: was.menu(), screens: None });
            }
            None => skip(format!("Custom Buttons menu “{}” (it wasn't read)", menu.name)),
        },
        Op::RemoveButtonMenu { agent, name, was, .. } => match was {
            Some(was) => {
                skip(format!("programming on the buttons of Custom Buttons menu “{name}”"));
                u.ops.push(Op::AddButtonMenu { agent: *agent, menu: was.menu(), screen: None });
            }
            None => skip(format!("Custom Buttons menu “{name}” (it wasn't read)")),
        },
        Op::SetFavorites { room, favorites, before } => u.ops.push(Op::SetFavorites { room: *room, favorites: before.clone(), before: favorites.clone() }),
        Op::RenameItem { id, .. } => {
            if let Some(it) = bp.item(*id) {
                u.ops.push(Op::RenameItem { id: *id, name: it.name.clone() });
            }
        }
        Op::MoveItem { id, .. } => match bp.item(*id).and_then(|i| i.parent) {
            Some(parent) => {
                let siblings = &bp.item(parent).map(|p| p.children.clone()).unwrap_or_default();
                let before = siblings.iter().position(|c| c == id).and_then(|i| siblings.get(i + 1)).copied();
                u.ops.push(Op::MoveItem { id: *id, parent, before });
            }
            None => skip(format!("“{}” had no place to move back to", name(*id))),
        },
        Op::AddConnection { consumer_device, consumer_binding, provider_device, class, .. } => {
            if !gone(*consumer_device) && !gone(*provider_device) {
                u.ops.push(Op::RemoveConnection { consumer_device: *consumer_device, consumer_binding: *consumer_binding, class: class.clone() });
            }
        }
        Op::RemoveConnection { consumer_device, consumer_binding, class } => {
            let was = bp
                .bindings
                .iter()
                .find(|x| x.consumer_device == *consumer_device && x.consumer_binding == *consumer_binding && x.classes.iter().any(|c| c == class));
            match was {
                Some(x) => u.ops.push(Op::AddConnection {
                    consumer_device: x.consumer_device,
                    consumer_binding: x.consumer_binding,
                    provider_device: x.provider_device,
                    provider_binding: x.provider_binding,
                    class: class.clone(),
                    consumer_name: x.consumer_name.clone(),
                }),
                None => skip(format!("a {class} connection on “{}” that wasn't in the project before", name(*consumer_device))),
            }
        }
        Op::RepairNetworkBinding { device, .. } => skip(format!("re-identifying “{}” at its new address", name(*device))),
        Op::AddNetworkBinding { device, binding, .. } => {
            // device 0 is the device added in the same change, which the undo removes anyway.
            if *device != 0 && !gone(*device) {
                u.ops.push(Op::RemoveNetworkBinding { device: *device, binding: *binding });
            }
        }
        Op::RemoveNetworkBinding { device, binding } => {
            match bp.network_bindings.iter().find(|n| n.device == *device && n.binding == *binding) {
                // SDDP identities are stored by USN, which is what AddNetworkBinding takes.
                Some(n) => u.ops.push(Op::AddNetworkBinding {
                    device: *device,
                    binding: *binding,
                    address_type: n.address_type,
                    address: if n.uuid.is_empty() { n.address.clone() } else { n.uuid.clone() },
                    search_type: n.search_type.clone(),
                }),
                None => skip(format!("the network identity of “{}”", name(*device))),
            }
        }
        Op::SetProperty { device, name: prop, .. } => {
            if gone(*device) {
                return;
            }
            match bp.item(*device).and_then(|i| i.properties.get(prop)) {
                // Director keeps these encrypted; what the project holds isn't what was typed.
                Some(_) if is_sensitive_property(prop) => skip(format!("“{prop}” on “{}” (a password; set it again by hand)", name(*device))),
                Some(v) => u.ops.push(Op::SetProperty { device: *device, name: prop.clone(), value: v.clone() }),
                None => skip(format!("“{prop}” on “{}” had no value before", name(*device))),
            }
        }
        Op::AddCode { device, event, .. }
        | Op::AddConditional { device, event, .. }
        | Op::AddElse { device, event, .. }
        | Op::AddControl { device, event, .. }
        | Op::AddVariableCommand { device, event, .. }
        | Op::CopyCode { device, event, .. } => {
            if gone(*device) || !code_events.insert((*device, *event)) {
                return;
            }
            let key = event_key(*device, *event);
            let old: BTreeSet<u32> = bp.programming.get(&key).map(|c| all_ids(c)).unwrap_or_default();
            let mut new = Vec::new();
            if let Some(code) = a.project.programming.get(&key) {
                new_tops(code, &old, &mut new);
            }
            for id in new.into_iter().rev() {
                u.ops.push(Op::RemoveCode { device: *device, event: *event, id, parts: vec![] });
            }
        }
        // Put back as a copy of what was there (Director gives it new ids), parts and all.
        Op::RemoveCode { device, event, id, .. } => {
            if gone(*device) {
                return;
            }
            let key = event_key(*device, *event);
            let was = bp.programming.get(&key).map(Vec::as_slice).unwrap_or_default();
            let now = a.project.programming.get(&key).map(Vec::as_slice).unwrap_or_default();
            match (restore_place(was, now, *id), crate::program::copy_lines(was, &[*id])) {
                (Some((parent, before)), Ok(lines)) => u.ops.push(Op::CopyCode {
                    device: *device,
                    event: *event,
                    parent,
                    before,
                    from_device: *device,
                    from_event: *event,
                    ids: vec![*id],
                    lines,
                }),
                _ => skip(format!("a programming line removed from “{}” (what it was inside is gone too)", name(*device))),
            }
        }
        // A line changed in place keeps its id, so it is changed back to what it was.
        Op::EditCode { device, event, id, .. } => {
            if gone(*device) {
                return;
            }
            let code = bp.programming.get(&event_key(*device, *event));
            let old = code.and_then(|c| crate::program::find(c, *id).or_else(|| crate::program::find_part(c, *id).map(|(owner, at)| &owner.expression[at])));
            match old {
                Some(l) => u.ops.push(Op::EditCode {
                    device: *device,
                    event: *event,
                    id: *id,
                    line: crate::program::LineSpec::Stored { kind: l.kind, device: l.device, display: l.display.clone(), cmdcond: l.cmdcond.clone() },
                }),
                None => skip(format!("a changed line in “{}” programming", name(*device))),
            }
        }
        // The parts the change joined on to the If come out again: each new test, with the new
        // AND/OR before it.
        Op::AddConditionPart { device, event, id, .. } => {
            if gone(*device) {
                return;
            }
            let key = event_key(*device, *event);
            let had: BTreeSet<u32> = bp.programming.get(&key).map(|c| all_ids(c)).unwrap_or_default();
            let parts = a.project.programming.get(&key).and_then(|c| crate::program::find(c, *id)).map(|l| l.expression.clone()).unwrap_or_default();
            for (i, part) in parts.iter().enumerate() {
                let is_op = part.kind == crate::program::kind::OPERATOR;
                let test_after = parts.get(i + 1).is_some_and(|n| !had.contains(&n.id) && n.kind != crate::program::kind::OPERATOR);
                let queued = u.ops.iter().any(|o| matches!(o, Op::RemoveConditionPart { id: x, .. } if *x == part.id));
                if !had.contains(&part.id) && !(is_op && test_after) && !queued {
                    u.ops.push(Op::RemoveConditionPart { device: *device, event: *event, id: part.id, ids: vec![] });
                }
            }
        }
        // Put back where it was, when it's the only part this change took from that If.
        Op::RemoveConditionPart { device, event, id, .. } => {
            if gone(*device) {
                return;
            }
            let key = event_key(*device, *event);
            match removed_part(bp.programming.get(&key).map(Vec::as_slice), a.project.programming.get(&key).map(Vec::as_slice), *id) {
                Some((owner, operator, test, before)) => match crate::program::parse_condition(&test) {
                    Some(condition) => u.ops.push(Op::AddConditionPart { device: *device, event: *event, id: owner, before, operator, condition, display: test.display }),
                    None => skip(format!("the AND/OR part “{}” of “{}” programming (its test isn't one openComposer writes)", test.display, name(*device))),
                },
                None => skip(format!("an AND/OR part removed from “{}” programming", name(*device))),
            }
        }
        Op::MoveCode { device, event, id, .. } => match bp.programming.get(&event_key(*device, *event)).and_then(|c| place(c, 0, *id)) {
            Some((parent, before)) => u.ops.push(Op::MoveCode { device: *device, event: *event, id: *id, parent, before }),
            None => skip(format!("where a line in “{}” programming was", name(*device))),
        },
        Op::SetCodeEnabled { device, event, id, .. } => {
            match bp.programming.get(&event_key(*device, *event)).and_then(|c| crate::program::find(c, *id)) {
                Some(line) => u.ops.push(Op::SetCodeEnabled { device: *device, event: *event, id: *id, enabled: line.enabled }),
                None => skip(format!("a line in “{}” programming", name(*device))),
            }
        }
        Op::SendCommand { device, command, .. } | Op::RunAction { device, command } => {
            skip(format!("“{command}” sent to “{}” (it acted on the device)", name(*device)))
        }
        Op::AddScheduleEntry { agent, entry } => match new_schedule(b, a, *agent, &entry.name) {
            Some(id) => u.ops.push(Op::RemoveScheduleEntry { agent: *agent, id }),
            None => skip(format!("the scheduled event “{}”", entry.name)),
        },
        Op::ModifyScheduleEntry { agent, id, .. } => match b.agents.schedules.get(agent).and_then(|s| s.iter().find(|e| e.id == *id)) {
            Some(e) => u.ops.push(Op::ModifyScheduleEntry {
                agent: *agent,
                id: *id,
                entry: e.spec.clone(),
                creator: e.creator,
                category: e.category.clone(),
            }),
            None => skip(format!("scheduled event #{id}")),
        },
        Op::RemoveScheduleEntry { agent, id } => match b.agents.schedules.get(agent).and_then(|s| s.iter().find(|e| e.id == *id)) {
            Some(e) => {
                u.ops.push(Op::AddScheduleEntry { agent: *agent, entry: e.spec.clone() });
                if has_code(bp, *agent, &[*id]) {
                    skip(format!("the programming of the scheduled event “{}”", e.spec.name));
                }
            }
            None => skip(format!("scheduled event #{id}")),
        },
        Op::AddLightingScene { agent, name: scene } => match new_record(b, a, *agent, scene) {
            Some(id) => {
                if let Some(AgentData::Lighting { scenes }) = scenes.agent_data.get_mut(agent) {
                    scenes.retain(|s| s.id != id);
                }
                u.ops.push(Op::RemoveLightingScene { agent: *agent, scene: id })
            }
            None => skip(format!("the lighting scene “{scene}”")),
        },
        Op::RenameLightingScene { agent, scene, .. } => match scene_of(b.agents, *agent, *scene) {
            Some(s) => u.ops.push(Op::RenameLightingScene { agent: *agent, scene: *scene, name: s.name.clone() }),
            None => skip(format!("lighting scene #{scene}")),
        },
        Op::RemoveLightingScene { agent, scene } => match scene_of(b.agents, *agent, *scene) {
            Some(s) => {
                // The agent numbers the scene again; `approvals` maps this id to the real one.
                let id = free_scene_id(scenes, *agent);
                if let Some(AgentData::Lighting { scenes }) = scenes.agent_data.get_mut(agent) {
                    scenes.push(crate::agents::LightingScene { id, members: vec![], ..s.clone() });
                }
                u.ops.push(Op::AddLightingScene { agent: *agent, name: s.name.clone() });
                for m in &s.members {
                    u.ops.push(set_light(*agent, id, m.device, m.steps.clone()));
                }
                // What the scene and its lights were set to besides steps, when the agent stored it.
                if s.leds.is_some() {
                    let toggle = s.toggle_id.filter(|t| scene_of(scenes, *agent, *t).is_some());
                    u.ops.push(Op::SetSceneSettings { agent: *agent, scene: id, settings: crate::agents::SceneSettings { toggle, ..crate::agents::SceneSettings::of(s) } });
                }
                for m in s.members.iter().filter(|m| m.tracking.is_some()) {
                    u.ops.push(Op::SetSceneMemberOptions { agent: *agent, scene: id, light: m.device, options: crate::agents::MemberOptions::of(m) });
                }
                if has_code(bp, *agent, &[scene * 5, scene * 5 + 1, scene * 5 + 4]) {
                    skip(format!("the programming of the lighting scene “{}”", s.name));
                }
            }
            None => skip(format!("lighting scene #{scene}")),
        },
        Op::SetSceneLight { agent, scene, light, .. } => {
            match scene_of(b.agents, *agent, *scene).map(|s| s.members.iter().find(|m| m.device == *light)) {
                Some(Some(m)) => u.ops.push(set_light(*agent, *scene, *light, m.steps.clone())),
                // In the scene before? No: it was added, so take it out. A new scene goes as a whole.
                Some(None) => u.ops.push(Op::RemoveSceneLight { agent: *agent, scene: *scene, light: *light }),
                None => {}
            }
        }
        Op::RemoveSceneLight { agent, scene, light } => {
            match scene_of(b.agents, *agent, *scene).and_then(|s| s.members.iter().find(|m| m.device == *light)) {
                Some(m) => u.ops.push(set_light(*agent, *scene, *light, m.steps.clone())),
                None => skip(format!("“{}” in lighting scene #{scene}", name(*light))),
            }
        }
        Op::SetSceneSettings { agent, scene, .. } => {
            // A new scene goes as a whole.
            if let Some(s) = scene_of(b.agents, *agent, *scene) {
                u.ops.push(Op::SetSceneSettings { agent: *agent, scene: *scene, settings: crate::agents::SceneSettings::of(s) });
            }
        }
        Op::SetSceneMemberOptions { agent, scene, light, .. } => {
            if let Some(m) = scene_of(b.agents, *agent, *scene).and_then(|s| s.members.iter().find(|m| m.device == *light)) {
                let options = crate::agents::MemberOptions::of(m);
                u.ops.push(Op::SetSceneMemberOptions { agent: *agent, scene: *scene, light: *light, options });
            }
        }
        Op::AddMacro { agent, name: macro_name } => match new_record(b, a, *agent, macro_name) {
            Some(id) => u.ops.push(Op::RemoveMacro { agent: *agent, id }),
            None => skip(format!("the macro “{}”", macro_name.trim())),
        },
        Op::RemoveMacro { agent, id } => match b.agents.agent_data.get(agent).and_then(|d| match d {
            AgentData::Macros { macros, .. } => macros.iter().find(|m| m.id == *id),
            _ => None,
        }) {
            Some(m) => {
                u.ops.push(Op::AddMacro { agent: *agent, name: m.name.clone() });
                if has_code(bp, *agent, &[*id]) {
                    skip(format!("the steps of the macro “{}” (it comes back empty, with a new id)", m.name));
                }
            }
            _ => skip(format!("macro #{id}")),
        },
        Op::AddRoomGroup { agent, name: group, .. } => match new_record(b, a, *agent, group) {
            Some(id) => u.ops.push(Op::RemoveRoomGroup { agent: *agent, id }),
            None => skip(format!("the room group “{}”", group.trim())),
        },
        Op::ModifyRoomGroup { agent, id, .. } | Op::RemoveRoomGroup { agent, id } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::MediaSessions(m)) => m.groups.iter().find(|g| g.id == *id),
                _ => None,
            };
            match (was, op) {
                (Some(g), Op::ModifyRoomGroup { .. }) => u.ops.push(Op::ModifyRoomGroup { agent: *agent, id: *id, name: g.name.clone(), rooms: g.rooms.clone() }),
                (Some(g), _) => u.ops.push(Op::AddRoomGroup { agent: *agent, name: g.name.clone(), rooms: g.rooms.clone() }),
                (None, _) => skip(format!("room group #{id}")),
            }
        }
        Op::AddIntercomGroup { agent, name: group } => match new_record(b, a, *agent, group) {
            Some(id) => u.ops.push(Op::RemoveIntercomGroup { agent: *agent, id }),
            None => skip(format!("the intercom group “{}”", group.trim())),
        },
        Op::RemoveIntercomGroup { agent, id } => match b.agents.agent_data.get(agent) {
            Some(AgentData::Intercom(i)) if i.groups.iter().any(|g| g.id == *id) => {
                let g = &i.groups[i.groups.iter().position(|g| g.id == *id).unwrap_or_default()];
                u.ops.push(Op::AddIntercomGroup { agent: *agent, name: g.name.clone() });
                skip(format!("the members of the intercom group “{}” (it comes back empty)", g.name));
            }
            _ => skip(format!("intercom group #{id}")),
        },
        Op::SetIntercomGroupMembers { agent, group, .. } | Op::SetIntercomRingType { agent, group, .. } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::Intercom(i)) => i.groups.iter().find(|g| g.name.trim().eq_ignore_ascii_case(group.trim())),
                _ => None,
            };
            match (op, was) {
                (Op::SetIntercomGroupMembers { .. }, Some(crate::agents::IntercomGroup { members: Some(m), .. })) => {
                    u.ops.push(Op::SetIntercomGroupMembers { agent: *agent, group: group.clone(), devices: m.clone() })
                }
                (Op::SetIntercomRingType { .. }, Some(g)) => {
                    u.ops.push(Op::SetIntercomRingType { agent: *agent, group: group.clone(), ring_type: g.ring_type.unwrap_or_default() })
                }
                _ => skip(format!("the intercom group “{}” (how it was isn't known)", group.trim())),
            }
        }
        Op::RenameIntercomGroup { agent, id, .. } => match b.agents.agent_data.get(agent) {
            Some(AgentData::Intercom(i)) if i.groups.iter().any(|g| g.id == *id) => {
                let g = &i.groups[i.groups.iter().position(|g| g.id == *id).unwrap_or_default()];
                u.ops.push(Op::RenameIntercomGroup { agent: *agent, id: *id, name: g.name.clone() });
            }
            _ => skip(format!("the name of intercom group #{id}")),
        },
        Op::SetIntercomTimeout { agent, seconds, before } => match before {
            Some(was) => u.ops.push(Op::SetIntercomTimeout { agent: *agent, seconds: *was, before: Some(*seconds) }),
            None => skip("the intercom answer timeout (its value before isn't known)".into()),
        },
        Op::IntercomSetting { change, .. } => skip(format!("{} (the earlier setting isn't kept)", change.describe().to_lowercase())),
        Op::AddMediaScene { agent, name: scene } => match new_record(b, a, *agent, scene) {
            Some(id) => u.ops.push(Op::RemoveMediaScene { agent: *agent, id }),
            None => skip(format!("the media scene “{}”", scene.trim())),
        },
        Op::ModifyMediaScene { agent, id, .. } | Op::RemoveMediaScene { agent, id } | Op::SetMediaSceneOptions { agent, id, .. } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::MediaScenes { scenes }) => scenes.iter().find(|x| x.id == *id),
                _ => None,
            };
            match (op, was) {
                (Op::ModifyMediaScene { .. }, Some(x)) => {
                    u.ops.push(Op::ModifyMediaScene { agent: *agent, id: *id, scene: crate::agents::MediaSceneSpec { name: x.name.clone(), rooms: x.rooms.clone() } })
                }
                (Op::SetMediaSceneOptions { .. }, Some(x)) => u.ops.push(Op::SetMediaSceneOptions {
                    agent: *agent,
                    id: *id,
                    options: crate::agents::MediaSceneOptions { always_active: x.always_active, discrete_volume: x.discrete_volume, initial_volume: x.initial_volume.clamp(0, 100) as u32 },
                }),
                (Op::RemoveMediaScene { .. }, Some(x)) => skip(format!("the media scene “{}” (add it again by hand)", x.name)),
                _ => skip(format!("media scene #{id}")),
            }
        }
        Op::SetAccess { change, user, .. } => skip(format!("{} (the earlier setting isn't kept)", change.describe(user).to_lowercase())),
        Op::IdentityUser { change, .. } => skip(change.describe().to_lowercase()),
        Op::UiFavorites { change, .. } => skip(change.describe().to_lowercase()),
        Op::SetTouchScreenUi { device, setting } => skip(format!("“{}” set to {} (the earlier setting isn't kept)", name(*device), setting.describe())),
        Op::SetMediaSessionVolume { agent, .. } => match b.agents.agent_data.get(agent) {
            Some(AgentData::MediaSessions(crate::agents::MediaSessions { upper_volume: Some(v), .. })) => {
                u.ops.push(Op::SetMediaSessionVolume { agent: *agent, upper_volume: *v })
            }
            _ => skip("the Media Sessions volume threshold (its value before isn't known)".into()),
        },
        Op::AddAnnouncement { agent, announcement, .. } => match new_record(b, a, *agent, &announcement.name) {
            Some(id) => u.ops.push(Op::RemoveAnnouncement { agent: *agent, id }),
            None => skip(format!("the announcement “{}”", announcement.name)),
        },
        Op::ModifyAnnouncement { agent, id, .. } | Op::RemoveAnnouncement { agent, id } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::Announcements { announcements }) => announcements.iter().find(|x| x.id == *id),
                _ => None,
            };
            match (was, op) {
                (Some(x), Op::ModifyAnnouncement { .. }) => {
                    u.ops.push(Op::ModifyAnnouncement { agent: *agent, id: *id, announcement: AnnouncementSpec::of(x), xml: String::new() })
                }
                (Some(x), _) => {
                    u.ops.push(Op::AddAnnouncement { agent: *agent, announcement: AnnouncementSpec::of(x), xml: String::new() });
                    if has_code(bp, *agent, &[*id, *id + crate::agents::ANNOUNCEMENT_COMPLETE]) {
                        skip(format!("the programming of the announcement “{}”", x.name));
                    }
                }
                (None, _) => skip(format!("announcement #{id}")),
            }
        }
        Op::AddWakeSleepRoom { agent, room } => {
            let old = wake_rooms(b.agents, *agent);
            match wake_rooms(a.agents, *agent).into_iter().find(|(id, r)| *r == *room && !old.iter().any(|(o, _)| o == id)) {
                Some((id, _)) => u.ops.push(Op::RemoveWakeSleepRoom { agent: *agent, id }),
                None => skip(format!("Wake/Sleep in “{}”", name(*room))),
            }
        }
        Op::ModifyWakeSleepRoom { agent, id, .. } => match b.agents.agent_data.get(agent) {
            Some(AgentData::WakeSleep { rooms }) if rooms.iter().any(|w| w.id == *id) => {
                let w = rooms.iter().find(|w| w.id == *id).unwrap();
                u.ops.push(Op::ModifyWakeSleepRoom { agent: *agent, id: *id, settings: w.settings.clone(), room: w.room });
            }
            _ => skip(format!("Wake/Sleep room #{id}")),
        },
        Op::RemoveWakeSleepRoom { .. } => skip("a Wake/Sleep room that was removed (add it again; its settings were lost)".into()),
        Op::AddPushNotification { agent, template } => match new_record(b, a, *agent, &template.name) {
            Some(id) => u.ops.push(Op::RemovePushNotification { agent: *agent, id }),
            None => skip(format!("the push notification “{}”", template.name)),
        },
        Op::ModifyPushNotification { agent, id, .. } | Op::RemovePushNotification { agent, id } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::Push { templates, .. }) => templates.iter().find(|t| t.id == *id),
                _ => None,
            };
            match (was, op) {
                (Some(t), Op::ModifyPushNotification { .. }) => u.ops.push(Op::ModifyPushNotification { agent: *agent, id: *id, template: t.spec.clone() }),
                (Some(t), _) => u.ops.push(Op::AddPushNotification { agent: *agent, template: t.spec.clone() }),
                (None, _) => skip(format!("push notification #{id}")),
            }
        }
        Op::AddEmailTemplate { agent, template } => match new_record(b, a, *agent, &template.name) {
            Some(id) => u.ops.push(Op::RemoveEmailTemplate { agent: *agent, id }),
            None => skip(format!("the email notification “{}”", template.name)),
        },
        Op::ModifyEmailTemplate { agent, id, .. } | Op::RemoveEmailTemplate { agent, id } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::Email { templates }) => templates.iter().find(|t| t.id == *id),
                _ => None,
            };
            match (was, op) {
                (Some(t), Op::ModifyEmailTemplate { .. }) => u.ops.push(Op::ModifyEmailTemplate { agent: *agent, id: *id, template: t.spec.clone() }),
                (Some(t), _) => u.ops.push(Op::AddEmailTemplate { agent: *agent, template: t.spec.clone() }),
                (None, _) => skip(format!("email notification #{id}")),
            }
        }
        Op::AddTimer { agent, timer } => match new_record(b, a, *agent, &timer.name) {
            Some(id) => u.ops.push(Op::RemoveTimer { agent: *agent, id }),
            None => skip(format!("the timer “{}”", timer.name)),
        },
        Op::ModifyTimer { agent, id, .. } | Op::RemoveTimer { agent, id } => {
            let was = match b.agents.agent_data.get(agent) {
                Some(AgentData::Timers { timers }) => timers.iter().find(|t| t.id == *id),
                _ => None,
            };
            match (was, op) {
                (Some(t), Op::ModifyTimer { .. }) => u.ops.push(Op::ModifyTimer { agent: *agent, id: *id, timer: t.spec.clone() }),
                // Nothing in programming used it, so a new id is as good.
                (Some(t), _) => u.ops.push(Op::AddTimer { agent: *agent, timer: t.spec.clone() }),
                (None, _) => skip(format!("timer #{id}")),
            }
        }
        Op::AddVariable { name: var, .. } => {
            let agent = crate::program::VARIABLES_AGENT;
            let had = |id: u32| bp.variables.iter().any(|v| v.device == agent && v.id == id);
            match a.project.variables.iter().find(|v| v.device == agent && !had(v.id) && crate::same_name(&v.name, var)) {
                Some(v) => u.ops.push(Op::RemoveVariable { id: v.id }),
                None => skip(format!("the variable “{var}”")),
            }
        }
        // Nothing used it when it went (removing it was refused), but it comes back with a new id.
        Op::RemoveVariable { id } => {
            let was = bp.variables.iter().find(|v| v.device == crate::program::VARIABLES_AGENT && v.id == *id);
            match was.and_then(|v| Some((v, crate::program::VariableKind::from_code(v.var_type)?))) {
                Some((v, kind)) => {
                    use crate::program::VariableKind::{Color, Device};
                    // Color and Device values aren't set when adding, and a value that fails
                    // today's check (an empty or out-of-range Number) can't be sent: both come
                    // back with the type's starting value instead.
                    let keep = !matches!(kind, Color | Device) && kind.initial_value(Some(&v.value)).is_ok();
                    if !keep && !v.value.is_empty() {
                        skip(format!("the value “{}” of the variable “{}” (it comes back as {})", v.value, v.name, kind.initial_value(None).ok().filter(|d| !d.is_empty()).map(|d| format!("“{d}”")).unwrap_or_else(|| "empty".into())));
                    }
                    skip(format!(
                        "the id of the variable “{}”: it comes back as a new variable, so a change that used #{id} can't be undone after this",
                        v.name
                    ));
                    u.ops.push(Op::AddVariable { name: v.name.clone(), r#type: kind, value: keep.then(|| v.value.clone()) });
                }
                None => skip(format!("variable #{id}")),
            }
        }
        Op::InstallDriver { filename, .. } => skip(format!("the driver file {filename} stays on the controller")),
        Op::RemoveDriverFile { filename } => skip(format!("deleting {filename} (install the file again to put it back)")),
        Op::AddWallpaper { name, .. } => skip(format!("the wallpaper {name} stays on the controller")),
        Op::RemoveWallpaper { name } => skip(format!("deleting wallpaper {name} (add the image again to put it back)")),
        Op::SetCameraSetting { camera, setting, value, before } => match before {
            Some(b) if !setting.is_secret() => {
                u.ops.push(Op::SetCameraSetting { camera: *camera, setting: *setting, value: b.clone(), before: Some(value.clone()) })
            }
            _ => skip(format!("the camera {} of “{}” (the old one isn't kept)", setting.label(), name(*camera))),
        },
        Op::SetProjectLocation { field, value, before } => match before {
            Some(b) => u.ops.push(Op::SetProjectLocation { field: *field, value: b.clone(), before: Some(value.clone()) }),
            None => skip(format!("the project's {} (the old one isn't kept)", field.label())),
        },
        Op::SetRoomWallpaper { room, agent, wallpaper, before } => {
            u.ops.push(Op::SetRoomWallpaper { room: *room, agent: *agent, wallpaper: before.clone(), before: wallpaper.clone() })
        }
        Op::UpdateDriver { filename, .. } => skip(format!("the update of {filename} (install the old file again to go back)")),
        Op::ZigbeeControl { .. } => skip("a Zigbee mesh action".into()),
        Op::MediaChannel { device, change } => match change.undo() {
            Some(back) => u.ops.push(Op::MediaChannel { device: *device, change: back }),
            None => skip(format!("a channel change on “{}” (what it was isn't known)", name(*device))),
        },
        Op::MediaScan { .. } => skip("a media scan setting or scan (set it again to change it)".into()),
        Op::CancelOsUpdate { .. } => skip("cancelling the OS update (start it again to go back)".into()),
        Op::KeypadButton { keypad, change: crate::keypad::KeypadChange::Add { button, .. } } => {
            u.ops.push(Op::KeypadButton { keypad: *keypad, change: crate::keypad::KeypadChange::Remove { button: *button } })
        }
        // The snapshot doesn't hold a keypad's buttons, so what a button was isn't known here.
        Op::KeypadButton { keypad, .. } => skip(format!("a button change on “{}” (set it back in its keypad settings)", name(*keypad))),
        Op::StartOsUpdate { release, .. } => skip(format!("the OS update to {release}")),
        Op::SetLogLevel { logger, .. } => skip(format!("the {logger} log level")),
        Op::RebootSecondary { device, .. } => skip(format!("rebooting “{}” (a reboot can't be taken back)", name(*device))),
        Op::ControllerAction { action } => skip(action.describe().to_lowercase()),
        Op::RelayEnrol { .. } => skip("the relay enrolment (unenrol the controller instead)".to_string()),
        Op::MqttPublish { topic, .. } => skip(format!("the message published on {topic} (a sent message can't be taken back)")),
        Op::BrokerTrust { trust } => u.ops.push(Op::BrokerTrust { trust: !trust }),
        Op::RelayUnenrol => skip("taking the controller out of the relay (enrol it again instead)".to_string()),
        Op::ControllerFile { change } => match change.undo() {
            Ok(back) => u.ops.push(Op::ControllerFile { change: back }),
            Err(why) => skip(why),
        },
        Op::ControllerShell { command, .. } => skip(format!("the shell command “{command}”")),
        Op::RunScript { device, .. } => skip(format!("running “{}” programming (it acted on the devices)", name(*device))),
        Op::LoadProject { label, .. } => skip(format!("loading {label} (load the restore point instead)")),
        Op::ClearProject => skip("clearing the project (load the restore point instead)".to_string()),
        Op::ZwaveControl { action, .. } => skip(action.describe().to_lowercase()),
        Op::ResetZigbeeCounters { .. } => skip("resetting the Zigbee node health counters".into()),
        // Put the list back as it was; one made by this change is emptied.
        Op::SetDiagnosticsIgnored { .. } => match crate::diagnostics_ignored(a.project) {
            (Some(id), _) => u.ops.push(Op::SetDiagnosticsIgnored { devices: crate::diagnostics_ignored(bp).1, variable: Some(id) }),
            (None, _) => skip("the diagnostics ignore list".into()),
        },
    }
}

/// Items the change added, as the top-level new items under where it added them.
fn removed_items(ops: &[Op], b: &State<'_>, a: &State<'_>) -> Vec<u32> {
    let mut out = Vec::new();
    for op in ops {
        let parent = match op {
            Op::AddDevice { room, .. } => *room,
            Op::AddRoom { floor, .. } => *floor,
            Op::AddLocation { parent, .. } => *parent,
            Op::AddAgent { project, .. } | Op::AddDriverAgent { project, .. } => match (*project, a.project.root) {
                (0, Some(root)) => root,
                (p, _) => p,
            },
            _ => continue,
        };
        let Some(p) = a.project.item(parent) else { continue };
        for c in &p.children {
            // Multiple operations can share the project root. Only undo matching additions.
            let Some(child) = a.project.item(*c) else { continue };
            let matches = match op {
                Op::AddDriverAgent { driver, .. } => child.kind == c4_project::ItemKind::Agent
                    && child.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(driver)),
                Op::AddAgent { kind, .. } => child.kind == c4_project::ItemKind::Agent
                    && child.driver.as_deref().and_then(crate::agents::AgentKind::from_driver) == Some(*kind),
                Op::AddLocation { kind, .. } => child.kind == kind.item_kind(),
                _ => true,
            };
            if matches && !b.project.items.contains_key(c) && !out.contains(c) {
                out.push(*c);
            }
        }
    }
    out
}

/// An AND/OR pair `id` was taken out with, when that's all that changed in its If's test: the
/// If, the AND/OR, the test, and the part that followed them (0 = they were at the end).
fn removed_part(before: Option<&[CodeItem]>, after: Option<&[CodeItem]>, id: u32) -> Option<(u32, crate::program::Joiner, CodeItem, u32)> {
    let (owner, at) = crate::program::find_part(before?, id)?;
    let pair = crate::program::part_pair(&owner.expression, at);
    let [op_id, test_id] = pair[..] else { return None };
    let now = crate::program::find(after?, owner.id)?;
    let left: Vec<u32> = owner.expression.iter().map(|x| x.id).filter(|x| !pair.contains(x)).collect();
    if now.expression.iter().map(|x| x.id).collect::<Vec<_>>() != left {
        return None;
    }
    let find = |x: u32| owner.expression.iter().position(|p| p.id == x);
    let joiner = crate::program::Joiner::of(&owner.expression[find(op_id)?])?;
    let test = owner.expression[find(test_id)?].clone();
    let next = owner.expression.get(find(test_id)? + 1).map(|x| x.id).unwrap_or(0);
    Some((owner.id, joiner, test, next))
}

fn all_ids(code: &[CodeItem]) -> BTreeSet<u32> {
    let mut v = Vec::new();
    crate::program::ids(code, &mut v);
    v.into_iter().collect()
}

/// New lines whose parent isn't new too (removing those takes their insides along).
fn new_tops(code: &[CodeItem], old: &BTreeSet<u32>, out: &mut Vec<u32>) {
    for (i, c) in code.iter().enumerate() {
        if old.contains(&c.id) {
            new_tops(&c.children, old, out);
        } else if !(c.kind == crate::program::kind::ELSE && i > 0 && !old.contains(&code[i - 1].id)) {
            // (An Else right after a new If goes when the If does.)
            out.push(c.id);
        }
    }
}

/// Where line `id` sits: its parent (0 = top level) and the line after it (0 = the end),
/// skipping the Else that travels with an If.
fn place(code: &[CodeItem], parent: u32, id: u32) -> Option<(u32, u32)> {
    if let Some(i) = code.iter().position(|c| c.id == id) {
        let mut next = i + 1;
        if code.get(next).is_some_and(|c| c.kind == crate::program::kind::ELSE) {
            next += 1;
        }
        return Some((parent, code.get(next).map(|c| c.id).unwrap_or(0)));
    }
    code.iter().find_map(|c| place(&c.children, c.id, id))
}

/// Where removed line `id` goes back: under its old parent, before the first line that followed
/// it (past an If's Else) and is still there. None when its parent is gone too.
fn restore_place(was: &[CodeItem], now: &[CodeItem], id: u32) -> Option<(u32, u32)> {
    fn siblings(code: &[CodeItem], parent: u32, id: u32) -> Option<(u32, &[CodeItem], usize)> {
        if let Some(i) = code.iter().position(|c| c.id == id) {
            return Some((parent, code, i));
        }
        code.iter().find_map(|c| siblings(&c.children, c.id, id))
    }
    let (parent, sib, i) = siblings(was, 0, id)?;
    if parent != 0 && crate::program::find(now, parent).is_none() {
        return None;
    }
    let mut next = i + 1;
    if sib[i].kind == crate::program::kind::CONDITIONAL && sib.get(next).is_some_and(|c| c.kind == crate::program::kind::ELSE) {
        next += 1;
    }
    let before = sib[next.min(sib.len())..].iter().map(|c| c.id).find(|x| crate::program::find(now, *x).is_some()).unwrap_or(0);
    Some((parent, before))
}

fn has_code(p: &Project, agent: u32, events: &[u32]) -> bool {
    events.iter().any(|e| p.programming.get(&event_key(agent, *e)).is_some_and(|c| !c.is_empty()))
}

fn new_schedule(b: &State<'_>, a: &State<'_>, agent: u32, name: &str) -> Option<u32> {
    let old: BTreeSet<u32> = b.agents.schedules.get(&agent).into_iter().flatten().map(|e| e.id).collect();
    a.agents.schedules.get(&agent)?.iter().find(|e| !old.contains(&e.id) && e.spec.name.trim().eq_ignore_ascii_case(name.trim())).map(|e| e.id)
}

/// The id of a record of `agent` named `name` that wasn't there before.
fn new_record(b: &State<'_>, a: &State<'_>, agent: u32, name: &str) -> Option<u32> {
    let ids = |s: &AgentState| -> Vec<(u32, String)> {
        match s.agent_data.get(&agent) {
            Some(AgentData::Lighting { scenes }) => scenes.iter().map(|x| (x.id, x.name.clone())).collect(),
            Some(AgentData::Announcements { announcements }) => announcements.iter().map(|x| (x.id, x.name.clone())).collect(),
            Some(AgentData::Push { templates, .. }) => templates.iter().map(|x| (x.id, x.spec.name.clone())).collect(),
            Some(AgentData::Email { templates }) => templates.iter().map(|x| (x.id, x.spec.name.clone())).collect(),
            Some(AgentData::Timers { timers }) => timers.iter().map(|x| (x.id, x.spec.name.clone())).collect(),
            Some(AgentData::Macros { macros, .. }) => macros.iter().map(|x| (x.id, x.name.clone())).collect(),
            Some(AgentData::MediaSessions(m)) => m.groups.iter().map(|x| (x.id, x.name.clone())).collect(),
            Some(AgentData::Intercom(i)) => i.groups.iter().map(|x| (x.id, x.name.clone())).collect(),
            Some(AgentData::MediaScenes { scenes }) => scenes.iter().map(|x| (x.id, x.name.clone())).collect(),
            _ => vec![],
        }
    };
    let old: BTreeSet<u32> = ids(b.agents).into_iter().map(|(id, _)| id).collect();
    ids(a.agents).into_iter().find(|(id, n)| !old.contains(id) && n.trim().eq_ignore_ascii_case(name.trim())).map(|(id, _)| id)
}

fn scene_of(s: &AgentState, agent: u32, scene: u32) -> Option<&crate::agents::LightingScene> {
    match s.agent_data.get(&agent) {
        Some(AgentData::Lighting { scenes }) => scenes.iter().find(|x| x.id == scene),
        _ => None,
    }
}

/// The id a new scene is predicted to get (the lowest free one, as `agent_ops` predicts).
pub fn free_scene_id(s: &AgentState, agent: u32) -> u32 {
    let used: BTreeSet<u32> = match s.agent_data.get(&agent) {
        Some(AgentData::Lighting { scenes }) => scenes.iter().map(|x| x.id).collect(),
        _ => BTreeSet::new(),
    };
    (0..).find(|i| !used.contains(i)).unwrap_or(0)
}

fn wake_rooms(s: &AgentState, agent: u32) -> Vec<(u32, u32)> {
    match s.agent_data.get(&agent) {
        Some(AgentData::WakeSleep { rooms }) => rooms.iter().map(|w| (w.id, w.room)).collect(),
        _ => vec![],
    }
}

fn set_light(agent: u32, scene: u32, light: u32, steps: Vec<crate::agents::LightStep>) -> Op {
    Op::SetSceneLight { agent, scene, light, steps, now: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{LightStep, LightingMember, LightingScene};
    use c4_project::{Item, ItemKind};
    use crate::LocationKind;

    fn project() -> Project {
        let mut p = Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap();
        for (id, name, kind, parent, driver) in [
            (7u32, "Advanced Lighting", ItemKind::Agent, None, "control4_agent_adv_lighting.c4i"),
            (900, "Lamp", ItemKind::Proxy, Some(11u32), "light_v2.c4i"),
            (901, "Pendant", ItemKind::Proxy, Some(11), "light_v2.c4i"),
            (902, "Driveway", ItemKind::Proxy, Some(11), "camera.c4i"),
        ] {
            p.items.insert(id, Item { id, name: name.into(), kind, parent, children: vec![], driver: Some(driver.into()), properties: Default::default() });
            if let Some(pp) = parent.and_then(|x| p.items.get_mut(&x)) {
                pp.children.push(id);
            }
        }
        p
    }

    fn step(level: u32) -> LightStep {
        LightStep { delay_ms: 0, level: Some(level), rate_ms: 1000, color: None }
    }

    fn agents() -> AgentState {
        let mut a = AgentState::default();
        let scene = LightingScene {
            id: 0,
            name: "Evening".into(),
            toggle_id: None,
            active: false,
            members: vec![
                LightingMember { device: 900, steps: vec![step(40)], ..Default::default() },
                LightingMember { device: 901, steps: vec![step(10)], ..Default::default() },
            ],
            ..Default::default()
        };
        a.agent_data.insert(7, AgentData::Lighting { scenes: vec![scene] });
        a
    }

    fn run(p: &mut Project, a: &mut AgentState, ops: &[Op]) {
        for op in ops {
            let mut op = op.clone();
            op.prepare(p, a);
            op.predict(p, a).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        }
    }

    /// Apply `ops`, then their undo; the project and agents are back where they started.
    fn round_trip(ops: &[Op]) -> Undo {
        let (p0, a0) = (project(), agents());
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, ops);
        let u = plan(ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        run(&mut p, &mut a, &u.ops);
        assert_eq!(p.items, p0.items, "items");
        assert_eq!(p.bindings, p0.bindings, "connections");
        // The address and status are Director's to resolve from the USN.
        let net = |p: &Project| p.network_bindings.iter().map(|n| (n.device, n.binding, n.uuid.clone(), n.search_type.clone())).collect::<Vec<_>>();
        assert_eq!(net(&p), net(&p0), "network");
        assert_eq!(p.programming, p0.programming, "programming");
        let names = |a: &AgentState| match a.agent_data.get(&7) {
            Some(AgentData::Lighting { scenes }) => scenes.iter().map(|s| (s.name.clone(), s.members.clone())).collect::<Vec<_>>(),
            _ => vec![],
        };
        assert_eq!(names(&a), names(&a0), "scenes");
        u
    }

    #[test]
    fn edits_go_back() {
        let u = round_trip(&[
            Op::RenameItem { id: 20, name: "Family TV".into() },
            Op::SetProperty { device: 20, name: "Debug Mode".into(), value: "On".into() },
            Op::MoveItem { id: 21, parent: 11, before: None },
            Op::RemoveConnection { consumer_device: 20, consumer_binding: 1000, class: "HDMI".into() },
            Op::RemoveNetworkBinding { device: 20, binding: 6001 },
        ]);
        assert!(u.not_undone.is_empty(), "{:?}", u.not_undone);
    }

    #[test]
    fn a_rooms_wallpaper_goes_back_to_what_it_was() {
        let (p0, a0) = (project(), agents());
        let (mut p, mut a) = (p0.clone(), a0.clone());
        let set = |w: &str, b: &str| Op::SetRoomWallpaper { room: 10, agent: 1, wallpaper: Some(w.into()), before: Some(b.into()) };
        let ops = [set("/media/wallpaper/onscreen/custom/beach.jpg", "/media/wallpaper/onscreen/default/3.0-l-ginkgo.jpg")];
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [set("/media/wallpaper/onscreen/default/3.0-l-ginkgo.jpg", "/media/wallpaper/onscreen/custom/beach.jpg")]);
    }

    #[test]
    fn a_camera_setting_goes_back_but_never_a_password() {
        use crate::camera::CameraSetting;
        let (p0, a0) = (project(), agents());
        let (mut p, mut a) = (p0.clone(), a0.clone());
        let port = |v: &str, b: &str| Op::SetCameraSetting { camera: 902, setting: CameraSetting::HttpPort, value: v.into(), before: Some(b.into()) };
        let pw = Op::SetCameraSetting { camera: 902, setting: CameraSetting::Password, value: "n3w-secret".into(), before: Some("0ld-secret".into()) };
        let ops = [port("8080", "80"), pw];
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [port("80", "8080")]);
        assert_eq!(u.not_undone.len(), 1);
        assert!(u.not_undone[0].contains("password") && !u.not_undone[0].contains("secret"), "{:?}", u.not_undone);
    }

    #[test]
    fn a_rooms_menu_settings_go_back_one_menu_at_a_time() {
        let (p0, a0) = (project(), agents());
        let (mut p, mut a) = (p0.clone(), a0.clone());
        // The Receiver is hidden in Watch; showing it everywhere and undoing hides it again.
        let ops = [Op::SetRoomVisibility { room: 10, list: crate::ROOM_LISTS_ALL.into(), device: 21, hidden: false }];
        run(&mut p, &mut a, &ops);
        assert!(!p.rooms[&10].lists["OrderedWatchList"][1].hidden);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [Op::SetRoomVisibility { room: 10, list: "OrderedWatchList".into(), device: 21, hidden: true }]);
        run(&mut p, &mut a, &u.ops);
        assert_eq!(p.rooms, p0.rooms);
    }

    #[test]
    fn added_things_are_removed() {
        let u = round_trip(&[
            Op::AddDevice { room: 11, name: "Apple TV".into(), driver: "apple_tv.c4z".into() },
            Op::AddRoom { floor: 4, name: "Den".into() },
            Op::AddLocation { parent: 3, kind: LocationKind::Floor, name: "Upstairs".into() },
        ]);
        assert_eq!(u.ops.iter().filter(|o| matches!(o, Op::RemoveItem { .. })).count(), 3);
    }

    #[test]
    fn undo_removes_only_the_added_agent() {
        let add = |file: &str| Op::AddDriverAgent { driver: file.into(), name: "Service".into(), project: 0, from_library: false };
        let ops = [
            add("sample.c4z"),
            Op::AddAgent { kind: crate::agents::AgentKind::Timer, name: "Timer".into(), project: 0 },
            Op::AddLocation { parent: 1, kind: LocationKind::Site, name: "Garden".into() },
        ];
        round_trip(&ops);
        let (p0, a0) = (project(), agents());
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let expected: BTreeSet<_> = p.items.keys().copied().filter(|id| !p0.items.contains_key(id)).collect();
        run(&mut p, &mut a, &[add("elsewhere.c4z")]);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        let removed: BTreeSet<_> = u.ops.iter().filter_map(|op| match op { Op::RemoveItem { id } => Some(*id), _ => None }).collect();
        assert_eq!(removed, expected);
    }

    #[test]
    fn scenes_go_back_even_when_removed() {
        round_trip(&[
            Op::AddLightingScene { agent: 7, name: "Morning".into() },
            Op::SetSceneLight { agent: 7, scene: 0, light: 900, steps: vec![step(100)], now: Default::default() },
            Op::RemoveSceneLight { agent: 7, scene: 0, light: 901 },
            Op::RenameLightingScene { agent: 7, scene: 0, name: "Late".into() },
        ]);
        round_trip(&[Op::RemoveLightingScene { agent: 7, scene: 0 }]);
    }

    #[test]
    fn a_scene_added_since_is_not_reused() {
        // Remove "Evening" (id 0); then someone adds "Party", which takes id 0.
        let (p0, a0) = (project(), agents());
        let ops = [Op::RemoveLightingScene { agent: 7, scene: 0 }];
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let after = a.clone();
        run(&mut p, &mut a, &[Op::AddLightingScene { agent: 7, name: "Party".into() }]);
        let u = plan_on(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &after }, &a);
        let lit: Vec<u32> = u.ops.iter().filter_map(|o| match o { Op::SetSceneLight { scene, .. } => Some(*scene), _ => None }).collect();
        assert_eq!(lit, [1, 1], "Evening's lights go to the id it will get now, not Party's");
        assert_eq!(free_scene_id(&a, 7), 1, "the id the approval predicts for the re-added scene");
        run(&mut p, &mut a, &u.ops);
    }

    #[test]
    fn programming_goes_back() {
        use crate::program::{Condition, Control};
        let on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        round_trip(&[
            Op::AddConditional { device: 20, event: 1, parent: 0, before: 1, r#loop: false, condition: on, display: "If NAME is on".into() },
            Op::AddElse { device: 20, event: 1, parent: 0, before: 1 },
            Op::AddControl { device: 20, event: 1, parent: 0, before: 0, control: Control::Delay { ms: 1000 } },
            Op::SetCodeEnabled { device: 20, event: 1, id: 2, enabled: false },
            Op::MoveCode { device: 20, event: 1, id: 1, parent: 0, before: 0 },
        ]);
    }

    /// A line changed in place is changed back (it kept its id); AND/OR parts added come out
    /// again, and a part taken out goes back where it was.
    #[test]
    fn compound_programming_goes_back() {
        use crate::program::{Condition, Joiner, LineSpec};
        let on = |target: u32| Condition::Device { target, name: "LOAD_ON".into(), logic: None, params: vec![] };
        // Before the change: If #3 "Receiver is on AND Receiver is on" (parts #4, #5).
        let (mut p0, a0) = (project(), agents());
        run(&mut p0, &mut a0.clone(), &[
            Op::AddConditional { device: 20, event: 1, parent: 0, before: 0, r#loop: false, condition: on(21), display: "If NAME is on".into() },
            Op::AddConditionPart { device: 20, event: 1, id: 3, before: 0, operator: Joiner::And, condition: on(21), display: "NAME is on".into() },
        ]);
        let back = |ops: &[Op]| -> (Project, Undo) {
            let (mut p, mut a) = (p0.clone(), a0.clone());
            run(&mut p, &mut a, ops);
            let u = plan(ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
            run(&mut p, &mut a, &u.ops);
            (p, u)
        };

        let off = Condition::Device { target: 21, name: "LOAD_OFF".into(), logic: None, params: vec![] };
        let (p, u) = back(&[
            Op::EditCode { device: 20, event: 1, id: 3, line: LineSpec::AddConditional { r#loop: false, condition: off, display: "If NAME is off".into() } },
            Op::EditCode { device: 20, event: 1, id: 4, line: LineSpec::Operator { operator: Joiner::Or } },
            Op::AddConditionPart { device: 20, event: 1, id: 3, before: 0, operator: Joiner::And, condition: on(20), display: "NAME is on".into() },
        ]);
        assert!(u.not_undone.is_empty(), "{:?}", u.not_undone);
        assert_eq!(p.programming, p0.programming);

        // Re-added parts get new ids from Director; the test reads the same again.
        let (p, u) = back(&[Op::RemoveConditionPart { device: 20, event: 1, id: 5, ids: vec![] }]);
        assert_eq!(
            u.ops,
            [Op::AddConditionPart { device: 20, event: 1, id: 3, before: 0, operator: Joiner::And, condition: on(21), display: "NAME is on".into() }]
        );
        let parts = |p: &Project| p.programming["20:1"][1].expression.iter().map(|x| (x.kind, x.device, x.display.clone(), x.cmdcond.clone())).collect::<Vec<_>>();
        assert_eq!(parts(&p), parts(&p0));
    }

    /// A removed line comes back as a copy, with what was inside it, its Else and its AND/OR
    /// parts, where it was (with new ids).
    #[test]
    fn removed_lines_go_back() {
        use crate::program::{Condition, Control, Joiner};
        let on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let (mut p0, a0) = (project(), agents());
        run(&mut p0, &mut a0.clone(), &[
            Op::AddConditional { device: 20, event: 1, parent: 0, before: 1, r#loop: false, condition: on.clone(), display: "If NAME is on".into() },
            Op::AddConditionPart { device: 20, event: 1, id: 3, before: 0, operator: Joiner::Or, condition: on.clone(), display: "NAME is on".into() },
            Op::AddControl { device: 20, event: 1, parent: 3, before: 0, control: Control::Delay { ms: 1000 } },
            Op::AddElse { device: 20, event: 1, parent: 0, before: 1 },
            Op::AddControl { device: 20, event: 1, parent: 7, before: 0, control: Control::Stop },
            Op::SetCodeEnabled { device: 20, event: 1, id: 6, enabled: false },
        ]);
        let shape = |p: &Project| {
            fn walk(code: &[CodeItem], p: &Project, out: &mut Vec<String>) {
                for c in code {
                    out.push(format!("{} {} {}", c.kind, crate::program::code_text(c, p), c.enabled));
                    walk(&c.children, p, out);
                }
            }
            let mut out = Vec::new();
            walk(&p.programming["20:1"], p, &mut out);
            out
        };
        let ops = [Op::RemoveCode { device: 20, event: 1, id: 3, parts: vec![] }];
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert!(u.not_undone.is_empty(), "{:?}", u.not_undone);
        assert!(matches!(&u.ops[..], [Op::CopyCode { parent: 0, before: 1, .. }]), "{:?}", u.ops);
        run(&mut p, &mut a, &u.ops);
        assert_eq!(shape(&p), shape(&p0));
        assert_eq!(shape(&p)[0], "2 If Receiver is on OR Receiver is on true");
    }

    #[test]
    fn project_variables_go_back() {
        use crate::program::VariableKind;
        let names = |p: &Project| p.variables.iter().filter(|v| v.device == 100001).map(|v| (v.name.clone(), v.var_type, v.value.clone())).collect::<Vec<_>>();
        let (p0, a0) = (project(), agents());
        let ops = [Op::AddVariable { name: "Count".into(), r#type: VariableKind::Number, value: Some("3".into()) }];
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let id = p.variables.iter().find(|v| v.name == "Count").unwrap().id;
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [Op::RemoveVariable { id }]);
        run(&mut p, &mut a, &u.ops);
        assert_eq!(names(&p), names(&p0));

        // Removed, it comes back with its type and value (and a new id).
        let ops = [Op::RemoveVariable { id }];
        let (p1, a1) = { let mut q = p0.clone(); let mut b = a0.clone(); run(&mut q, &mut b, &[Op::AddVariable { name: "Count".into(), r#type: VariableKind::Number, value: Some("3".into()) }]); (q, b) };
        let (mut p, mut a) = (p1.clone(), a1.clone());
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p1, agents: &a1 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [Op::AddVariable { name: "Count".into(), r#type: VariableKind::Number, value: Some("3".into()) }]);
        assert!(u.not_undone.iter().any(|n| n.contains("new variable") && n.contains(&format!("#{id}"))), "{:?}", u.not_undone);
        run(&mut p, &mut a, &u.ops);
        assert_eq!(names(&p), names(&p1));
    }

    #[test]
    fn a_removed_variable_whose_value_cant_be_sent_comes_back_with_the_default() {
        use crate::program::VariableKind;
        let undo_remove = |var_type: u32, value: &str| {
            let mut p0 = project();
            p0.variables.push(c4_project::Variable {
                device: 100001, id: 50, name: "V".into(), var_type, readonly: false, hidden: false, description: String::new(), value: value.into(),
            });
            let a0 = agents();
            let ops = [Op::RemoveVariable { id: 50 }];
            let (mut p, mut a) = (p0.clone(), a0.clone());
            run(&mut p, &mut a, &ops);
            let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
            run(&mut p, &mut a, &u.ops);
            u
        };
        // A Color's value isn't set when adding; an out-of-range Number can't be sent.
        for (t, kind, value, back) in [(15, VariableKind::Color, "255,0,0", None), (14, VariableKind::Device, "21", None), (2, VariableKind::Number, "1e99", None)] {
            let u = undo_remove(t, value);
            assert_eq!(u.ops, [Op::AddVariable { name: "V".into(), r#type: kind, value: back }]);
            assert!(u.not_undone.iter().any(|n| n.contains(&format!("“{value}”"))), "{:?}", u.not_undone);
        }
        let u = undo_remove(2, "12");
        assert_eq!(u.ops, [Op::AddVariable { name: "V".into(), r#type: VariableKind::Number, value: Some("12".into()) }]);
        assert!(!u.not_undone.iter().any(|n| n.contains("value")), "{:?}", u.not_undone);
    }

    #[test]
    fn removals_and_commands_are_reported() {
        let (p0, a0) = (project(), agents());
        let ops = [Op::RemoveItem { id: 21 }, Op::SendCommand { device: 20, command: "ON".into(), params: vec![] }];
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert!(u.ops.is_empty());
        assert_eq!(u.not_undone.len(), 2, "{:?}", u.not_undone);
    }

    #[test]
    fn an_added_keypad_button_is_removed_and_other_button_changes_are_reported() {
        use crate::keypad::KeypadChange;
        let (p0, a0) = (project(), agents());
        let add = KeypadChange::Add { button: 2, name: "Lamp".into(), slots: 1, led_behavior: None, on_color: None, off_color: None };
        let ops = [Op::KeypadButton { keypad: 20, change: add }, Op::KeypadButton { keypad: 20, change: KeypadChange::Remove { button: 0 } }];
        let (mut p, mut a) = (p0.clone(), a0.clone());
        run(&mut p, &mut a, &ops);
        let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
        assert_eq!(u.ops, [Op::KeypadButton { keypad: 20, change: KeypadChange::Remove { button: 2 } }]);
        assert_eq!(u.not_undone.len(), 1, "{:?}", u.not_undone);
    }

    #[test]
    fn timers_go_back() {
        use crate::agents::TimerSpec;
        let mut p0 = project();
        p0.items.insert(8, c4_project::Item { id: 8, name: "Timer".into(), kind: c4_project::ItemKind::Agent, parent: None, children: vec![], driver: Some("control4_agent_timer.c4i".into()), properties: Default::default() });
        let mut a0 = agents();
        a0.agent_data.insert(8, AgentData::Timers { timers: crate::agents::parse_timers(r#"<timers><timer name="Fan" id="1" timeval="5000" repeating="1" status="0"/></timers>"#) });
        let spec = |name: &str| TimerSpec { name: name.into(), interval_ms: 60_000, repeating: false };
        for op in [Op::AddTimer { agent: 8, timer: spec("Porch") }, Op::ModifyTimer { agent: 8, id: 1, timer: spec("Fan off") }, Op::RemoveTimer { agent: 8, id: 1 }] {
            let (mut p, mut a) = (p0.clone(), a0.clone());
            let ops = [op];
            run(&mut p, &mut a, &ops);
            assert_ne!(a.agent_data[&8], a0.agent_data[&8]);
            let u = plan(&ops, State { project: &p0, agents: &a0 }, State { project: &p, agents: &a });
            assert!(u.not_undone.is_empty(), "{:?}", u.not_undone);
            run(&mut p, &mut a, &u.ops);
            assert_eq!(a.agent_data[&8], a0.agent_data[&8]);
        }
    }
}
