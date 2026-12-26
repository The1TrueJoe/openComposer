//! Navigator tools beyond a room's show/hide switches: copying one room's menus to others
//! (Composer's "Apply To"), Refresh Navigators, favorites (read, and Composer's add and reset
//! for every room) and the Custom Buttons agent.
//!
//! Reads come from the project, the agent and the controller's web API; every change is an
//! `Op` proposed through approvals. The rules themselves (what a copy changes, what a favorite or
//! a Custom Buttons menu may hold) are in `c4_project::navigator`.

use std::collections::BTreeSet;
use std::sync::Arc;

use c4_project::ItemKind;
use c4_project::navigator::{self, MAX_BUTTONS, MAX_MENUS};
use c4_ops::Op;
use c4_project::Project;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{DirectorArg, outcome};
use crate::approvals;
use crate::state::{App, AppError, AppResult};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CopyNavigatorArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The room whose menus are copied.
    pub room: u32,
    /// Rooms to copy them to. A floor, building, site or the project stands for every room in it.
    pub rooms: Vec<u32>,
    /// Menus to copy, as room_navigator names them (`OrderedWatchList`…); empty copies every menu.
    #[serde(default)]
    pub lists: Vec<String>,
    /// Copy the display order too. openComposer can't send a menu's order yet, so a copy that
    /// would change one is refused until it is captured.
    #[serde(default)]
    pub order: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Rooms `ids` stand for: a room itself, or every room under a floor, building, site or the
/// project, in project order, without `except`.
fn rooms_of(p: &Project, ids: &[u32], except: u32) -> AppResult<Vec<u32>> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for id in ids {
        let it = p.item(*id).ok_or_else(|| AppError::Other(format!("no item #{id} in this project")))?;
        let found: Vec<u32> = match it.kind {
            ItemKind::Room => vec![*id],
            ItemKind::Floor | ItemKind::Building | ItemKind::Site | ItemKind::Project => {
                p.subtree(*id).into_iter().filter(|c| p.item(*c).is_some_and(|i| i.kind == ItemKind::Room)).collect()
            }
            _ => return Err(AppError::Other(format!("#{id} “{}” is a {}; give rooms, floors, buildings or the project", it.name, it.kind.label()))),
        };
        out.extend(found.into_iter().filter(|r| *r != except && seen.insert(*r)));
    }
    Ok(out)
}

/// The ops that copy `from`'s menus onto `targets`, and the rooms skipped because Director has
/// stored no menus for them yet.
pub fn copy_ops(p: &Project, from: u32, targets: &[u32], lists: &[String], order: bool) -> (Vec<Op>, Vec<u32>) {
    let (mut ops, mut skipped) = (Vec::new(), Vec::new());
    let Some(src) = p.rooms.get(&from) else { return (ops, targets.to_vec()) };
    for t in targets {
        let Some(dst) = p.rooms.get(t) else {
            skipped.push(*t);
            continue;
        };
        for copy in navigator::copy_lists(src, dst, lists, |d| p.name_of(d)) {
            for (device, hidden) in &copy.visibility {
                ops.push(Op::SetRoomVisibility { room: *t, list: copy.list.clone(), device: *device, hidden: *hidden });
            }
            if let (true, Some(devices)) = (order, copy.order) {
                ops.push(Op::SetRoomMenuOrder { room: *t, list: copy.list, devices, hidden: vec![] });
            }
        }
    }
    (ops, skipped)
}

