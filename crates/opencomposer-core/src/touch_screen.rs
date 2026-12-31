//! What a room's touch screen shows: its home screen of menus (Watch, Listen, Lights, Comfort,
//! Security…) and what each menu lists, with the house's own names and what a tap on each item
//! does. Read-only: it describes the screen, it never presses anything.
//!
//! The lists are the controller's own (`room_live_menus`) when its web API answers, so hidden
//! devices and sources with no AV path are already left out; otherwise they are worked out from
//! the project (`views::navigator`, less what the room hides). The drawing is the UI's
//! (`ui/src/pages/design/TouchScreen.tsx`), which builds the same menus from the same reads.

use std::sync::Arc;

use c4_project::Project;
use c4_webapi::LiveMenu;
use serde_json::{Value, json};

use crate::actions::ItemArgs;
use crate::state::{App, AppError, AppResult};
use crate::views;

/// The controller's built-in sources come without names.
fn special(kind: &str) -> Option<&'static str> {
    match kind {
        "SPECIAL_COMFORT_WEATHER" => Some("Weather"),
        "SPECIAL_SECURITY_CAMERAS" => Some("Cameras"),
        "SPECIAL_SECURITY_CONTACTS" => Some("Contacts & sensors"),
        _ => None,
    }
}

/// What a tap on an item in `list` does on the touch screen, and what it sends. The room's
/// commands are Director's (`SELECT_VIDEO_DEVICE`…); the rest go to the device's own proxy.
fn tap(list: &str) -> (&'static str, &'static str) {
    match list {
        "OrderedWatchList" => ("watch", "SELECT_VIDEO_DEVICE to the room; a source's apps or channels open next"),
        "OrderedListenList" => ("listen", "SELECT_AUDIO_DEVICE to the room; a source's stations open next"),
        "OrderedLightList" => ("light", "TOGGLE (or ON/OFF) to the light; its level is SET_LEVEL"),
        "OrderedLightSceneList" => ("scene", "the scene's own command, when its driver declares one"),
        "OrderedComfortList" => ("thermostat", "SET_SETPOINT_HEAT/COOL and SET_MODE_HVAC to the thermostat"),
        "OrderedBlindList" => ("shade", "OPEN, STOP or CLOSE to the shade"),
        "OrderedContactRelayList" => ("relay", "OPEN/CLOSE or TOGGLE to the relay; a contact only shows its state"),
        "OrderedSecurityList" => ("security", "shows the panel's state; arming needs its code on the panel itself"),
        "OrderedCameraList" => ("camera", "shows the camera"),
        _ => ("show", "shows it"),
    }
}

/// The screen for `room`: `live` is the controller's own menus (None when they couldn't be read).
pub fn describe(p: &Project, room: u32, live: Option<&[LiveMenu]>) -> Option<Value> {
    let nav = views::navigator(p, room)?;
    let hidden_room = nav["hidden"].as_bool().unwrap_or(false);
    let menus: Vec<Value> = nav["menus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let list = m["list"].as_str()?;
            let entries = m["entries"].as_array().cloned().unwrap_or_default();
            let entry = |id: u64| entries.iter().find(|e| e["id"].as_u64() == Some(id));
            let item = |e: &Value| {
                // The room is named only for a device in another room ("via the Theater").
                let elsewhere = if e["room_id"].as_u64() != Some(room as u64) { e["room"].clone() } else { Value::Null };
                json!({ "id": e["id"], "name": e["name"], "driver": e["driver"], "room": elsewhere })
            };
            let items: Vec<Value> = match live {
                // The controller hands out these lists only; the others aren't menus it shows.
                Some(live) => live
                    .iter()
                    .filter(|lm| lm.list.is_some_and(|l| l == list))
                    .flat_map(|lm| &lm.sources)
                    .filter_map(|s| match entry(s.id) {
                        Some(e) => Some(item(e)),
                        None => {
                            let name = s.name.clone().or_else(|| s.kind.as_deref().and_then(special).map(String::from))?;
                            Some(json!({ "id": s.id, "name": name, "driver": null, "room": null }))
                        }
                    })
                    .collect(),
                None => entries.iter().filter(|e| !e["hidden"].as_bool().unwrap_or(false)).map(item).collect(),
            };
            if items.is_empty() {
                return None;
            }
            let (kind, sends) = tap(list);
            Some(json!({ "list": list, "label": m["label"], "tap": kind, "sends": sends, "items": items }))
        })
        .collect();
    let menus = if hidden_room { vec![] } else { menus };
    Some(json!({
        "room": room,
        "name": nav["name"],
        "hidden": hidden_room,
        "from": if live.is_some() { "controller" } else { "project" },
        "home": menus.iter().map(|m| m["label"].clone()).collect::<Vec<_>>(),
        "menus": menus,
    }))
}

