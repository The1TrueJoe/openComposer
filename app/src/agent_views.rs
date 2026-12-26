//! The data behind Composer's own agent editors (Scheduler, Advanced Lighting, …), shaped
//! for people: ids resolved to names, times and colours worded, and the choices an editor
//! offers (lights, rooms, screens, sources) listed.
//!
//! Composer shows these agents through .NET plugins rather than driver web pages; the
//! protocol they use is in `c4_ops::agents`. Most of what is shown is the agent's stored data in
//! the project snapshot, the same data changes are predicted and verified against; live
//! reads add what only the agent knows (next runs, active scenes, media sources). This
//! module only reads: changes are ops (`c4_ops::agent_ops`), proposed like any other change.

use c4_ops::agents::{self, AgentKind, AgentState};
use c4_project::catalog::Catalog;
use c4_project::{CodeItem, event_key};
use c4_director::Director;
use c4_project::Project;
use serde_json::{Value, json};

use crate::state::AppResult;

fn named(p: &Project, id: u32) -> Value {
    if p.item(id).is_some() {
        json!({ "id": id, "name": p.name_of(id), "room": p.room_of(id).map(|r| r.name.clone()) })
    } else {
        json!({ "id": id, "name": format!("#{id}"), "room": null })
    }
}

fn lines(p: &Project, code: &[CodeItem], depth: usize, out: &mut Vec<Value>) {
    for c in code {
        out.push(json!({ "depth": depth, "text": c4_ops::program::code_text(c, p), "enabled": c.enabled, "id": c.id, "target": c.device }));
        lines(p, &c.children, depth + 1, out);
    }
}

fn programming(p: &Project, agent: u32, event: u32) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(code) = p.programming.get(&event_key(agent, event)) {
        lines(p, code, 0, &mut out);
    }
    out
}

/// The view for one agent, or `view: null` when Composer shows it with the generic tabs only.
pub async fn view(d: &Director, p: &Project, ag: &AgentState, _cat: &Catalog, id: u32) -> AppResult<Value> {
    let Some(it) = p.item(id) else { return Err(crate::state::AppError::Other(format!("no item #{id} in this project"))) };
    // Custom Buttons menus are edited with the room's navigator tools.
    let Some(kind) = it.driver.as_deref().and_then(AgentKind::from_driver).filter(|k| *k != AgentKind::CustomButtons) else {
        return Ok(json!({ "id": id, "view": null }));
    };
    let agent = json!({ "id": id, "name": it.name });
    let data = match kind {
        AgentKind::Scheduler => scheduler(d, p, id).await?,
        AgentKind::AdvancedLighting => advanced_lighting(d, p, ag, id).await?,
        AgentKind::Announcements => announcements(p, ag, id),
        AgentKind::WakeSleep => wake_sleep(d, p, ag, id).await?,
        AgentKind::PushNotification => push_notification(d, p, ag, id).await?,
        AgentKind::EmailNotification => email_notification(ag, id),
        AgentKind::ScreenSaver => screen_saver(p, ag, id),
        AgentKind::Timer => timers(d, p, id).await?,
        AgentKind::Macros => macros(d, p, ag, id).await,
        AgentKind::MediaSessions => media_sessions(d, p, ag, id).await,
        AgentKind::Communication => communication(d, p, ag, id).await,
        AgentKind::MediaScenes => media_scenes(d, p, ag, id).await,
        AgentKind::Access => access(ag, id),
        AgentKind::Identity => identity(d, p, ag, id).await,
        AgentKind::CustomButtons => unreachable!("filtered above"),
    };
    Ok(json!({ "id": id, "view": kind, "title": kind.title(), "agent": agent, "data": data }))
}

