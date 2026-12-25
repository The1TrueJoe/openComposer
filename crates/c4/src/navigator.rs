//! Navigator settings beyond show and hide: the order a menu lists its devices in, copying one
//! room's menus to other rooms (Composer's "Apply To"), favorites, and Custom Buttons menus.
//!
//! Plain data and pure functions over the model's room lists (`model::RoomLists`); no Director
//! or web API calls, so it can move to its own crate. How a change is sent is `ops.rs`; how it is
//! shown is the app's.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::model::{RoomListEntry, RoomLists};

/// A menu's devices in the order navigators list them: hand-ordered ones by their `order`, the
/// rest after them by name (as `name` gives it), case ignored.
pub fn display_order(entries: &[RoomListEntry], name: impl Fn(u32) -> String) -> Vec<u32> {
    let mut keyed: Vec<(u32, String, u32)> = entries.iter().map(|e| (e.order, name(e.device).to_lowercase(), e.device)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    keyed.into_iter().map(|k| k.2).collect()
}

/// Put a menu in the order `devices` gives: every device the menu lists, each once, first shown
/// first. Positions are stored from 0.
pub fn set_order(entries: &mut [RoomListEntry], devices: &[u32]) -> Result<(), String> {
    let listed: BTreeSet<u32> = entries.iter().map(|e| e.device).collect();
    let given: BTreeSet<u32> = devices.iter().copied().collect();
    if given.len() != devices.len() {
        return Err("a device is given twice in the order; give each one once".into());
    }
    let missing: Vec<String> = listed.difference(&given).map(|d| format!("#{d}")).collect();
    if !missing.is_empty() {
        return Err(format!("the order leaves out {}; give every device the menu lists", missing.join(", ")));
    }
    let extra: Vec<String> = given.difference(&listed).map(|d| format!("#{d}")).collect();
    if !extra.is_empty() {
        return Err(format!("{} isn't in this menu; room_navigator lists what it holds", extra.join(", ")));
    }
    for e in entries.iter_mut() {
        e.order = devices.iter().position(|d| *d == e.device).unwrap_or(0) as u32;
    }
    Ok(())
}

/// The room command that stores a menu's order, by the list the room keeps it in.
pub fn order_command(list: &str) -> Option<&'static str> {
    Some(match list {
        "OrderedWatchList" => "SET_WATCH_DEVICE_ORDER",
        "OrderedListenList" => "SET_LISTEN_DEVICE_ORDER",
        "OrderedLightList" => "SET_LIGHT_DEVICE_ORDER",
        "OrderedLightSceneList" => "SET_LIGHT_SCENE_ORDER",
        "OrderedComfortList" => "SET_COMFORT_DEVICE_ORDER",
        "OrderedSecurityList" => "SET_SECURITY_DEVICE_ORDER",
        "OrderedCameraList" => "SET_CAMERA_DEVICE_ORDER",
        "OrderedBlindList" => "SET_BLIND_DEVICE_ORDER",
        "OrderedContactRelayList" => "SET_CONTACTRELAY_DEVICE_ORDER",
        "OrderedPoolList" => "SET_POOL_DEVICE_ORDER",
        "OrderedMovieList" => "SET_MOVIE_DEVICE_ORDER",
        "OrderedMusicList" => "SET_MUSIC_DEVICE_ORDER",
        "OrderedTVList" => "SET_TV_DEVICE_ORDER",
        "OrderedRadioList" => "SET_RADIO_DEVICE_ORDER",
        "OrderedThermostatList" => "SET_THERMOSTAT_DEVICE_ORDER",
        _ => return None,
    })
}

/// A menu's devices in the order they're sent: the shown ones as `devices` orders them, then
/// the hidden ones (as Composer sends them), with their 1-based place.
pub fn sent_order(devices: &[u32], hidden: &[u32]) -> Vec<(u32, u32, bool)> {
    let shown = devices.iter().filter(|d| !hidden.contains(d)).map(|d| (*d, false));
    let rest = devices.iter().filter(|d| hidden.contains(d)).map(|d| (*d, true));
    shown.chain(rest).enumerate().map(|(i, (d, h))| (d, i as u32 + 1, h)).collect()
}

