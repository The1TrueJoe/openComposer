//! Control4's handheld remotes (SR-250, SR-260, Neeo Remote, Halo) as openComposer simulates
//! them: which remote a driver file is, what each button sends for the room it is bound to, the
//! settings an SR remote keeps in its `<state>`, and the Custom Buttons screens a remote's
//! navigator lists.
//!
//! An SR remote's buttons are fixed: Director sends each button's name to the remote's current
//! room as a room command, and the room acts on it, so every button here goes to the room too.
//! As seen on the 3.3.3 Virtual Director: volume, mute and room off are the room's own commands;
//! `SELECT_LAST_WATCH` picks the room's last Watch source and `SELECT_VIDEO_DEVICE` a given one;
//! the colour keys (`PROGRAM_A`-`D`) and `CUSTOM_1`-`3` only fire the room's events for
//! programming; every other command (PLAY, UP, ENTER, PULSE_CH_UP, NUMBER_1…) is passed on to the
//! selected source with a `ROOM_ID` param ("RD: Sending command: PLAY to device: 460").
//! Pure data and parsing: no Director calls, so it can move to its own crate.

use serde::Serialize;

/// The remotes openComposer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Sr250,
    Sr260,
    Neeo,
    Halo,
}

impl Model {
    pub const ALL: [Model; 4] = [Model::Sr250, Model::Sr260, Model::Neeo, Model::Halo];

    pub fn title(self) -> &'static str {
        match self {
            Model::Sr250 => "SR-250",
            Model::Sr260 => "SR-260",
            Model::Neeo => "Neeo Remote",
            Model::Halo => "Halo",
        }
    }

    /// The remote a driver file runs, by its name (`control4_sr250.c4i`, `control4_sr260.c4i`).
    /// The Neeo and Halo drivers are matched on their names only: none was in a project here.
    pub fn from_driver(driver: &str) -> Option<Model> {
        let d = driver.to_ascii_lowercase();
        let stem = d.rsplit_once('.').map_or(d.as_str(), |(s, _)| s);
        if stem.contains("remote_hub") {
            return None;
        }
        if stem.contains("sr250") || stem.contains("sr-250") {
            Some(Model::Sr250)
        } else if stem.contains("sr260") || stem.contains("sr-260") {
            Some(Model::Sr260)
        } else if stem.contains("halo") {
            Some(Model::Halo)
        } else if stem.contains("neeo") {
            Some(Model::Neeo)
        } else {
            None
        }
    }
}

/// Where a button's command is sent: always the room. `Room` commands are the room's own;
/// `Forwarded` ones the room passes to whatever it has selected; `Event` ones only fire the
/// room's event of that name, for programming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Room,
    Forwarded,
    Event,
    /// Watch or Listen: the last source, or a given one (`SELECT_VIDEO_DEVICE`/`SELECT_AUDIO_DEVICE`).
    Select,
}

/// One button and the command it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Key {
    pub button: &'static str,
    pub command: &'static str,
    pub route: Route,
}

const fn k(button: &'static str, command: &'static str, route: Route) -> Key {
    Key { button, command, route }
}

/// Every button a room remote has, by the name `room_remote` takes, with Control4's proxy command
/// names (the ones navigators send to a media proxy).
pub const KEYS: &[Key] = &[
    k("room_off", "ROOM_OFF", Route::Room),
    k("watch", "SELECT_LAST_WATCH", Route::Select),
    k("listen", "SELECT_LAST_LISTEN", Route::Select),
    k("control4", "CONTROL4", Route::Room),
    k("volume_up", "PULSE_VOL_UP", Route::Room),
    k("volume_down", "PULSE_VOL_DOWN", Route::Room),
    k("mute", "MUTE_TOGGLE", Route::Room),
    k("up", "UP", Route::Forwarded),
    k("down", "DOWN", Route::Forwarded),
    k("left", "LEFT", Route::Forwarded),
    k("right", "RIGHT", Route::Forwarded),
    k("ok", "ENTER", Route::Forwarded),
    k("back", "CANCEL", Route::Forwarded),
    k("menu", "MENU", Route::Forwarded),
    k("guide", "GUIDE", Route::Forwarded),
    k("info", "INFO", Route::Forwarded),
    k("prev", "RECALL", Route::Forwarded),
    k("page_up", "PAGE_UP", Route::Forwarded),
    k("page_down", "PAGE_DOWN", Route::Forwarded),
    k("channel_up", "PULSE_CH_UP", Route::Forwarded),
    k("channel_down", "PULSE_CH_DOWN", Route::Forwarded),
    k("play", "PLAY", Route::Forwarded),
    k("pause", "PAUSE", Route::Forwarded),
    k("stop", "STOP", Route::Forwarded),
    k("rewind", "SCAN_REV", Route::Forwarded),
    k("fast_forward", "SCAN_FWD", Route::Forwarded),
    k("skip_back", "SKIP_REV", Route::Forwarded),
    k("skip_forward", "SKIP_FWD", Route::Forwarded),
    k("record", "RECORD", Route::Forwarded),
    k("dvr", "PVR", Route::Forwarded),
    k("red", "PROGRAM_A", Route::Event),
    k("green", "PROGRAM_B", Route::Event),
    k("yellow", "PROGRAM_C", Route::Event),
    k("blue", "PROGRAM_D", Route::Event),
    k("custom_1", "CUSTOM_1", Route::Event),
    k("custom_2", "CUSTOM_2", Route::Event),
    k("custom_3", "CUSTOM_3", Route::Event),
    k("star", "STAR", Route::Forwarded),
    k("pound", "POUND", Route::Forwarded),
    k("dash", "DASH", Route::Forwarded),
    k("0", "NUMBER_0", Route::Forwarded),
    k("1", "NUMBER_1", Route::Forwarded),
    k("2", "NUMBER_2", Route::Forwarded),
    k("3", "NUMBER_3", Route::Forwarded),
    k("4", "NUMBER_4", Route::Forwarded),
    k("5", "NUMBER_5", Route::Forwarded),
    k("6", "NUMBER_6", Route::Forwarded),
    k("7", "NUMBER_7", Route::Forwarded),
    k("8", "NUMBER_8", Route::Forwarded),
    k("9", "NUMBER_9", Route::Forwarded),
];