async fn scheduler(d: &Director, p: &Project, id: u32) -> AppResult<Value> {
    let entries = agents::parse_schedule(&d.agent_read(id, "GET_ALL_ENTRIES", &[]).await?);
    // Today's sunrise and sunset put the astronomical entries in context; not essential.
    let today = chrono::Local::now().date_naive();
    let (day, month, year) = {
        use chrono::Datelike;
        (today.day().to_string(), today.month().to_string(), today.year().to_string())
    };
    let sun = d
        .agent_read(id, "GET_SUNRISE_SUNSET", &[("day", "INT", &day), ("month", "INT", &month), ("year", "INT", &year)])
        .await
        .ok()
        .and_then(|x| agents::parse_sun(&x));
    let rows: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id, "name": e.spec.name, "enabled": e.spec.enabled, "locked": e.locked, "hidden": e.hidden,
                "creator": (e.creator != 0).then(|| named(p, e.creator)), "category": e.category,
                "time": e.spec.time_text(), "repeat": e.spec.repeat_text(), "start": e.spec.start_text(),
                "end": e.spec.end_date.clone().filter(|_| e.spec.repeat != agents::Frequency::Once),
                "next": e.next,
                "spec": e.spec,
                "programming": programming(p, id, e.id),
            })
        })
        .collect();
    Ok(json!({ "sun": sun, "entries": rows }))
}

/// Items whose driver is one of `drivers` (a trailing `*` matches a prefix), as named refs,
/// room by room.
fn items_with(p: &Project, drivers: &[&str]) -> Vec<Value> {
    let mut v: Vec<&c4_project::Item> = p
        .items
        .values()
        .filter(|i| {
            let d = i.driver.as_deref().unwrap_or_default().to_ascii_lowercase();
            drivers.iter().any(|w| match w.strip_suffix('*') {
                Some(pre) => d.starts_with(&pre.to_ascii_lowercase()),
                None => d == w.to_ascii_lowercase(),
            })
        })
        .collect();
    v.sort_by_key(|i| (p.room_of(i.id).map(|r| r.name.clone()).unwrap_or_default(), p.name_of(i.id)));
    v.into_iter().map(|i| named(p, i.id)).collect()
}

fn rooms(p: &Project) -> Vec<Value> {
    let mut v: Vec<&c4_project::Item> = p.items.values().filter(|i| i.kind == c4_project::ItemKind::Room).collect();
    v.sort_by_key(|i| i.name.clone());
    v.into_iter().map(|i| json!({ "id": i.id, "name": i.name, "room": null })).collect()
}

fn agent_data(ag: &AgentState, id: u32) -> Option<&agents::AgentData> {
    ag.agent_data.get(&id)
}

fn step_json(st: &agents::LightStep) -> Value {
    json!({ "delay_ms": st.delay_ms, "level": st.level, "rate_ms": st.rate_ms, "color": st.color, "text": st.text() })
}

async fn advanced_lighting(d: &Director, p: &Project, ag: &AgentState, id: u32) -> AppResult<Value> {
    // Which scenes are on right now is the agent's to say; the rest is stored in the project.
    let live = d.agent_read(id, "GET_SCENE_LIST", &[]).await.map(|x| agents::parse_scene_list(&x)).unwrap_or_default();
    let stored = match agent_data(ag, id) {
        Some(agents::AgentData::Lighting { scenes }) => scenes.clone(),
        _ => vec![],
    };
    let mut scenes: Vec<Value> = stored
        .iter()
        .map(|s| {
            let members: Vec<Value> = s
                .members
                .iter()
                .map(|m| {
                    json!({ "device": named(p, m.device), "steps": m.steps.iter().map(step_json).collect::<Vec<_>>(),
                        "options": agents::MemberOptions::of(m) })
                })
                .collect();
            let info = live.iter().find(|l| l.id == s.id);
            let programmed: usize = [s.id * 5, s.id * 5 + 1, s.id * 5 + 4].iter().map(|e| programming(p, id, *e).len()).sum();
            json!({ "id": s.id, "name": s.name, "active": info.is_some_and(|i| i.active), "ramp_capable": info.is_some_and(|i| i.ramp_capable),
                "toggle": s.toggle_id.and_then(|t| stored.iter().find(|x| x.id == t)).map(|t| json!({ "id": t.id, "name": t.name })),
                "programmed": programmed,
                "settings": agents::SceneSettings::of(s),
                "members": members })
        })
        .collect();
    scenes.sort_by_key(|s| s["name"].as_str().unwrap_or_default().to_lowercase());
    Ok(json!({ "scenes": scenes, "lights": items_with(p, &agents::SCENE_LIGHT_DRIVERS) }))
}