/// What a room's touch screen shows, menu by menu, from the controller's own lists when its web
/// API answers, else from the project. Read-only.
pub async fn room_touch_screen(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    // The controller's lists are better, but the project is enough to describe the screen.
    let live = match app.broker(&s).await {
        Ok(b) => b.ui_configuration().await.ok().map(|ui| c4_webapi::room_menus(&ui, a.id)),
        Err(_) => None,
    };
    describe(&snap.project, a.id, live.as_deref()).ok_or_else(|| AppError::Other(format!("#{} isn't a room in this project", a.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::RoomListEntry;
    use c4_webapi::LiveSource;

    const SAMPLE: &str = include_str!("../../c4-project/tests/fixtures/sample-project.xml");

    #[test]
    fn from_the_project_hidden_entries_and_empty_menus_drop_out() {
        let mut p = Project::parse(SAMPLE).unwrap();
        // Living (10) shows the TV (22) in Watch and hides the receiver (21); add a light.
        p.rooms.get_mut(&10).unwrap().lists.insert("OrderedLightList".into(), vec![RoomListEntry { device: 20, order: u32::MAX, hidden: false }]);
        let v = describe(&p, 10, None).unwrap();
        assert_eq!(v["from"], "project");
        assert_eq!(v["home"], json!(["Watch", "Lights"]));
        let watch = &v["menus"][0];
        assert_eq!(watch["tap"], "watch");
        assert_eq!(watch["items"].as_array().unwrap().len(), 1);
        assert_eq!(watch["items"][0]["id"], 22);
        assert_eq!(v["menus"][1]["tap"], "light");
        assert!(describe(&p, 20, None).is_none(), "a device isn't a room");
    }

    #[test]
    fn from_the_controller_its_lists_win_and_built_in_sources_get_names() {
        let p = Project::parse(SAMPLE).unwrap();
        let live = [
            // The controller lists the receiver though the project hides it: its list wins.
            LiveMenu { kind: "watch".into(), list: Some("OrderedWatchList"), sources: vec![LiveSource { id: 21, name: None, kind: None }] },
            LiveMenu {
                kind: "comfort".into(),
                list: Some("OrderedComfortList"),
                sources: vec![LiveSource { id: 4294966306, name: None, kind: Some("SPECIAL_COMFORT_WEATHER".into()) }],
            },
        ];
        let v = describe(&p, 10, Some(&live)).unwrap();
        assert_eq!(v["from"], "controller");
        assert_eq!(v["menus"][0]["items"][0]["name"], "Receiver");
        assert_eq!(v["menus"][1]["label"], "Comfort");
        assert_eq!(v["menus"][1]["items"][0]["name"], "Weather");
    }

    #[test]
    fn a_hidden_room_shows_nothing() {
        let mut p = Project::parse(SAMPLE).unwrap();
        p.rooms.get_mut(&10).unwrap().hidden = true;
        let v = describe(&p, 10, None).unwrap();
        assert_eq!(v["hidden"], true);
        assert!(v["menus"].as_array().unwrap().is_empty());
    }
}
