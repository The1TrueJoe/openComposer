//! Virtual remotes for a room: what the room's own remotes are and keep (`room_remote_info`,
//! for the Remote dialog), and pressing a remote's button for a room by name (`room_remote`, for
//! assistants). What each button sends is `c4_project::remote`; a press goes out through `send_command`,
//! so it follows the same rules as any device command.

use std::sync::Arc;

use c4_project::Project;
use c4_project::ItemKind;
use c4_ops::CodeParam;
use c4_project::remote::{self, Model, RemoteSettings, Route};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{self, CommandArgs};
use crate::state::{App, AppError, AppResult};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoteInfoArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub room: u32,
}

/// The remotes bound to a room (their model and the settings an SR remote keeps) and the Custom
/// Buttons screens its navigators list, with each button's id. Read-only.
pub async fn room_remote_info(app: &Arc<App>, a: RemoteInfoArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    ensure_room(p, a.room)?;
    let mut remotes = vec![];
    for it in p.items.values().filter(|i| i.parent == Some(a.room)) {
        let Some(model) = it.driver.as_deref().and_then(Model::from_driver) else { continue };
        // Only SR remotes keep settings here; a failed read leaves them unknown.
        let settings = match model {
            Model::Sr250 | Model::Sr260 => s.director.item_state(it.id).await.ok().flatten().map(|st| RemoteSettings::parse(&st)).unwrap_or_default(),
            _ => RemoteSettings::default(),
        };
        remotes.push(json!({ "id": it.id, "name": it.name, "driver": it.driver, "model": model, "settings": settings }));
    }
    let agent = p.items.values().find(|i| i.driver.as_deref().is_some_and(c4_project::navigator::is_button_agent));
    let screens = match agent {
        Some(ag) => match s.director.agent_read(ag.id, "GET_ALL_SCREENS", &[]).await {
            Ok(xml) => remote::room_screens(c4_project::navigator::parse_screens(&xml), a.room),
            Err(_) => vec![],
        },
        None => vec![],
    };
    // Each screen's named buttons, with the id PRESS_BUTTON takes.
    let screens: Vec<Value> = screens
        .iter()
        .map(|sc| {
            let buttons: Vec<Value> = sc.buttons.iter().filter(|b| !b.name.trim().is_empty()).map(|b| json!({ "id": b.id, "name": b.name })).collect();
            json!({ "id": sc.id, "room": sc.room, "name": sc.name, "buttons": buttons })
        })
        .collect();
    Ok(json!({
        "room": a.room,
        "remotes": remotes,
        "custom_buttons": { "agent": agent.map(|i| json!({ "id": i.id, "name": i.name })), "screens": screens },
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RoomRemoteArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The room, by id or name.
    pub room: String,
    /// The button: room_off, watch, listen, volume_up, volume_down, mute, up, down, left, right,
    /// ok, back, menu, guide, info, prev, page_up, page_down, channel_up, channel_down, play,
    /// pause, stop, rewind, fast_forward, skip_back, skip_forward, record, dvr, control4, red,
    /// green, yellow, blue, custom_1, custom_2, custom_3, star, pound, dash or a digit 0-9.
    /// Labels as printed on the remote (Vol+, CNCL, Select) work too.
    pub button: String,
    /// For watch and listen: the source to select, by id or name (one of the room's Watch or
    /// Listen sources, see room_navigator). Without it the room picks its last one.
    #[serde(default)]
    pub source: Option<String>,
}

/// Press a remote button for a room, as a Control4 remote bound to it would: the command goes to
/// the room, which passes playback, navigation, channel and number keys on to its selected source.
pub async fn room_remote(app: &Arc<App>, a: RoomRemoteArgs, source: &str) -> AppResult<Value> {
    let key = remote::key(&a.button).ok_or_else(|| {
        AppError::Other(format!(
            "no remote button called “{}”; use one of {}",
            a.button,
            remote::KEYS.iter().map(|k| k.button).collect::<Vec<_>>().join(", ")
        ))
    })?;
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let room_id = find_room(p, &a.room)?;
    let mut params = vec![];
    let mut command = key.command;
    if let (Route::Select, Some(want)) = (key.route, a.source.as_deref()) {
        let id = find_source(p, want)?;
        command = if key.button == "watch" { "SELECT_VIDEO_DEVICE" } else { "SELECT_AUDIO_DEVICE" };
        params.push(CodeParam {
            name: "deviceid".into(),
            r#type: "INTEGER".into(),
            value: id.to_string(),
        });
    }
    let args = CommandArgs {
        director: a.director,
        device: room_id,
        command: command.into(),
        params,
        mute_seconds: None,
        watch_seconds: None,
        watch_devices: vec![],
    };
    let mut out = actions::send_command(app, args, source).await?;
    out["room"] = json!(room_id);
    out["command"] = json!(command);
    match key.route {
        Route::Forwarded => out["note"] = json!("The room passes this on to the source it has selected; a source that doesn't take it ignores it."),
        Route::Event => out["note"] = json!("This only fires the room's event of that name: it does what the room's programming for it does."),
        _ => {}
    }
    Ok(out)
}

fn ensure_room(p: &Project, id: u32) -> AppResult<()> {
    match p.items.get(&id) {
        Some(i) if i.kind == ItemKind::Room => Ok(()),
        Some(i) => Err(AppError::Other(format!("#{id} ({}) isn't a room", i.name))),
        None => Err(AppError::Other(format!("there's no item #{id} in this project"))),
    }
}

/// A room by id or by its name (case ignored); a name two rooms share is refused.
fn find_room(p: &Project, room: &str) -> AppResult<u32> {
    if let Ok(id) = room.trim().parse::<u32>() {
        ensure_room(p, id)?;
        return Ok(id);
    }
    let hits: Vec<_> = p.items.values().filter(|i| i.kind == ItemKind::Room && i.name.trim().eq_ignore_ascii_case(room.trim())).collect();
    match hits.as_slice() {
        [one] => Ok(one.id),
        [] => Err(AppError::Other(format!("no room called “{room}”"))),
        many => Err(AppError::Other(format!(
            "more than one room is called “{room}”: use its id ({})",
            many.iter().map(|i| i.id.to_string()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// A source by id or name: a proxy by that name, or the proxy of a device by that name.
fn find_source(p: &Project, want: &str) -> AppResult<u32> {
    if let Ok(id) = want.trim().parse::<u32>() {
        return p.items.contains_key(&id).then_some(id).ok_or_else(|| AppError::Other(format!("there's no item #{id} in this project")));
    }
    let named = |i: &&c4_project::Item| p.name_of(i.id).trim().eq_ignore_ascii_case(want.trim()) || i.name.trim().eq_ignore_ascii_case(want.trim());
    let proxies: Vec<u32> = p.items.values().filter(|i| i.kind == ItemKind::Proxy).filter(&named).map(|i| i.id).collect();
    let devices: Vec<u32> = p
        .items
        .values()
        .filter(|i| i.kind == ItemKind::Device)
        .filter(&named)
        .filter_map(|i| p.sole_proxy(i.id).map(|x| x.id))
        .collect();
    let mut all = [proxies, devices].concat();
    all.sort_unstable();
    all.dedup();
    match all.as_slice() {
        [one] => Ok(*one),
        [] => Err(AppError::Other(format!("no source called “{want}”"))),
        many => Err(AppError::Other(format!(
            "more than one source is called “{want}”: use its id ({})",
            many.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
        ))),
    }
}