fn announcements(p: &Project, ag: &AgentState, id: u32) -> Value {
    let list = match agent_data(ag, id) {
        Some(agents::AgentData::Announcements { announcements }) => announcements.clone(),
        _ => vec![],
    };
    let vol = |v: Option<i64>| v.filter(|v| *v >= 0);
    let rows: Vec<Value> = list
        .iter()
        .map(|a| {
            json!({ "id": a.id, "name": a.name, "audio": a.audio, "text": a.text, "image": a.image,
                "display_seconds": a.display_ms / 1000, "ok_button": a.ok_button,
                "rooms": a.rooms.iter().map(|r| json!({ "room": named(p, r.id), "volume": vol(r.volume) })).collect::<Vec<_>>(),
                "screens": a.navigators.iter().map(|n| json!({ "device": named(p, n.id), "onscreen": n.onscreen })).collect::<Vec<_>>(),
                "touchscreen_audio": a.touchscreens.iter().map(|t| json!({ "device": named(p, t.id), "volume": vol(t.volume) })).collect::<Vec<_>>(),
                "programmed": programming(p, id, a.id).len() + programming(p, id, a.id + agents::ANNOUNCEMENT_COMPLETE).len(),
                // What an editor starts from; images and sounds keep their logins masked.
                "spec": agents::AnnouncementSpec::of(a) })
        })
        .collect();
    let mut sounds: Vec<String> = list.iter().filter_map(|a| a.audio.clone()).filter(|s| !s.contains("://")).collect();
    sounds.sort();
    sounds.dedup();
    let pick = |f: fn(&Project, u32) -> bool| {
        let mut v: Vec<u32> = p.items.keys().copied().filter(|i| f(p, *i)).collect();
        v.sort_by_key(|i| (p.room_of(*i).map(|r| r.name.clone()).unwrap_or_default(), p.name_of(*i)));
        v.into_iter().map(|i| named(p, i)).collect::<Vec<_>>()
    };
    json!({ "announcements": rows, "rooms": rooms(p), "screens": pick(c4_ops::agent_ops::is_navigator),
        "touchscreens": pick(c4_ops::agent_ops::is_touchscreen), "sounds": sounds, "display_seconds": agents::DISPLAY_SECONDS })
}

async fn wake_sleep(d: &Director, p: &Project, ag: &AgentState, id: u32) -> AppResult<Value> {
    let list = match agent_data(ag, id) {
        Some(agents::AgentData::WakeSleep { rooms }) => rooms.clone(),
        _ => vec![],
    };
    let hospitality = d.agent_read(id, "GET_AGENT_STATUS", &[]).await.is_ok_and(|x| agents::parse_hospitality(&x));
    let mut rows = Vec::new();
    for w in &list {
        let s = &w.settings;
        let room = w.room.to_string();
        // The sources and their items only the agent can list; names otherwise come from the project.
        let sources = d
            .agent_read(id, "GET_MEDIA_SOURCES", &[("TYPE", "STRING", "ALL"), ("ROOMID", "INTEGER", &room)])
            .await
            .map(|x| agents::parse_media_choices(&x, "source"))
            .unwrap_or_default();
        let items = if s.media.source != 0 && !s.media.kind.is_empty() {
            d.agent_read(id, "GET_MEDIA_ITEMS_FOR_SOURCE", &[("TYPE", "STRING", &s.media.kind), ("ROOMID", "INTEGER", &room), ("ID", "INTEGER", &s.media.source.to_string())])
                .await
                .map(|x| agents::parse_media_choices(&x, "item"))
                .unwrap_or_default()
        } else {
            vec![]
        };
        let modes = d
            .agent_read(id, "GET_TEMPERATURE_MODES", &[("TYPE", "STRING", "ALL"), ("ROOMID", "INTEGER", &room)])
            .await
            .map(|x| agents::parse_temperature_modes(&x))
            .unwrap_or_default();
        let source_name = if s.media.source == 0 {
            if s.media.tv_only || s.media.kind == "watch" { Some("TV".to_string()) } else { None }
        } else {
            sources.iter().find(|x| x.id == s.media.source).map(|x| x.name.clone()).or_else(|| p.item(s.media.source).map(|_| p.name_of(s.media.source)))
        };
        let item_name = (s.media.item != 0).then(|| {
            items.iter().find(|x| x.id == s.media.item).map(|x| x.name.clone()).unwrap_or_else(|| format!("item #{}", s.media.item))
        });
        rows.push(json!({ "id": w.id, "room": named(p, w.room), "settings": s,
            // The ids resolved: 0 means all of the room's lights or blinds, or its TV.
            "light": if s.lights.light == 0 { json!({ "id": 0, "name": "All lights in the room", "room": null }) } else { named(p, s.lights.light) },
            "blind": if s.blinds.blind == 0 { json!({ "id": 0, "name": "All blinds in the room", "room": null }) } else { named(p, s.blinds.blind) },
            "source": source_name, "item": item_name, "sources": sources, "items": items, "temperature_modes": modes }));
    }
    let set: Vec<u32> = list.iter().map(|w| w.room).collect();
    let free: Vec<Value> = rooms(p).into_iter().filter(|r| !set.contains(&(r["id"].as_u64().unwrap_or(0) as u32))).collect();
    Ok(json!({ "rooms": rows, "available_rooms": free, "hospitality": hospitality,
        "lights": items_with(p, &["light.c4i", "light_v2.c4i", "outlet_light.c4i"]), "blinds": items_with(p, &["blind.c4i", "blindV2.c4i"]) }))
}

