//! A room's sources and what can be picked inside each, with the steps a navigator's pick comes
//! down to. Built from the project (bindings, the room's lists) and the driver definitions;
//! channel lists and favorites are read by the caller and passed in.
//!
//! Seen on a Virtual Director (OS 3.3.3, a Roku player with universal minidrivers): the room's
//! `SELECT_VIDEO_DEVICE` with a minidriver's proxy is answered with that proxy, the minidriver
//! gets `SELECT_SOURCE` and `ON`, and the room then lands on the Roku's player. A tuner takes
//! `SET_CHANNEL` with the record's number as `CHANNEL` once the room has it selected.

use std::collections::BTreeSet;

use c4_project::catalog::{Catalog, DeviceInfo};
use c4_project::navigator::{Favorite, display_order};
use c4_project::{ItemKind, Project};
use serde::Serialize;

use crate::art::{ArtRef, TILE, artwork_of};

/// The menu a source is listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Menu {
    Watch,
    Listen,
}

impl Menu {
    /// The room command that picks a source from this menu.
    pub fn select_command(self) -> &'static str {
        match self {
            Self::Watch => "SELECT_VIDEO_DEVICE",
            Self::Listen => "SELECT_AUDIO_DEVICE",
        }
    }

    fn list(self) -> &'static str {
        match self {
            Self::Watch => "OrderedWatchList",
            Self::Listen => "OrderedListenList",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    App,
    Channel,
    Station,
    Favorite,
}

/// One command to send, in order, to pick something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub device: u32,
    pub command: String,
    pub params: Vec<StepParam>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepParam {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

/// Something to pick inside a source: an app, a channel or station, a favorite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Content {
    pub kind: ContentKind,
    /// Stable within the source: `app:<proxy>`, `channel:<idmedia>`, `favorite:<item>`.
    pub key: String,
    pub name: String,
    /// A channel or station number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// An [`ArtRef`] key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    /// What picking it sends. Empty when no room was given.
    pub steps: Vec<Step>,
}

/// A media service's own screen (a Roku's app grid): the device fills it when asked, so it is
/// only listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Browse {
    pub proxy: u32,
    pub screen: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The driver command the screen's data comes from.
    pub command: String,
}

/// A source a room lists (or one item asked about), with what can be picked in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    pub id: u32,
    pub name: String,
    pub menu: Menu,
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    /// For a minidriver: the source it opens its app on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_of: Option<u32>,
    /// Whether this source has a channel list to read (a tuner).
    pub tuner: bool,
    pub content: Vec<Content>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub browse: Vec<Browse>,
}

const MINI_APP: &str = "RF_MINI_APP";

/// The device an item belongs to: a proxy's parent device, else the item.
pub fn device_of(p: &Project, id: u32) -> u32 {
    match p.item(id) {
        Some(i) if i.kind == ItemKind::Proxy => i
            .parent
            .filter(|d| p.item(*d).is_some_and(|x| x.kind == ItemKind::Device))
            .unwrap_or(id),
        _ => id,
    }
}

/// A device and its proxies.
fn family(p: &Project, id: u32) -> BTreeSet<u32> {
    let dev = device_of(p, id);
    let mut out = BTreeSet::from([id, dev]);
    if let Some(d) = p.item(dev) {
        out.extend(
            d.children
                .iter()
                .copied()
                .filter(|c| p.item(*c).is_some_and(|x| x.kind == ItemKind::Proxy)),
        );
    }
    out
}

/// An item's own definition, else its device's.
fn info<'a>(p: &Project, cat: &'a Catalog, id: u32) -> Option<&'a DeviceInfo> {
    cat.devices
        .get(&id)
        .or_else(|| cat.devices.get(&device_of(p, id)))
}

/// The artwork navigators show for an item (its own, else its device's), as a key.
pub fn artwork_key(p: &Project, cat: &Catalog, id: u32) -> Option<String> {
    let own = cat.devices.get(&id).and_then(|d| artwork_of(d, TILE));
    own.or_else(|| {
        cat.devices
            .get(&device_of(p, id))
            .and_then(|d| artwork_of(d, TILE))
    })
    .map(|a| a.key())
}