/// Copy one room's navigator menus to other rooms in one approval, as Composer's "Apply To"
/// does: each device both rooms list takes the room's shown/hidden setting (and, with `order`,
/// its place in the menu).
pub async fn copy_room_navigator(app: &Arc<App>, a: CopyNavigatorArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let from = p.item(a.room).filter(|i| i.kind == ItemKind::Room).ok_or_else(|| AppError::Other(format!("#{} isn't a room in this project", a.room)))?;
    let Some(stored) = p.rooms.get(&a.room) else {
        return Err(AppError::Other(format!("Director hasn't stored menus for “{}” yet, so there is nothing to copy", from.name)));
    };
    if let Some(bad) = a.lists.iter().find(|l| !stored.lists.contains_key(*l)) {
        return Err(AppError::Other(format!("“{}” has no {bad} menu; room_navigator lists its menus", from.name)));
    }
    let targets = rooms_of(p, &a.rooms, a.room)?;
    if targets.is_empty() {
        return Err(AppError::Other("give at least one other room to copy to".into()));
    }
    let (ops, skipped) = copy_ops(p, a.room, &targets, &a.lists, a.order);
    let skipped: Vec<Value> = skipped.iter().map(|r| json!({ "id": r, "name": p.name_of(*r) })).collect();
    if ops.is_empty() {
        return Ok(json!({ "status": "unchanged", "message": format!("Those rooms' menus already match “{}”.", from.name), "skipped": skipped }));
    }
    let reason = a.reason.or_else(|| Some(format!("Copy “{}”'s navigator menus to {} room{}", from.name, targets.len(), if targets.len() == 1 { "" } else { "s" })));
    let r = approvals::propose(app, a.director.as_deref(), ops, reason, source).await?;
    let mut out = outcome(&r);
    out["skipped"] = json!(skipped);
    Ok(out)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RefreshArgs {
    #[serde(default)]
    pub director: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Have every navigator load its configuration again (Composer's File > Refresh Navigators).
/// Needs approval; changes no project data.
pub async fn refresh_navigators(app: &Arc<App>, a: RefreshArgs, source: &str) -> AppResult<Value> {
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::RefreshNavigators], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct FavoritesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only this room's favorites.
    #[serde(default)]
    pub room: Option<u32>,
}

/// What a favorite that isn't a device opens, in words.
fn target_label(t: &str) -> String {
    match t {
        "wakeup" => "Wake up".into(),
        "goodnight" => "Good night".into(),
        "scenes" => "Lighting scene".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// The navigators' favorites, room by room in the controller's order: each one's id, room, path
/// (a device, a room menu or a scene), menu, and a name (the device's, or what it opens).
/// Favorites are kept per user; `users` lists who has some (for clearing one user's).
pub async fn favorites(app: &Arc<App>, a: FavoritesArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let raw = b.favorites().await.map_err(|e| AppError::Other(e.to_string()))?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let list: Vec<Value> = navigator::parse_favorites(&raw)
        .into_iter()
        .filter(|f| a.room.is_none_or(|r| r == f.room))
        .map(|f| {
            let item = f.pin().map(|(_, i)| i);
            let name = item.map(|i| p.name_of(i)).unwrap_or_else(|| target_label(f.target()));
            let mut v = serde_json::to_value(&f).unwrap_or_default();
            v["name"] = json!(name);
            v["room_name"] = json!(p.name_of(f.room));
            v["item"] = json!(item);
            v
        })
        .collect();
    let mut users: Vec<&str> = raw.get("favorites").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.get("username")?.as_str()).collect();
    users.sort_unstable();
    users.dedup();
    Ok(json!({ "favorites": list, "users": users }))
}

/// The project's UI Configuration agent, which adds and resets favorites for every room.
fn ui_configuration_agent(p: &Project) -> AppResult<u32> {
    p.items
        .values()
        .find(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(c4_ops::user_access::UI_CONFIGURATION_DRIVER)))
        .map(|i| i.id)
        .ok_or_else(|| AppError::Other("this project has no UI Configuration agent, which keeps the navigators' favorites".into()))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdateFavoritesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Experiences to add as favorites: custom_buttons, services, history, goodnight, wakeup,
    /// intercom, security, comfort, shades, lights, listen, watch. Empty adds all of them.
    #[serde(default)]
    pub experiences: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Add experience favorites (Watch, Lights…) to every room they apply to, as Composer's
/// Update Favorites does. One approval; there's no undo.
pub async fn update_favorites(app: &Arc<App>, a: UpdateFavoritesArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let agent = ui_configuration_agent(&s.snapshot(false).await?.project)?;
    let change = c4_ops::user_access::FavoritesChange::AddExperiences { experiences: a.experiences };
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::UiFavorites { agent, change }], a.reason, source).await?;
    Ok(outcome(&r))
}

/// Clear every user's favorites and put each room's navigator icons back to its defaults, as
/// Composer's Reset Favorites does. One approval; can't be undone.
pub async fn reset_favorites(app: &Arc<App>, a: RefreshArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let agent = ui_configuration_agent(&s.snapshot(false).await?.project)?;
    let op = Op::UiFavorites { agent, change: c4_ops::user_access::FavoritesChange::Reset };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClearUserFavoritesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The user whose favorites go, in every room: `primaryuser` (the default) or a user
    /// `favorites` lists.
    pub username: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Clear one user's favorites in every room (the Identity agent's `CLEAR_LOCATION_FAVORITES`).
/// One approval; can't be undone.
pub async fn clear_user_favorites(app: &Arc<App>, a: ClearUserFavoritesArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let agent = snap
        .project
        .items
        .values()
        .find(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("control4_agent_identity.c4i")))
        .map(|i| i.id)
        .ok_or_else(|| AppError::Other("this project has no Identity agent, which keeps each user's favorites".into()))?;
    let change = c4_ops::user_access::IdentityChange::ClearFavorites { username: a.username };
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::IdentityUser { agent, change }], a.reason, source).await?;
    Ok(outcome(&r))
}