/// `DEVICE_DATA_XML` for a menu's order: `<devicedata><device><deviceid>…</deviceid><order>1
/// </order><hidden>0</hidden></device>…</devicedata>`.
pub fn order_xml(devices: &[u32], hidden: &[u32]) -> String {
    let inner: String = sent_order(devices, hidden)
        .iter()
        .map(|(d, order, h)| format!("<device><deviceid>{d}</deviceid><order>{order}</order><hidden>{}</hidden></device>", u8::from(*h)))
        .collect();
    format!("<devicedata>{inner}</devicedata>")
}

/// What copying one menu from a room to another changes in the other room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListCopy {
    /// The menu, as rooms store it (`OrderedWatchList`…).
    pub list: String,
    /// Devices whose setting changes, with the new `hidden`.
    pub visibility: Vec<(u32, bool)>,
    /// The target's new order (all its devices), when it differs from what it has.
    pub order: Option<Vec<u32>>,
}

/// What copying `from`'s menus onto `to` changes, menu by menu, as Composer's "Apply To" does:
/// each device both rooms list takes `from`'s shown or hidden setting, and the target's devices
/// take `from`'s order (ones `from` doesn't list keep their place after them). Devices only the
/// target lists keep their setting. `lists` empty means every menu `from` keeps. Menus with
/// nothing to change are left out.
pub fn copy_lists(from: &RoomLists, to: &RoomLists, lists: &[String], name: impl Fn(u32) -> String) -> Vec<ListCopy> {
    let wanted = |l: &String| lists.is_empty() || lists.contains(l);
    let mut out = Vec::new();
    for (list, src) in from.lists.iter().filter(|(l, _)| wanted(l)) {
        let Some(dst) = to.lists.get(list) else { continue };
        let visibility: Vec<(u32, bool)> = dst
            .iter()
            .filter_map(|d| src.iter().find(|s| s.device == d.device).filter(|s| s.hidden != d.hidden).map(|s| (d.device, s.hidden)))
            .collect();
        let src_order = display_order(src, &name);
        let now = display_order(dst, &name);
        let rank = |d: &u32| src_order.iter().position(|s| s == d).unwrap_or(usize::MAX);
        let mut next = now.clone();
        // Stable: devices `from` doesn't list keep their relative place at the end.
        next.sort_by_key(rank);
        let order = (next != now).then_some(next);
        if !visibility.is_empty() || order.is_some() {
            out.push(ListCopy { list: list.clone(), visibility, order });
        }
    }
    out
}

/// One of a room's navigator favorites, as the controller's web API lists them
/// (`GET /api/v1/agents/ui_configuration/favorites/`, read on an OS 3.3 controller): each is kept
/// per room (`locationId`) and per user, with an id and what it opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Favorite {
    /// The controller's id for it (a UUID); empty for one not stored yet.
    #[serde(default)]
    pub id: String,
    /// The room whose navigators show it.
    pub room: u32,
    /// What it opens: a device (`/v1/rooms/<r>/items/<i>`), a room menu (`/v1/rooms/<r>/watch`,
    /// `…/lights`, `…/wakeup`) or a scene (`/v1/rooms/<r>/scenes/<n>`).
    pub path: String,
    /// The menu a device favorite opens in (`watch`, `listen`, `security`), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<String>,
}

impl Favorite {
    /// The room and item a device favorite opens (`/v1/rooms/12/items/34`); None otherwise.
    pub fn pin(&self) -> Option<(u32, u32)> {
        let rest = self.path.trim_matches('/');
        let rest = rest.strip_prefix("v1/").unwrap_or(rest).strip_prefix("rooms/")?;
        let (room, item) = rest.split_once("/items/")?;
        Some((room.parse().ok()?, item.parse().ok()?))
    }

    /// What a favorite that isn't a device opens, as its path's last word (`watch`, `lights`,
    /// `wakeup`, `scenes`…).
    pub fn target(&self) -> &str {
        let parts: Vec<&str> = self.path.trim_matches('/').split('/').collect();
        match parts.as_slice() {
            [.., kind, n] if n.parse::<u32>().is_ok() => *kind,
            [.., last] => *last,
            [] => "",
        }
    }
}