/// The Watch and Listen entries a room's navigators show (hidden ones left out), in their order.
pub fn room_entries(p: &Project, room: u32) -> Vec<(Menu, u32)> {
    let Some(lists) = p.rooms.get(&room) else {
        return vec![];
    };
    let mut out = vec![];
    for menu in [Menu::Watch, Menu::Listen] {
        let shown: Vec<_> = lists
            .lists
            .get(menu.list())
            .into_iter()
            .flatten()
            .filter(|e| !e.hidden && p.item(e.device).is_some())
            .cloned()
            .collect();
        out.extend(
            display_order(&shown, |d| p.name_of(d))
                .into_iter()
                .map(|id| (menu, id)),
        );
    }
    out
}

fn room_step(room: u32, menu: Menu, device: u32) -> Step {
    Step {
        device: room,
        command: menu.select_command().into(),
        params: vec![StepParam {
            name: "deviceid".into(),
            kind: "INTEGER".into(),
            value: device.to_string(),
        }],
    }
}

/// The apps a source opens: minidrivers bound to `RF_MINI_APP` connections on the source's
/// device or any of its proxies, in connection order (`App 1`, `App 2`…).
pub fn apps(p: &Project, cat: &Catalog, room: Option<u32>, menu: Menu, id: u32) -> Vec<Content> {
    let fam = family(p, id);
    let mut bound: Vec<(u32, u32)> = p
        .bindings
        .iter()
        .filter(|b| {
            fam.contains(&b.consumer_device)
                && b.classes.iter().any(|c| c.eq_ignore_ascii_case(MINI_APP))
        })
        .map(|b| (b.consumer_binding, b.provider_device))
        .collect();
    bound.sort();
    let mut seen = BTreeSet::new();
    bound
        .into_iter()
        .filter(|(_, app)| seen.insert(*app) && p.item(*app).is_some())
        .map(|(_, app)| Content {
            kind: ContentKind::App,
            key: format!("app:{app}"),
            name: p
                .item(app)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| p.name_of(app)),
            number: None,
            detail: None,
            artwork: artwork_key(p, cat, app),
            steps: room
                .map(|r| vec![room_step(r, menu, app)])
                .unwrap_or_default(),
        })
        .collect()
}

/// The source a minidriver opens its app on: the device whose `RF_MINI_APP` input it is bound to.
pub fn app_of(p: &Project, id: u32) -> Option<u32> {
    let fam = family(p, id);
    p.bindings
        .iter()
        .find(|b| {
            fam.contains(&b.provider_device)
                && b.classes.iter().any(|c| c.eq_ignore_ascii_case(MINI_APP))
        })
        .map(|b| b.consumer_device)
}

/// Whether an item keeps a channel list: its driver declares a broadcast search type, or its
/// proxy is one of Control4's tuning ones (tuner, satellite, cable).
pub fn is_tuner(p: &Project, cat: &Catalog, id: u32) -> bool {
    let declared = cat.devices.get(&id).is_some_and(|d| {
        c4_media::tuner_kind(d.capabilities.iter().map(|(k, v)| (k.as_str(), v.as_str()))).is_some()
    });
    let stem = p
        .item(id)
        .and_then(|i| i.driver.as_deref())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let stem = stem.trim_end_matches(".c4i");
    declared
        || [
            "tuner",
            "xmtuner",
            "satellite",
            "cable",
            "rf_cable",
            "rf_satellite",
        ]
        .contains(&stem)
}

/// A tuner's channels and stations, each tuned with `SET_CHANNEL` after the room selects it.
pub fn channels(
    list: &[c4_media::Channel],
    room: Option<u32>,
    menu: Menu,
    tuner: u32,
) -> Vec<Content> {
    list.iter()
        .map(|c| {
            let station = c.audio_only || c.kind == c4_media::ChannelKind::Audio;
            let mut steps: Vec<Step> = room
                .map(|r| room_step(r, menu, tuner))
                .into_iter()
                .collect();
            steps.push(Step {
                device: tuner,
                command: "SET_CHANNEL".into(),
                params: vec![StepParam {
                    name: "CHANNEL".into(),
                    kind: "STRING".into(),
                    value: c.channel.clone(),
                }],
            });
            Content {
                kind: if station {
                    ContentKind::Station
                } else {
                    ContentKind::Channel
                },
                key: format!("channel:{}", c.id),
                name: c.name.clone(),
                number: (!c.channel.is_empty()).then(|| c.channel.clone()),
                detail: (!c.genre.is_empty()).then(|| c.genre.clone()),
                artwork: ArtRef::from_media_image(&c.image).map(|a| a.key()),
                steps,
            }
        })
        .collect()
}