async fn push_notification(d: &Director, p: &Project, ag: &AgentState, id: u32) -> AppResult<Value> {
    let (templates, categories, severities) = match agent_data(ag, id) {
        Some(agents::AgentData::Push { templates, categories, severities }) => (templates.clone(), categories.clone(), severities.clone()),
        _ => (vec![], vec![], vec![]),
    };
    let name = |l: &[(u32, String)], v: u32| l.iter().find(|(i, _)| *i == v).map(|(_, n)| n.clone());
    let rows: Vec<Value> = templates
        .iter()
        .map(|t| {
            let s = &t.spec;
            json!({ "id": t.id, "name": s.name, "subject": s.subject, "message": s.message, "timestamp": s.timestamp,
                "category": name(&categories, s.category), "severity": name(&severities, s.severity),
                "attachments": s.attachments.iter().map(|a| named(p, a.owner)).collect::<Vec<_>>(),
                "spec": s })
        })
        .collect();
    // Cameras and the like that can attach a snapshot; only the agent knows.
    let providers: Vec<Value> = d
        .agent_read(id, "GET_ATTACHMENT_PROVIDER_LIST", &[])
        .await
        .map(|x| agents::parse_attachment_providers(&x))
        .unwrap_or_default()
        .into_iter()
        .map(|(owner, aid, label)| json!({ "owner": named(p, owner), "id": aid, "label": label }))
        .collect();
    let list = |l: &[(u32, String)]| l.iter().map(|(i, n)| json!({ "id": i, "name": n })).collect::<Vec<_>>();
    Ok(json!({ "templates": rows, "categories": list(&categories), "severities": list(&severities), "attachment_providers": providers }))
}

fn email_notification(ag: &AgentState, id: u32) -> Value {
    let templates = match agent_data(ag, id) {
        Some(agents::AgentData::Email { templates }) => templates.clone(),
        _ => vec![],
    };
    let rows: Vec<Value> = templates
        .iter()
        .map(|t| json!({ "id": t.id, "name": t.spec.name, "subject": t.spec.subject, "message": t.spec.body, "to": t.spec.to, "spec": t.spec }))
        .collect();
    json!({ "templates": rows })
}

/// Read from the agent: timers start and stop on their own, so the snapshot's states are old.
async fn timers(d: &Director, p: &Project, id: u32) -> AppResult<Value> {
    let reply = d.agent_read(id, "GetTimers", &[]).await?;
    // Anything but a timer list is a failed read, not "no timers".
    if !reply.contains("<timers") {
        let why = control4_soap::devicecommand::reply_failure(&reply).unwrap_or_else(|| "it answered without a timer list".into());
        return Err(crate::state::AppError::Other(format!("could not read the timers: {why}")));
    }
    let rows: Vec<Value> = agents::parse_timers(&reply)
        .iter()
        .map(|t| {
            let events: Vec<Value> = agents::TimerEvent::ALL
                .iter()
                .map(|e| json!({ "event": e.id(t.id), "name": e.label(), "programming": programming(p, id, e.id(t.id)) }))
                .collect();
            json!({ "id": t.id, "name": t.spec.name, "interval": agents::interval_text(t.spec.interval_ms), "state": t.state, "events": events, "spec": t.spec })
        })
        .collect();
    Ok(json!({ "timers": rows }))
}

