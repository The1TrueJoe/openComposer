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

/// One of the navigators' favorites: what it opens (`path`, a menu or a `/rooms/<r>/items/<i>`
/// pin) and the name it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Favorite {
    pub path: String,
    #[serde(default)]
    pub name: String,
}

impl Favorite {
    /// The room and item a pin opens (`/rooms/12/items/34`); None for a menu.
    pub fn pin(&self) -> Option<(u32, u32)> {
        let rest = self.path.trim_matches('/').strip_prefix("rooms/")?;
        let (room, item) = rest.split_once("/items/")?;
        Some((room.parse().ok()?, item.trim_end_matches('/').parse().ok()?))
    }
}

/// The favorites in the controller's favorites answer, in its order. The answer is a list of
/// objects carrying a `path` (as read from a controller); the shown name is taken from the first
/// of `name`, `title`, `label` or `display_name` that has text. Entries without a path are
/// skipped. A list wrapped in an object is looked for under its first list-valued key.
pub fn parse_favorites(v: &serde_json::Value) -> Vec<Favorite> {
    use serde_json::Value;
    let list = match v {
        Value::Array(a) => a.as_slice(),
        Value::Object(o) => o.values().find_map(Value::as_array).map(Vec::as_slice).unwrap_or_default(),
        _ => &[],
    };
    let text = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    list.iter()
        .filter_map(|f| {
            let path = text(f, "path")?;
            let name = ["name", "title", "label", "display_name"].iter().find_map(|k| text(f, k)).unwrap_or_default();
            Some(Favorite { path, name })
        })
        .collect()
}

/// A favorites list that can be stored: each path given, none twice.
pub fn check_favorites(favorites: &[Favorite]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for f in favorites {
        if f.path.trim().is_empty() {
            return Err(format!("favorite “{}” has no path; give the path the favorites list shows", f.name));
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
        let v = serde_json::json!([
            { "path": "/rooms/12/items/34", "name": "Kitchen TV" },
            { "path": "/rooms/12/watch", "title": "Watch" },
            { "name": "no path" },
        ]);
        let f = parse_favorites(&v);
        assert_eq!(f.iter().map(|x| (x.path.as_str(), x.name.as_str())).collect::<Vec<_>>(), [("/rooms/12/items/34", "Kitchen TV"), ("/rooms/12/watch", "Watch")]);
        assert_eq!(f[0].pin(), Some((12, 34)));
        assert_eq!(f[1].pin(), None);
        assert_eq!(parse_favorites(&serde_json::json!({ "favorites": v })).len(), 2, "a wrapped list");
        assert!(check_favorites(&f).is_ok());
        assert!(check_favorites(&[f[0].clone(), f[0].clone()]).unwrap_err().contains("twice"));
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