/// Other names people use for the same buttons.
const ALIASES: &[(&str, &str)] = &[
    ("off", "room_off"),
    ("power", "room_off"),
    ("vol_up", "volume_up"),
    ("vol+", "volume_up"),
    ("vol_down", "volume_down"),
    ("vol-", "volume_down"),
    ("select", "ok"),
    ("enter", "ok"),
    ("cancel", "back"),
    ("cncl", "back"),
    ("exit", "back"),
    ("recall", "prev"),
    ("last", "prev"),
    ("ch_up", "channel_up"),
    ("ch+", "channel_up"),
    ("ch_down", "channel_down"),
    ("ch-", "channel_down"),
    ("pg_up", "page_up"),
    ("pg_down", "page_down"),
    ("rew", "rewind"),
    ("ff", "fast_forward"),
    ("next", "skip_forward"),
    ("previous", "skip_back"),
    ("rec", "record"),
    ("pvr", "dvr"),
    ("custom1", "custom_1"),
    ("custom2", "custom_2"),
    ("custom3", "custom_3"),
    ("c4", "control4"),
    ("*", "star"),
    ("#", "pound"),
];

/// The button called `name` (case, spaces and dashes ignored; `Vol+`, `CNCL`, `#` and the like
/// taken too).
pub fn key(name: &str) -> Option<&'static Key> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = ALIASES.iter().find(|(a, _)| *a == n).map_or(n.as_str(), |(_, to)| to);
    KEYS.iter().find(|x| x.button == n)
}

/// What an SR remote keeps in its `<state>` (`<PersistState>` on the EA-1's SR-250s).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RemoteSettings {
    /// What Watch and Listen do: `ShowDeviceList` lists the sources on the remote's screen;
    /// anything else picks the one used last.
    pub button_behavior: Option<String>,
    /// Whether the screen shows a volume bar for rooms with discrete volume.
    pub discrete_volume_bar: Option<bool>,
}

