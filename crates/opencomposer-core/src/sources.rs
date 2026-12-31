//! A room's sources and what can be picked in them (apps, channels, stations, favorites), the
//! artwork navigators show for them, and picking one the way a navigator does.

use std::sync::Arc;
use std::time::Duration;

use c4_sources::art::ArtRef;
use c4_sources::cache::{ArtCache, Cached};
use c4_sources::content::{self, Content, Menu, Source, Step};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{self, CommandArgs};
use crate::state::{App, AppError, AppResult};
use crate::views;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SourceContentArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A room: every Watch and Listen source its navigators show, with steps that pick in it.
    #[serde(default)]
    pub room: Option<u32>,
    /// One source (device or proxy). With `room`, the steps pick it in that room.
    #[serde(default)]
    pub device: Option<u32>,
    /// Read tuners' channel lists (default true).
    #[serde(default)]
    pub channels: Option<bool>,
}

const CHANNEL_READ: Duration = Duration::from_secs(20);

fn other(e: impl std::fmt::Display) -> AppError {
    AppError::Other(e.to_string())
}

/// The menu a room lists an item in (Watch when it lists it in neither).
fn menu_in(p: &c4_project::Project, room: Option<u32>, id: u32) -> Menu {
    let listed = |list: &str| {
        room.and_then(|r| p.rooms.get(&r))
            .and_then(|l| l.lists.get(list))
            .is_some_and(|e| e.iter().any(|e| e.device == id))
    };
    if !listed("OrderedWatchList") && listed("OrderedListenList") {
        Menu::Listen
    } else {
        Menu::Watch
    }
}

fn ensure_room(p: &c4_project::Project, room: u32) -> AppResult<()> {
    match p.item(room) {
        Some(i) if i.kind == c4_project::ItemKind::Room => Ok(()),
        Some(i) => Err(AppError::Other(format!(
            "#{room} ({}) isn't a room",
            i.name
        ))),
        None => Err(AppError::Other(format!(
            "there's no item #{room} in this project"
        ))),
    }
}