/// The favorites in the controller's answer (`{"favorites": [...]}` or a bare list), in its
/// order. Entries without a path or room are skipped. Who saved them (`username`) isn't kept.
pub fn parse_favorites(v: &serde_json::Value) -> Vec<Favorite> {
    use serde_json::Value;
    let list = match v {
        Value::Array(a) => a.as_slice(),
        Value::Object(o) => o.get("favorites").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(),
        _ => &[],
    };
    let text = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let num = |x: &Value, k: &str| x.get(k).and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok())).and_then(|n| u32::try_from(n).ok());
    list.iter()
        .filter_map(|f| Some(Favorite { id: text(f, "id").unwrap_or_default(), room: num(f, "locationId")?, path: text(f, "path")?, menu: text(f, "menu") }))
        .collect()
}

/// A room's favorites list that can be stored: every one in `room`, each path once.
pub fn check_favorites(room: u32, favorites: &[Favorite]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for f in favorites {
        if f.path.trim().is_empty() {
            return Err("a favorite has no path; give the path the favorites list shows".into());
        }
        if f.room != room {
            return Err(format!("{} is a favorite of room #{}, not #{room}; change one room's favorites at a time", f.path, f.room));
        }
        if !seen.insert(f.path.trim()) {
            return Err(format!("{} is a favorite twice; keep one", f.path));
        }
    }
    Ok(())
}

/// Buttons a Custom Buttons menu can have (Control4's Composer Pro help: Buttons 1-6).
pub const MAX_BUTTONS: usize = 6;
/// Custom Buttons menus a navigator shows (the same help: up to four).
pub const MAX_MENUS: usize = 4;

/// A Custom Buttons menu: a named screen navigators open from the room menu, with up to six
/// buttons whose Press events programming acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ButtonMenu {
    /// The room it shows in; none for every room.
    #[serde(default)]
    pub room: Option<u32>,
    pub name: String,
    /// Button names, in order (up to six). An empty name leaves that button out.
    pub buttons: Vec<String>,
}

impl ButtonMenu {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a Custom Buttons menu needs a name".into());
        }
        if self.buttons.len() > MAX_BUTTONS {
            return Err(format!("a Custom Buttons menu has at most {MAX_BUTTONS} buttons, not {}", self.buttons.len()));
        }
        if self.buttons.iter().all(|b| b.trim().is_empty()) {
            return Err(format!("“{}” needs at least one named button", self.name.trim()));
        }
        Ok(())
    }
}

/// The Custom Buttons agent's driver file, without its extension (named so in the agent folders
/// Composer installs beside a Virtual Director).
pub const BUTTON_AGENT: &str = "control4_agent_custombuttons";