/// The project's Custom Buttons agent, if it has one.
fn button_agent(p: &Project) -> Option<(u32, String)> {
    p.items.values().find(|i| i.driver.as_deref().is_some_and(navigator::is_button_agent)).map(|i| (i.id, i.name.clone()))
}

/// The Custom Buttons agent: its id, its menus as it lists them (each button with its Press and
/// Release event for programming) and the limits.
pub async fn custom_buttons(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let limits = json!({ "menus": MAX_MENUS, "buttons": MAX_BUTTONS, "name": navigator::MAX_NAME });
    let Some((id, name)) = button_agent(p) else {
        return Ok(json!({ "agent": null, "menus": [], "readable": false, "limits": limits }));
    };
    let Ok(reply) = s.director.agent_read(id, "GET_ALL_SCREENS", &[]).await else {
        return Ok(json!({ "agent": { "id": id, "name": name }, "menus": [], "readable": false, "limits": limits }));
    };
    let menus: Vec<Value> = navigator::parse_screens(&reply)
        .iter()
        .map(|sc| {
            let m = sc.menu();
            let buttons: Vec<Value> = sc.buttons.iter().map(|b| json!({ "id": b.id, "name": b.name, "slot": b.title, "press_event": b.id, "release_event": b.id + 1 })).collect();
            json!({ "room": m.room, "name": m.name, "buttons": m.buttons, "place": sc.id, "events": buttons,
                "room_name": m.room.map(|r| p.name_of(r)) })
        })
        .collect();
    Ok(json!({ "agent": { "id": id, "name": name }, "menus": menus, "readable": true, "limits": limits }))
}

/// Fills in the Custom Buttons ops' menus from what the agent lists, in batch order: where a
/// new menu goes and its button ids, and what a changed or removed one is now.
pub async fn resolve_button_menus(d: &c4_director::Director, ops: &mut [Op]) -> Result<(), String> {
    let mut lists: std::collections::BTreeMap<u32, Vec<navigator::Screen>> = Default::default();
    for op in ops.iter_mut() {
        let agent = match op {
            Op::AddButtonMenu { agent, .. } | Op::ModifyButtonMenu { agent, .. } | Op::RemoveButtonMenu { agent, .. } => *agent,
            _ => continue,
        };
        if !lists.contains_key(&agent) {
            let Ok(reply) = d.agent_read(agent, "GET_ALL_SCREENS", &[]).await else { continue };
            lists.insert(agent, navigator::parse_screens(&reply));
        }
        let screens = lists.get_mut(&agent).expect("read above");
        let find = |screens: &[navigator::Screen], room: Option<u32>, name: &str| {
            screens.iter().find(|s| s.is(room, name)).cloned().ok_or_else(|| {
                let at = room.map_or_else(|| "for every room".to_string(), |r| format!("in room #{r}"));
                format!("there is no Custom Buttons menu “{}” {at}; custom_buttons lists them", name.trim())
            })
        };
        match op {
            Op::AddButtonMenu { menu, screen, .. } => {
                let s = navigator::new_screen(screens, menu)?;
                screens.push(s.clone());
                *screen = Some(s);
            }
            Op::ModifyButtonMenu { room, name, menu, screens: pair, .. } => {
                let was = find(screens, *room, name)?;
                let now = navigator::edited_screen(screens, &was, menu)?;
                screens.retain(|s| *s != was);
                screens.push(now.clone());
                *pair = Some((was, now));
            }
            Op::RemoveButtonMenu { room, name, was, .. } => {
                let s = find(screens, *room, name)?;
                screens.retain(|x| *x != s);
                *was = Some(s);
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../../crates/c4-project/tests/fixtures/sample-project.xml");

    #[test]
    fn apply_to_turns_into_visibility_changes_and_skips_rooms_without_menus() {
        let mut p = Project::parse(SAMPLE).unwrap();
        // Kitchen (11) lists the same Watch devices, both shown.
        let mut kitchen = p.rooms[&10].clone();
        for e in kitchen.lists.values_mut().flatten() {
            e.hidden = false;
        }
        p.rooms.insert(11, kitchen);
        let (ops, skipped) = copy_ops(&p, 10, &[11], &[], false);
        assert_eq!(ops, [Op::SetRoomVisibility { room: 11, list: "OrderedWatchList".into(), device: 21, hidden: true }]);
        assert!(skipped.is_empty());
        p.rooms.remove(&11);
        let (ops, skipped) = copy_ops(&p, 10, &[11], &[], true);
        assert!(ops.is_empty() && skipped == [11], "no stored menus: nothing to copy onto");
        assert_eq!(rooms_of(&p, &[10, 11, 11], 10).unwrap(), [11], "the source and repeats drop out");
        assert!(rooms_of(&p, &[20], 10).is_err(), "a device isn't a room");
    }
}