/// Sources with their apps, channels and stations, and the room's favorites. Read-only.
pub async fn list_source_content(app: &Arc<App>, a: SourceContentArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let p = &snap.project;
    if let Some(r) = a.room {
        ensure_room(p, r)?;
    }
    let mut sources: Vec<Source> = match (a.room, a.device) {
        (_, Some(d)) => {
            if p.item(d).is_none() {
                return Err(AppError::Other(format!(
                    "there's no item #{d} in this project"
                )));
            }
            vec![content::source(p, &cat, a.room, menu_in(p, a.room, d), d)]
        }
        (Some(r), None) => content::room_sources(p, &cat, r),
        (None, None) => return Err(AppError::Other("pass a room, a device, or both".into())),
    };
    let mut notes: Vec<String> = vec![];
    if a.channels.unwrap_or(true) {
        for src in sources.iter_mut() {
            let list = views::tuner(p, &cat, src.id)
                .map(|t| t.0)
                .or(src.tuner.then_some(src.id));
            let Some(tuner) = list else { continue };
            src.tuner = true;
            match tokio::time::timeout(CHANNEL_READ, s.director.channels(tuner)).await {
                Ok(Ok(list)) => src
                    .content
                    .extend(content::channels(&list, a.room, src.menu, tuner)),
                Ok(Err(e)) => notes.push(format!("{}: couldn't read its channels ({e})", src.name)),
                Err(_) => notes.push(format!(
                    "{}: its channel list didn't come back in time",
                    src.name
                )),
            }
        }
    }
    if sources.iter().any(|s| !s.browse.is_empty()) {
        notes.push("A media service's own screens (browse) are filled by the device when a navigator opens them, so their items aren't listed here.".into());
    }
    let mut favorites: Vec<Content> = vec![];
    if let (Some(room), None) = (a.room, a.device) {
        match app.broker(&s).await {
            Ok(b) => match b.favorites().await {
                Ok(v) => {
                    favorites = content::favorites(
                        p,
                        &cat,
                        room,
                        &c4_project::navigator::parse_favorites(&v),
                        &sources,
                    )
                }
                Err(e) => notes.push(format!("Favorites weren't read: {e}")),
            },
            Err(e) => notes.push(format!("Favorites weren't read: {e}")),
        }
    }
    Ok(json!({ "room": a.room, "sources": sources, "favorites": favorites, "notes": notes }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SourceArtworkArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// An `artwork` key from list_source_content (`driver:…`, `controller:…`, `url:…`).
    #[serde(default)]
    pub art: Option<String>,
    /// Or an item: the picture navigators show for it.
    #[serde(default)]
    pub item: Option<u32>,
    /// Also return the picture as a data URL (default false: only where it was saved).
    #[serde(default)]
    pub inline: Option<bool>,
}

fn cache(app: &App) -> ArtCache {
    ArtCache::new(
        app.paths.data.join("artwork"),
        ArtCache::TOTAL,
        ArtCache::ITEM,
    )
}

async fn fetch(
    app: &Arc<App>,
    s: &crate::state::Session,
    art: &ArtRef,
    max: u64,
) -> AppResult<Vec<u8>> {
    match art {
        ArtRef::Driver { stem, path } => {
            let (_, body) = crate::webui::www_file(app, &s.id, stem, path)
                .await
                .ok_or_else(|| {
                    AppError::Other(format!(
                        "{stem}'s package has no www/{path}, or the package couldn't be had"
                    ))
                })?;
            Ok(body.to_vec())
        }
        ArtRef::Controller(path) => {
            let b = app.broker(s).await?;
            Ok(b.get_file(path, "the picture").await.map_err(other)?.1)
        }
        ArtRef::Url(u) => {
            let url = c4_sources::fetch::check_url(u).map_err(other)?;
            tokio::time::timeout(
                Duration::from_secs(15),
                c4_sources::fetch::fetch_image(&app.http, &url, max),
            )
            .await
            .map_err(|_| AppError::Other("the picture didn't come back in time".into()))?
            .map_err(other)
        }
    }
}

/// A picture for a source or its content, saved in openComposer's artwork cache. Returns where
/// it was saved, its type and size; the bytes only with `inline`. Read-only.
pub async fn source_artwork(app: &Arc<App>, a: SourceArtworkArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let key = match (a.art.as_deref(), a.item) {
        (Some(k), _) => k.to_string(),
        (None, Some(id)) => {
            let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
            match content::artwork_key(&snap.project, &cat, id) {
                Some(k) => k,
                None => return Ok(json!({ "item": id, "art": null })),
            }
        }
        (None, None) => {
            return Err(AppError::Other(
                "pass art (a key from list_source_content) or item".into(),
            ));
        }
    };
    let art =
        ArtRef::parse(&key).ok_or_else(|| other(c4_sources::ArtError::BadRef(key.clone())))?;
    let c = cache(app);
    // Per controller: two can have different versions of a driver.
    let cache_key = match &art {
        ArtRef::Url(_) => key.clone(),
        _ => format!("{}|{key}", s.id),
    };
    let got: Cached = match c.get(&cache_key) {
        Some(hit) => hit,
        None => {
            let bytes = fetch(app, &s, &art, c.max_item()).await?;
            c.put(&cache_key, &bytes).map_err(other)?
        }
    };
    let mut out = json!({ "item": a.item, "art": key, "path": got.path, "mime": got.mime, "bytes": got.bytes });
    if a.inline.unwrap_or(false) {
        use base64::Engine as _;
        let raw = std::fs::read(&got.path).map_err(other)?;
        out["data_url"] = json!(format!(
            "data:{};base64,{}",
            got.mime,
            base64::engine::general_purpose::STANDARD.encode(raw)
        ));
    }
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlaySourceArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The room to play in.
    pub room: u32,
    /// The source (a device or proxy the room lists, or a minidriver's proxy).
    pub source: u32,
    /// What to pick in it: a content `key` from list_source_content (`app:21`, `channel:5`,
    /// `favorite:21`). Omit to just select the source.
    #[serde(default)]
    pub content: Option<String>,
}

/// Pick a source, or an app, channel or station in it, as a navigator does: the room selects
/// it, then a tuner is tuned. Device commands, sent at once like send_command.
pub async fn play_source_content(
    app: &Arc<App>,
    a: PlaySourceArgs,
    source: &str,
) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let p = &snap.project;
    ensure_room(p, a.room)?;
    if p.item(a.source).is_none() {
        return Err(AppError::Other(format!(
            "there's no item #{} in this project",
            a.source
        )));
    }
    let menu = menu_in(p, Some(a.room), a.source);
    let steps: Vec<Step> = match a.content.as_deref() {
        None => vec![Step {
            device: a.room,
            command: menu.select_command().into(),
            params: vec![content::StepParam {
                name: "deviceid".into(),
                kind: "INTEGER".into(),
                value: a.source.to_string(),
            }],
        }],
        Some(key) => {
            let mut src = content::source(p, &cat, Some(a.room), menu, a.source);
            if key.starts_with("channel:") {
                let tuner = views::tuner(p, &cat, a.source)
                    .map(|t| t.0)
                    .unwrap_or(a.source);
                let list = tokio::time::timeout(CHANNEL_READ, s.director.channels(tuner))
                    .await
                    .map_err(|_| {
                        AppError::Other("the channel list didn't come back in time".into())
                    })??;
                src.content
                    .extend(content::channels(&list, Some(a.room), menu, tuner));
            }
            let found = src.content.into_iter().find(|c| c.key == key).or_else(|| {
                // A favorite is the item it pins.
                let item: u32 = key.strip_prefix("favorite:")?.parse().ok()?;
                p.item(item)?;
                Some(Content {
                    kind: content::ContentKind::Favorite,
                    key: key.into(),
                    name: p.name_of(item),
                    number: None,
                    detail: None,
                    artwork: None,
                    steps: vec![Step {
                        device: a.room,
                        command: menu_in(p, Some(a.room), item).select_command().into(),
                        params: vec![content::StepParam {
                            name: "deviceid".into(),
                            kind: "INTEGER".into(),
                            value: item.to_string(),
                        }],
                    }],
                })
            });
            found
                .ok_or_else(|| {
                    AppError::Other(format!(
                        "{} has nothing called “{key}”; list_source_content gives the keys",
                        p.name_of(a.source)
                    ))
                })?
                .steps
        }
    };
    let mut sent = vec![];
    for step in steps {
        let args = CommandArgs {
            director: Some(saved.id.clone()),
            device: step.device,
            command: step.command.clone(),
            params: step
                .params
                .iter()
                .map(|x| c4_ops::CodeParam {
                    name: x.name.clone(),
                    r#type: x.kind.clone(),
                    value: x.value.clone(),
                })
                .collect(),
            mute_seconds: None,
            watch_seconds: None,
            watch_devices: vec![],
        };
        let out = actions::send_command(app, args, source).await?;
        sent.push(json!({ "device": step.device, "command": step.command, "params": step.params, "reply": out.get("reply") }));
    }
    Ok(
        json!({ "status": "sent", "room": a.room, "source": a.source, "content": a.content, "sent": sent }),
    )
}