/// A media service's screens, from its `UI` capability: each screen's id, the tab that opens
/// it and the driver command its data comes from.
pub fn browse_screens(info: &DeviceInfo, proxy: u32) -> Vec<Browse> {
    let Some(ui) = info.capability_xml.get("UI") else {
        return vec![];
    };
    let wrapped = crate::art::fragment(ui);
    let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
        return vec![];
    };
    let text = |n: roxmltree::Node, tag: &str| {
        n.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .map(|t| t.trim().to_string())
    };
    let tabs: Vec<(String, String)> = doc
        .descendants()
        .filter(|n| n.has_tag_name("Tab"))
        .filter_map(|t| Some((text(t, "ScreenId")?, text(t, "Name")?)))
        .collect();
    doc.descendants()
        .filter(|n| n.has_tag_name("Screen"))
        .filter_map(|s| {
            let screen = text(s, "Id")?;
            let command = s
                .children()
                .find(|c| c.has_tag_name("DataCommand"))
                .and_then(|d| text(d, "Name"))?;
            let label = tabs
                .iter()
                .find(|(id, _)| *id == screen)
                .map(|(_, n)| n.clone());
            Some(Browse {
                proxy,
                screen,
                label,
                command,
            })
        })
        .collect()
}

/// A source with its apps (and, for a minidriver, what it opens on), artwork and screens.
/// Channels are added by the caller, who reads them ([`channels`]).
pub fn source(p: &Project, cat: &Catalog, room: Option<u32>, menu: Menu, id: u32) -> Source {
    let item = p.item(id);
    Source {
        id,
        name: p.name_of(id),
        menu,
        driver: item.and_then(|i| i.driver.clone()),
        artwork: artwork_key(p, cat, id),
        app_of: app_of(p, id),
        tuner: is_tuner(p, cat, id),
        content: apps(p, cat, room, menu, id),
        browse: info(p, cat, id)
            .map(|d| browse_screens(d, id))
            .unwrap_or_default(),
    }
}

/// The room's sources as its navigators list them, without channel lists (see [`channels`]).
pub fn room_sources(p: &Project, cat: &Catalog, room: u32) -> Vec<Source> {
    room_entries(p, room)
        .into_iter()
        .map(|(menu, id)| source(p, cat, Some(room), menu, id))
        .collect()
}