/// The macros as the agent lists them now (the stored list if it doesn't answer), each with
/// its steps: the programming under its event.
async fn macros(d: &Director, p: &Project, ag: &AgentState, id: u32) -> Value {
    let stored = match agent_data(ag, id) {
        Some(agents::AgentData::Macros { macros, .. }) => macros.clone(),
        _ => vec![],
    };
    let live = d.agent_read(id, "GET_MACROS", &[]).await.ok().filter(|x| x.contains("<macros")).map(|x| agents::parse_macros(&x));
    let mut list = live.unwrap_or(stored);
    list.sort_by_key(|m| m.name.to_lowercase());
    let rows: Vec<Value> = list.iter().map(|m| json!({ "id": m.id, "name": m.name, "steps": programming(p, id, m.id) })).collect();
    json!({ "macros": rows })
}

async fn media_sessions(d: &Director, p: &Project, ag: &AgentState, id: u32) -> Value {
    let mut m = match agent_data(ag, id) {
        Some(agents::AgentData::MediaSessions(m)) => m.clone(),
        _ => agents::MediaSessions::default(),
    };
    if let Ok(x) = d.agent_read(id, "GET_AGENT_INFO", &[]).await {
        let live = agents::parse_media_sessions(&x);
        if live.upper_volume.is_some() {
            m = agents::MediaSessions { groups: m.groups, ..live };
        }
    }
    // The groups as the agent has them now: a change can land differently than asked.
    if let Ok(x) = d.agent_read(id, "GET_GROUPS", &[]).await {
        if x.contains("<groups") {
            m.groups = agents::parse_media_groups(&x);
        }
    }
    let groups: Vec<Value> = m
        .groups
        .iter()
        .map(|g| json!({ "id": g.id, "name": g.name, "rooms": g.rooms.iter().map(|r| named(p, *r)).collect::<Vec<_>>() }))
        .collect();
    // Only rooms that play Control4 digital media can be grouped; the agent drops the others.
    let possible = d.agent_read(id, "GET_POSSIBLE_GROUP_ROOMS", &[]).await.ok().filter(|x| x.contains("<rooms")).map(|x| agents::parse_group_rooms(&x));
    let rooms: Vec<Value> = rooms(p)
        .into_iter()
        .map(|mut r| {
            let rid = r["id"].as_u64().unwrap_or(0) as u32;
            let g = possible.as_ref().and_then(|ps| ps.iter().find(|g| g.id == rid));
            r["eligible"] = json!(possible.is_none() || g.is_some());
            r["audio"] = json!(g.map(|g| g.audio));
            r["video"] = json!(g.map(|g| g.video));
            r
        })
        .collect();
    json!({ "upper_volume": m.upper_volume, "min": m.upper_volume_min.unwrap_or(10), "max": m.upper_volume_max.unwrap_or(100),
        "groups": groups, "rooms": rooms, "eligible_known": possible.is_some() })
}