impl RemoteSettings {
    pub fn parse(state: &str) -> RemoteSettings {
        let Ok(doc) = roxmltree::Document::parse(state.trim()) else {
            return RemoteSettings::default();
        };
        let text = |tag: &str| {
            doc.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        RemoteSettings {
            button_behavior: text("ButtonBehavior"),
            discrete_volume_bar: text("ShowDiscreteVolumeBar").map(|v| v.eq_ignore_ascii_case("true") || v == "1"),
        }
    }
}

/// A Custom Buttons screen as the agent's `GET_ALL_SCREENS` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Screen {
    pub id: u32,
    /// 0 for every room.
    pub room: u32,
    pub name: String,
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Button {
    /// What `PRESS_BUTTON`/`RELEASE_BUTTON` take (`ID`), and its Press event's number.
    pub id: u32,
    pub name: String,
}

/// `<screens><screen roomid="71"><id>1</id><name>…</name><buttons><button><id>71102</id>
/// <name>Fan</name>…` (read on the Virtual Director). Unnamed buttons are left out.
pub fn parse_screens(xml: &str) -> Vec<Screen> {
    let Ok(doc) = roxmltree::Document::parse(xml.trim()) else {
        return vec![];
    };
    let child = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(str::trim).unwrap_or("").to_string();
    doc.descendants()
        .filter(|n| n.has_tag_name("screen"))
        .filter_map(|s| {
            let buttons = s
                .descendants()
                .filter(|b| b.has_tag_name("button"))
                .filter_map(|b| {
                    Some(Button {
                        id: child(b, "id").parse().ok()?,
                        name: child(b, "name"),
                    })
                })
                .filter(|b| !b.name.is_empty())
                .collect();
            Some(Screen {
                id: child(s, "id").parse().ok()?,
                room: s.attribute("roomid").and_then(|r| r.parse().ok()).unwrap_or(0),
                name: child(s, "name"),
                buttons,
            })
        })
        .collect()
}

/// The screens a room's navigators show: its own, then every-room ones whose number it doesn't
/// use itself, by number.
pub fn room_screens(all: Vec<Screen>, room: u32) -> Vec<Screen> {
    let own: Vec<u32> = all.iter().filter(|s| s.room == room).map(|s| s.id).collect();
    let mut out: Vec<Screen> = all.into_iter().filter(|s| s.room == room || (s.room == 0 && !own.contains(&s.id))).collect();
    out.sort_by_key(|s| s.id);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drivers_name_their_remote() {
        assert_eq!(Model::from_driver("control4_sr250.c4i"), Some(Model::Sr250));
        assert_eq!(Model::from_driver("Control4_SR260.c4i"), Some(Model::Sr260));
        assert_eq!(Model::from_driver("control4_halo_remote.c4z"), Some(Model::Halo));
        assert_eq!(Model::from_driver("control4_neeo_remote.c4z"), Some(Model::Neeo));
        assert_eq!(Model::from_driver("control4_remote_hub.c4z"), None, "the hub isn't a remote");
        assert_eq!(Model::from_driver("tv.c4i"), None);
    }

    #[test]
    fn buttons_are_found_by_any_of_their_names() {
        assert_eq!(key("Vol+").map(|k| k.command), Some("PULSE_VOL_UP"));
        assert_eq!(key("CNCL").map(|k| k.command), Some("CANCEL"));
        assert_eq!(key("channel up").map(|k| k.command), Some("PULSE_CH_UP"));
        assert_eq!(key("7").map(|k| k.command), Some("NUMBER_7"));
        assert_eq!(key("#").map(|k| k.command), Some("POUND"));
        assert_eq!(key("Room Off").map(|k| k.route), Some(Route::Room));
        assert_eq!(key("play").map(|k| k.route), Some(Route::Forwarded));
        assert_eq!(key("Watch").map(|k| (k.command, k.route)), Some(("SELECT_LAST_WATCH", Route::Select)));
        assert_eq!(key("DVR").map(|k| k.command), Some("PVR"));
        assert_eq!(key("Custom 2").map(|k| (k.command, k.route)), Some(("CUSTOM_2", Route::Event)));
        assert_eq!(key("red").map(|k| k.route), Some(Route::Event));
        assert!(key("teleport").is_none());
        let mut names: Vec<_> = KEYS.iter().map(|k| k.button).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), KEYS.len(), "each button once");
    }

    #[test]
    fn an_sr250_keeps_its_watch_behaviour_in_its_state() {
        let s = RemoteSettings::parse("<PersistState><ButtonBehavior>ShowDeviceList</ButtonBehavior><ShowDiscreteVolumeBar>True</ShowDiscreteVolumeBar></PersistState>");
        assert_eq!(s.button_behavior.as_deref(), Some("ShowDeviceList"));
        assert_eq!(s.discrete_volume_bar, Some(true));
        assert_eq!(RemoteSettings::parse(""), RemoteSettings::default());
    }

    #[test]
    fn a_rooms_screens_are_its_own_then_every_rooms() {
        let xml = r#"<screens>
            <screen roomid="71"><id>1</id><name>Office</name><buttons><button><id>71102</id><name>Fan</name><title>button1</title></button><button><id>71104</id><name></name><title>button2</title></button></buttons></screen>
            <screen roomid="0"><id>1</id><name>Everywhere 1</name><buttons><button><id>102</id><name>All off</name></button></buttons></screen>
            <screen roomid="0"><id>2</id><name>Everywhere 2</name><buttons><button><id>202</id><name>Movie</name></button></buttons></screen>
            <screen roomid="14"><id>3</id><name>Living</name><buttons/></screen>
        </screens>"#;
        let all = parse_screens(xml);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].buttons, [Button { id: 71102, name: "Fan".into() }], "an unnamed button is left out");
        let office = room_screens(all, 71);
        assert_eq!(
            office.iter().map(|s| (s.room, s.id)).collect::<Vec<_>>(),
            [(71, 1), (0, 2)],
            "the room's own screen 1 hides every room's"
        );
        assert!(parse_screens("<screens/>").is_empty());
        assert!(parse_screens("not xml").is_empty());
    }
}