/// Whether a driver file is the Custom Buttons agent's.
pub fn is_button_agent(driver: &str) -> bool {
    let d = driver.to_ascii_lowercase();
    d.rsplit_once('.').map_or(d.as_str(), |(stem, _)| stem) == BUTTON_AGENT
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn e(device: u32, order: u32, hidden: bool) -> RoomListEntry {
        RoomListEntry { device, order, hidden }
    }

    fn names(d: u32) -> String {
        match d {
            1 => "Apple TV",
            2 => "blu-ray",
            3 => "Cable",
            _ => "Zone",
        }
        .to_string()
    }

    #[test]
    fn an_order_goes_out_shown_first_then_hidden() {
        assert_eq!(
            order_xml(&[5, 6, 7], &[6]),
            "<devicedata><device><deviceid>5</deviceid><order>1</order><hidden>0</hidden></device><device><deviceid>7</deviceid><order>2</order><hidden>0</hidden></device><device><deviceid>6</deviceid><order>3</order><hidden>1</hidden></device></devicedata>"
        );
        assert_eq!(order_command("OrderedLightSceneList"), Some("SET_LIGHT_SCENE_ORDER"));
        assert_eq!(order_command("OrderedMediaWallDeviceList"), None);
    }

    #[test]
    fn hand_ordered_entries_come_first_then_by_name() {
        let es = [e(3, u32::MAX, false), e(4, 1, false), e(1, u32::MAX, true), e(2, 0, false)];
        assert_eq!(display_order(&es, names), [2, 4, 1, 3]);
    }

    #[test]
    fn an_order_names_every_device_once() {
        let mut es = vec![e(1, u32::MAX, false), e(2, u32::MAX, true), e(3, 5, false)];
        set_order(&mut es, &[3, 1, 2]).unwrap();
        assert_eq!(es.iter().map(|x| (x.device, x.order)).collect::<Vec<_>>(), [(1, 1), (2, 2), (3, 0)]);
        assert!(es[1].hidden, "order leaves visibility alone");
        assert!(set_order(&mut es, &[3, 1]).unwrap_err().contains("leaves out #2"));
        assert!(set_order(&mut es, &[3, 1, 2, 9]).unwrap_err().contains("#9 isn't in this menu"));
        assert!(set_order(&mut es, &[3, 3, 1, 2]).unwrap_err().contains("twice"));
    }

    #[test]
    fn apply_to_copies_settings_and_order_of_shared_devices() {
        let room = |watch: Vec<RoomListEntry>, light: Vec<RoomListEntry>| RoomLists {
            hidden: false,
            lists: BTreeMap::from([("OrderedWatchList".to_string(), watch), ("OrderedLightList".to_string(), light)]),
        };
        let from = room(vec![e(3, 0, false), e(1, 1, true), e(2, 2, false)], vec![e(7, u32::MAX, true)]);
        // The target lists 4, which `from` doesn't: it keeps its setting and goes last.
        let to = room(vec![e(1, u32::MAX, false), e(2, u32::MAX, false), e(3, u32::MAX, true), e(4, u32::MAX, false)], vec![e(7, u32::MAX, true)]);
        let all = copy_lists(&from, &to, &[], names);
        assert_eq!(all, [ListCopy { list: "OrderedWatchList".into(), visibility: vec![(1, true), (3, false)], order: Some(vec![3, 1, 2, 4]) }]);
        assert!(copy_lists(&from, &to, &["OrderedLightList".into()], names).is_empty(), "nothing differs in Lights");
        assert!(copy_lists(&from, &from, &[], names).is_empty(), "a room copied onto itself changes nothing");
    }

    #[test]
    fn favorites_are_read_in_order_with_their_pins() {
        // Shaped like an OS 3.3 controller's answer (ids and user changed).
        let v = serde_json::json!({ "favorites": [
            { "id": "a1", "path": "/v1/rooms/14/watch", "menu": "watch", "locationId": 14, "username": "someone" },
            { "id": "a2", "path": "/v1/rooms/14/items/475", "menu": "watch", "locationId": 14, "username": "someone" },
            { "id": "a3", "path": "/v1/rooms/71/wakeup", "locationId": 71, "username": "someone" },
            { "id": "a4", "path": "/v1/rooms/14/scenes/3", "locationId": 14, "type": 1, "state": {}, "username": "someone" },
            { "id": "no-room", "path": "/v1/rooms/9/lights" },
        ]});
        let f = parse_favorites(&v);
        assert_eq!(f.iter().map(|x| (x.id.as_str(), x.room)).collect::<Vec<_>>(), [("a1", 14), ("a2", 14), ("a3", 71), ("a4", 14)]);
        assert_eq!(f[1].pin(), Some((14, 475)));
        assert_eq!(f[0].pin(), None);
        assert_eq!((f[0].target(), f[2].target(), f[3].target()), ("watch", "wakeup", "scenes"));
        assert_eq!(f[2].menu, None);
        assert_eq!(parse_favorites(&v["favorites"]).len(), 4, "a bare list");
        let room14: Vec<Favorite> = f.iter().filter(|x| x.room == 14).cloned().collect();
        assert!(check_favorites(14, &room14).is_ok());
        assert!(check_favorites(14, &f).unwrap_err().contains("room #71"));
        assert!(check_favorites(14, &[f[0].clone(), f[0].clone()]).unwrap_err().contains("twice"));
    }

    #[test]
    fn a_button_menu_has_a_name_and_up_to_six_buttons() {
        let m = |name: &str, n: usize| ButtonMenu { room: None, name: name.into(), buttons: (0..n).map(|i| format!("B{i}")).collect() };
        assert!(m("Driveway", 2).validate().is_ok());
        assert!(m(" ", 2).validate().is_err());
        assert!(m("Driveway", 7).validate().unwrap_err().contains("at most 6"));
        assert!(ButtonMenu { room: Some(1), name: "X".into(), buttons: vec![" ".into()] }.validate().is_err());
        assert!(is_button_agent("control4_agent_custombuttons.c4i") && is_button_agent("Control4_Agent_CustomButtons.c4w"));
        assert!(!is_button_agent("control4_agent_timer.c4i") && !is_button_agent("custombuttons.c4z"));
    }
}