/// The Communication agent as its editor shows it: endpoints (with their own Do Not Disturb and
/// Monitor Mode, read-only), groups and their members, the answer timeout, and the
/// Communication Server and Advanced settings. SIP passwords are never read into these.
async fn communication(d: &Director, p: &Project, ag: &AgentState, id: u32) -> Value {
    use c4_ops::intercom::{self as ic, IntercomOption};
    let read = |cmd: &'static str| async move { d.agent_read(id, cmd, &[]).await.ok() };
    let stored = match agent_data(ag, id) {
        Some(agents::AgentData::Intercom(i)) => i.clone(),
        _ => agents::Intercom::default(),
    };
    let endpoint_list = read("GET_ENDPOINT_LIST").await.unwrap_or_default();
    let endpoints = ic::parse_endpoints(&endpoint_list);
    let groups = match read("GET_GROUPS").await.filter(|x| x.contains("<groups")) {
        Some(x) => ic::parse_groups(&x),
        None => ic::parse_groups(&endpoint_list),
    };
    let groups: Vec<Value> = if groups.is_empty() {
        stored.groups.iter().map(|g| json!({ "id": g.id, "name": g.name, "ring_type": g.ring_type.unwrap_or_default(), "members": [] })).collect()
    } else {
        groups.iter().map(|g| json!({ "id": g.id, "name": g.name, "ring_type": g.ring_type, "members": g.members })).collect()
    };
    let devices: Vec<Value> = ic::parse_devices(&read("GET_DEVICES").await.unwrap_or_default())
        .into_iter()
        .map(|m| {
            let item = p.item(m.id).map(|_| named(p, m.id));
            json!({ "id": m.id, "name": m.name, "room": m.room, "door_station": m.door_station, "mobile_user": m.mobile_user, "can_join": m.can_join(), "item": item })
        })
        .collect();
    let exdevices = ic::parse_exdevices(&read("GET_EXDEVICES").await.unwrap_or_default());
    let mode = read("GET_COMMSERVER_MODE").await.and_then(|x| ic::tag_text(&x, "mode")).unwrap_or_default();
    let proxy = ic::parse_proxy_server(&read("GET_PROXY_SERVER").await.unwrap_or_default());
    let mut options = serde_json::Map::new();
    for o in IntercomOption::ALL {
        let reply = d.agent_read(id, o.wire().0, &[]).await.ok();
        options.insert(serde_json::to_value(o).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), json!(reply.and_then(|x| o.parse(&x))));
    }
    json!({
        "endpoints": endpoints,
        "groups": groups,
        "devices": devices,
        "exdevices": exdevices,
        "timeout": read("GET_TIMEOUT").await.and_then(|x| ic::parse_timeout(&x)),
        "timeout_range": [ic::TIMEOUT_MIN, ic::TIMEOUT_MAX],
        "comm_server": {
            "mode": ic::CommServerMode::parse(&mode),
            "mode_text": if mode.is_empty() { "Not Set".to_string() } else { mode },
            "address": read("GET_COMMSERVER_ADDRESS").await.and_then(|x| ic::tag_text(&x, "address")).unwrap_or_default(),
            "controllers": ic::parse_controllers(&read("GET_COMMSERVER_CONTROLLERS").await.unwrap_or_default()),
            "events": ic::parse_events(&read("GET_COMMSERVER_EVENTS").await.unwrap_or_default()).into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
            "can_be_server": ic::can_be_server(&proxy.device_name),
        },
        "proxy_server": proxy,
        "gateway_status": read("GetGatewayStatus").await.and_then(|x| ic::tag_text(&x, "gateway_status")),
        "sip_proxy_ip": read("getSipProxyIP").await.and_then(|x| ic::tag_text(&x, "sipproxyip")),
        "options": options,
    })
}

async fn media_scenes(d: &Director, p: &Project, ag: &AgentState, id: u32) -> Value {
    let stored = match agent_data(ag, id) {
        Some(agents::AgentData::MediaScenes { scenes }) => scenes.clone(),
        _ => vec![],
    };
    let live = d.agent_read(id, "GET_SCENE_LIST", &[]).await.ok().filter(|x| x.contains("<scenes")).map(|x| agents::parse_media_scenes(&x));
    let rows: Vec<Value> = live
        .unwrap_or(stored)
        .iter()
        .map(|s| {
            let rooms: Vec<Value> = s.rooms.iter().map(|r| json!({ "settings": r, "room": named(p, r.room) })).collect();
            json!({ "id": s.id, "name": s.name, "always_active": s.always_active, "discrete_volume": s.discrete_volume,
                "initial_volume": s.initial_volume, "room_count": s.room_count(), "rooms": rooms })
        })
        .collect();
    json!({ "scenes": rows, "all_rooms": rooms(p) })
}

/// The access code is never sent to the UI, only whether one is set.
fn access(ag: &AgentState, id: u32) -> Value {
    let a = match agent_data(ag, id) {
        Some(agents::AgentData::Access(a)) => a.clone(),
        _ => agents::AccessSettings::default(),
    };
    let hideable = |f: &str| c4_ops::user_access::FEATURES.iter().any(|(n, h)| *n == f && *h);
    let mut features: Vec<Value> = a
        .features
        .iter()
        .map(|(f, mode)| json!({ "feature": f, "label": feature_label(f), "mode": mode, "locked": mode != "Unlocked", "hideable": hideable(f) }))
        .collect();
    // Features the agent's stored state doesn't list yet, so each can still be set.
    for (f, h) in c4_ops::user_access::FEATURES {
        if !a.features.iter().any(|(n, _)| n == f) {
            features.push(json!({ "feature": f, "label": feature_label(f), "mode": null, "locked": false, "hideable": h }));
        }
    }
    json!({ "code_set": a.code_set, "active": a.active, "hide_digits": a.hide_digits, "lock_timeout": a.lock_timeout, "features": features })
}