/// The room's pinned favorites that are items (`/v1/rooms/<room>/items/<id>`), from the web
/// API's favorites list; each picks the item from the menu it was pinned in.
pub fn favorites(
    p: &Project,
    cat: &Catalog,
    room: u32,
    list: &[Favorite],
    sources: &[Source],
) -> Vec<Content> {
    let mut seen = BTreeSet::new();
    list.iter()
        .filter_map(|f| {
            f.pin()
                .filter(|(r, item)| {
                    *r == room && f.room == room && p.item(*item).is_some() && seen.insert(*item)
                })
                .map(|(_, item)| (f, item))
        })
        .map(|(f, item)| {
            let menu = match f.menu.as_deref() {
                Some(m) if m.eq_ignore_ascii_case("listen") => Menu::Listen,
                Some(m) if m.eq_ignore_ascii_case("watch") => Menu::Watch,
                _ => sources
                    .iter()
                    .find(|s| s.id == item)
                    .map(|s| s.menu)
                    .unwrap_or(Menu::Watch),
            };
            Content {
                kind: ContentKind::Favorite,
                key: format!("favorite:{item}"),
                name: p.name_of(item),
                number: None,
                detail: None,
                artwork: artwork_key(p, cat, item),
                steps: vec![room_step(room, menu, item)],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::{Binding, Item, RoomListEntry, RoomLists};

    fn item(id: u32, name: &str, kind: ItemKind, parent: Option<u32>, driver: &str) -> Item {
        Item {
            id,
            name: name.into(),
            kind,
            parent,
            children: vec![],
            driver: Some(driver.into()),
            properties: Default::default(),
        }
    }

    fn nav(stem: &str) -> DeviceInfo {
        let mut d = DeviceInfo::default();
        d.capability_xml.insert(
            "navigator_display_option".into(),
            format!(r#"<navigator_display_option><display_icons><Icon width="300" height="300">controller://driver/{stem}/icons/device/experience_300.png</Icon></display_icons></navigator_display_option>"#),
        );
        d
    }

    /// A living room with a Roku (device 10: Apps 11, player 12, App Switcher 13), Netflix and
    /// Hulu minidrivers (20/21, 22/23) on App 1 and App 2, and an FM tuner (30).
    fn project() -> (Project, Catalog) {
        let mut p = Project::default();
        let mut add = |i: Item| {
            if let Some(par) = i.parent {
                if let Some(x) = p.items.get_mut(&par) {
                    x.children.push(i.id);
                }
            }
            p.items.insert(i.id, i);
        };
        add(item(
            1,
            "Living Room",
            ItemKind::Room,
            None,
            "roomdevice.c4i",
        ));
        add(item(
            10,
            "Roku Player",
            ItemKind::Device,
            Some(1),
            "roku.c4z",
        ));
        add(item(
            11,
            "Roku Apps",
            ItemKind::Proxy,
            Some(10),
            "media_service.c4i",
        ));
        add(item(
            12,
            "Roku",
            ItemKind::Proxy,
            Some(10),
            "media_player.c4i",
        ));
        add(item(
            13,
            "Roku App Switcher",
            ItemKind::Proxy,
            Some(10),
            "avswitch.c4i",
        ));
        add(item(
            20,
            "Netflix (Universal)",
            ItemKind::Device,
            Some(1),
            "um_netflix.c4z",
        ));
        add(item(
            21,
            "Netflix",
            ItemKind::Proxy,
            Some(20),
            "media_player.c4i",
        ));
        add(item(
            22,
            "Hulu (Universal)",
            ItemKind::Device,
            Some(1),
            "um_hulu.c4z",
        ));
        add(item(
            23,
            "Hulu",
            ItemKind::Proxy,
            Some(22),
            "media_player.c4i",
        ));
        add(item(30, "Tuner", ItemKind::Proxy, Some(1), "tuner.c4i"));
        let bind = |consumer_binding, provider_device, name: &str| Binding {
            consumer_device: 13,
            consumer_binding,
            provider_device,
            provider_binding: 3101,
            consumer_name: name.into(),
            classes: vec![MINI_APP.into()],
        };
        // Stored out of order: the list follows the connections.
        p.bindings = vec![bind(3102, 23, "App 2"), bind(3101, 21, "App 1")];
        let entry = |device, order| RoomListEntry {
            device,
            order,
            hidden: false,
        };
        let mut lists = RoomLists::default();
        lists.lists.insert(
            "OrderedWatchList".into(),
            vec![
                entry(13, u32::MAX),
                entry(21, 1),
                RoomListEntry {
                    device: 23,
                    order: 2,
                    hidden: true,
                },
            ],
        );
        lists
            .lists
            .insert("OrderedListenList".into(), vec![entry(30, u32::MAX)]);
        p.rooms.insert(1, lists);
        let mut cat = Catalog::default();
        cat.devices.insert(21, nav("um_netflix"));
        cat.devices.insert(12, nav("roku"));
        let mut ui = DeviceInfo::default();
        ui.capability_xml.insert(
            "UI".into(),
            r#"<UI><DeviceIcon>device</DeviceIcon><Icons><IconGroup id="device"><Icon width="300" height="300">controller://driver/roku/icons/apps/experience_300.png</Icon></IconGroup></Icons><Tabs><Tab><Name>Apps</Name><ScreenId>Apps</ScreenId></Tab></Tabs><Screens><Screen><Id>Apps</Id><DataCommand><Name>BrowseApps</Name><Type>PROTOCOL</Type></DataCommand></Screen></Screens></UI>"#.into(),
        );
        cat.devices.insert(11, ui);
        cat.devices.insert(
            10,
            DeviceInfo {
                item_image: Some("c4z:roku/icons/device_lg.png".into()),
                ..Default::default()
            },
        );
        (p, cat)
    }

    #[test]
    fn a_room_lists_its_visible_sources_in_order() {
        let (p, _) = project();
        assert_eq!(
            room_entries(&p, 1),
            vec![(Menu::Watch, 21), (Menu::Watch, 13), (Menu::Listen, 30)],
            "hand-ordered first, hidden left out"
        );
        assert!(room_entries(&p, 99).is_empty());
    }

    #[test]
    fn a_player_lists_the_apps_wired_to_its_app_switcher() {
        let (p, cat) = project();
        let s = source(&p, &cat, Some(1), Menu::Watch, 13);
        assert_eq!(
            s.content
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["Netflix", "Hulu"]
        );
        let netflix = &s.content[0];
        assert_eq!(netflix.key, "app:21");
        assert_eq!(
            netflix.artwork.as_deref(),
            Some("driver:um_netflix/icons/device/experience_300.png")
        );
        assert_eq!(netflix.steps, vec![room_step(1, Menu::Watch, 21)]);
        assert_eq!(
            serde_json::to_value(&netflix.steps[0]).unwrap(),
            serde_json::json!({ "device": 1, "command": "SELECT_VIDEO_DEVICE", "params": [{ "name": "deviceid", "type": "INTEGER", "value": "21" }] })
        );
        // Any proxy of the player has the same apps; without a room there's nothing to send.
        assert_eq!(apps(&p, &cat, None, Menu::Watch, 11).len(), 2);
        assert!(apps(&p, &cat, None, Menu::Watch, 11)[0].steps.is_empty());
        // The App Switcher has no art of its own; the device's package image is used.
        assert_eq!(
            s.artwork.as_deref(),
            Some("driver:roku/icons/device_lg.png")
        );
        assert_eq!(
            source(&p, &cat, Some(1), Menu::Watch, 11).browse,
            vec![Browse {
                proxy: 11,
                screen: "Apps".into(),
                label: Some("Apps".into()),
                command: "BrowseApps".into()
            }]
        );
    }

    #[test]
    fn a_minidriver_knows_what_it_opens_on() {
        let (p, cat) = project();
        assert_eq!(source(&p, &cat, Some(1), Menu::Watch, 21).app_of, Some(13));
        assert_eq!(app_of(&p, 20), Some(13), "asked by its device too");
        assert_eq!(app_of(&p, 13), None);
    }

    #[test]
    fn channels_select_the_tuner_then_tune_it() {
        let (p, cat) = project();
        assert!(is_tuner(&p, &cat, 30));
        assert!(!is_tuner(&p, &cat, 12));
        let ch = |id, number: &str, audio, image: &str| c4_media::Channel {
            id,
            device: 30,
            kind: if audio {
                c4_media::ChannelKind::Audio
            } else {
                c4_media::ChannelKind::Video
            },
            name: format!("K{id}"),
            channel: number.into(),
            genre: "Rock".into(),
            description: String::new(),
            audio_only: audio,
            image: image.into(),
        };
        let got = channels(
            &[
                ch(5, "101.1", true, ""),
                ch(6, "7.1", false, "/media/images/6.png"),
            ],
            Some(1),
            Menu::Listen,
            30,
        );
        assert_eq!(got[0].kind, ContentKind::Station);
        assert_eq!(got[0].number.as_deref(), Some("101.1"));
        assert_eq!(got[0].artwork, None);
        assert_eq!(
            got[0]
                .steps
                .iter()
                .map(|s| (s.device, s.command.as_str()))
                .collect::<Vec<_>>(),
            [(1, "SELECT_AUDIO_DEVICE"), (30, "SET_CHANNEL")]
        );
        assert_eq!(
            got[0].steps[1].params[0],
            StepParam {
                name: "CHANNEL".into(),
                kind: "STRING".into(),
                value: "101.1".into()
            }
        );
        assert_eq!(got[1].kind, ContentKind::Channel);
        assert_eq!(
            got[1].artwork.as_deref(),
            Some("controller:/media/images/6.png")
        );
        assert_eq!(
            channels(&[ch(5, "5", false, "")], None, Menu::Watch, 30)[0]
                .steps
                .len(),
            1,
            "no room: just the tune"
        );
    }

    #[test]
    fn favorites_are_the_rooms_pinned_items() {
        let (p, cat) = project();
        let sources = room_sources(&p, &cat, 1);
        let json = serde_json::json!({ "favorites": [
            { "id": 1, "path": "/v1/rooms/1/items/21", "menu": "watch", "locationId": 1, "username": "primaryuser" },
            { "id": 2, "path": "/v1/rooms/1/items/21", "locationId": 1 },
            { "id": 3, "path": "/v1/rooms/1/listen", "locationId": 1 },
            { "id": 4, "path": "/v1/rooms/2/items/30", "locationId": 2 },
            { "id": 5, "path": "/v1/rooms/1/items/30", "locationId": 1 },
            { "id": 6, "path": "/v1/rooms/1/items/999", "locationId": 1 },
        ]});
        let f = favorites(
            &p,
            &cat,
            1,
            &c4_project::navigator::parse_favorites(&json),
            &sources,
        );
        assert_eq!(
            f.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            ["favorite:21", "favorite:30"]
        );
        assert_eq!(f[0].steps, vec![room_step(1, Menu::Watch, 21)]);
        assert_eq!(
            f[1].steps,
            vec![room_step(1, Menu::Listen, 30)],
            "the menu it's listed in"
        );
        assert!(favorites(&p, &cat, 1, &[], &sources).is_empty());
    }
}