/// `edit_lighting_scenes` → "Edit lighting scenes".
fn feature_label(f: &str) -> String {
    let words = f.replace('_', " ");
    let mut c = words.chars();
    c.next().map(|first| first.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Users as the agent lists them (`GET_USERS`), its stored state (secrets masked), and the
/// touch screens with who each signs in as: their UI settings are set here too.
async fn identity(d: &Director, p: &Project, ag: &AgentState, id: u32) -> Value {
    let stored = match agent_data(ag, id) {
        Some(agents::AgentData::Stored { tree }) => tree.clone(),
        _ => None,
    };
    let users = c4_ops::user_access::parse_users(&d.agent_read(id, "GET_USERS", &[]).await.unwrap_or_default());
    let mut screens = Vec::new();
    for s in items_with(p, &["uidevice.c4i"]) {
        let sid = s["id"].as_u64().unwrap_or(0) as u32;
        let user = d.agent_read(sid, "GET_DEFAULT_UI_USER", &[]).await.ok().and_then(|x| c4_ops::intercom::tag_text(&x, "default_ui_user"));
        let mut s = s;
        s["default_user"] = json!(user);
        s["touchscreen"] = json!(c4_ops::agent_ops::is_touchscreen(p, sid));
        screens.push(s);
    }
    json!({ "users": users, "stored": stored, "screens": screens, "primary_user": c4_ops::user_access::PRIMARY_USER,
        "return_home": c4_ops::user_access::RETURN_HOME, "screensaver_start": c4_ops::user_access::SCREENSAVER_START, "screensaver_modes": c4_ops::user_access::SCREENSAVER_MODES })
}

/// Checks a change needs the agents' live answers for, before anyone is asked to approve it:
/// rooms a room group can't have (the agent would drop them without a word) and intercom
/// members the agent doesn't list or won't take.
pub async fn check_live(d: &Director, p: &Project, ops: &[c4_ops::Op]) -> Result<(), String> {
    use c4_ops::Op;
    for op in ops {
        match op {
            Op::AddRoomGroup { agent, rooms, .. } | Op::ModifyRoomGroup { agent, rooms, .. } => {
                let Some(possible) = d.agent_read(*agent, "GET_POSSIBLE_GROUP_ROOMS", &[]).await.ok().filter(|x| x.contains("<rooms")) else { continue };
                let possible = agents::parse_group_rooms(&possible);
                let bad: Vec<String> = rooms.iter().filter(|r| !possible.iter().any(|g| g.id == **r)).map(|r| format!("“{}”", p.name_of(*r))).collect();
                if !bad.is_empty() {
                    let can: Vec<String> = possible.iter().map(|g| format!("“{}”", g.name)).collect();
                    return Err(format!(
                        "{} can't be in a room group: only rooms that play Control4 digital media can, and the agent would drop the others. Rooms that can: {}",
                        bad.join(", "),
                        if can.is_empty() { "none".into() } else { can.join(", ") }
                    ));
                }
            }
            Op::SetIntercomGroupMembers { agent, devices, .. } => {
                let mut known = c4_ops::intercom::parse_devices(&d.agent_read(*agent, "GET_DEVICES", &[]).await.unwrap_or_default());
                for x in c4_ops::intercom::parse_exdevices(&d.agent_read(*agent, "GET_EXDEVICES", &[]).await.unwrap_or_default()) {
                    known.push(c4_ops::intercom::Member { id: x.id, name: x.caller_id, room: String::new(), door_station: x.door_station, mobile_user: x.mobile_user, user: String::new() });
                }
                for dev in devices {
                    match known.iter().find(|m| m.id == *dev) {
                        None => return Err(format!("#{dev} isn't one of the Communication agent's intercom devices (agent_view lists them)")),
                        Some(m) if !m.can_join() => {
                            return Err(format!("“{}” can't be in a group: door stations, external devices other than the mobile app, and the admin user can't", m.name));
                        }
                        Some(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn screen_saver(p: &Project, ag: &AgentState, id: u32) -> Value {
    let s = match agent_data(ag, id) {
        Some(agents::AgentData::ScreenSaver(s)) => s.clone(),
        _ => agents::ScreenSaver::default(),
    };
    json!({ "device": (s.device != 0).then(|| named(p, s.device)), "picture_path": s.picture_path, "photo_seconds": s.photo_seconds })
}
