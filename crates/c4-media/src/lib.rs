//! Director's media database, the part Composer's Media pages edit: the channel list of a tuner
//! (AM/FM, cable, satellite, UHF/VHF) and the digital-media scan settings ([`scan`]).
//!
//! A channel list is not a driver setting. Every channel is a broadcast record in Director's
//! media database, keyed by the tuner's device id: `BROADCAST_AUDIO` for radio stations,
//! `BROADCAST_VIDEO` for TV channels. `GetMediaByDevice` reads them, `AddMediaInfo` adds one
//! (answered with the new id), `ModifyMediaInfo` and `RemoveMediaData` change and delete one and
//! are answered only by the `OnMediaInfoModified` / `OnMediaDataRemoved` events. The channel or
//! station number travels in the `location` param, never inside the `info` XML.
//!
//! [`check`] is the guard every media call goes through before it is sent: Director crashes on a
//! media call that lacks a parameter it needs (a `GetMediaInfo` with none restarted one, a
//! `GetMediaByDevice` without its `type` another), so a call that isn't complete is refused here,
//! and a media method whose parameters aren't known is refused outright.
//!
//! What this crate is NOT: a client (callers send the calls and wait for the events), or the
//! cloud channel-lineup search Composer offers.

pub mod scan;

use control4_soap::soap::{Call, Value};
use control4_soap::xml::escape;
use serde::{Deserialize, Serialize};

/// A media record's type, as Director spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaType {
    Album,
    Playlist,
    Song,
    Movie,
    BroadcastAudio,
    BroadcastVideo,
}

impl MediaType {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Album => "ALBUM",
            Self::Playlist => "PLAYLIST",
            Self::Song => "SONG",
            Self::Movie => "MOVIE",
            Self::BroadcastAudio => "BROADCAST_AUDIO",
            Self::BroadcastVideo => "BROADCAST_VIDEO",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Album,
            Self::Playlist,
            Self::Song,
            Self::Movie,
            Self::BroadcastAudio,
            Self::BroadcastVideo,
        ]
        .into_iter()
        .find(|t| t.wire() == s)
    }
}

// ---- the guard -------------------------------------------------------------------------------

/// The media methods openComposer knows the parameters of, with the ones each one needs.
/// Method names and parameters match what Composer sends.
const REQUIRED: &[(&str, &[&str])] = &[
    ("GetMediaInfo", &["idmedia", "type"]),
    ("GetMediaByDevice", &["iddevice", "type"]),
    ("GetMediaByType", &["type"]),
    ("AddMediaInfo", &["iddevice", "type", "location", "info"]),
    (
        "ModifyMediaInfo",
        &["iddevice", "idmedia", "type", "location", "info"],
    ),
    ("RemoveMediaData", &["iddevice", "idmedia", "type"]),
    ("RemoveMediaByDevice", &["iddevice", "type"]),
    ("GetSongsByAlbum", &["idmedia"]),
    ("GetStoredAudio", &["iddevices", "type"]),
    ("SongExists", &["iddevice", "location"]),
    ("GetAlbumID", &["location", "iddevice", "title", "artist"]),
    ("AddSongToPlaylist", &["idplaylist", "idsong", "sequence"]),
    ("RemoveSongFromPlaylist", &["idplaylist", "idsong"]),
    ("RemoveAllPlaylists", &[]),
    ("GetScanSchedule", &[]),
    ("SetScanSchedule", &["xml"]),
    ("StartDigitalScan", &["xml"]),
    ("StopDigitalScan", &[]),
];

/// Words in the name of a media-database or scanner method. One of these not in [`REQUIRED`]
/// has parameters nobody has written down, so it isn't sent at all.
const MEDIA_WORDS: &[&str] = &[
    "Media",
    "Song",
    "Album",
    "Playlist",
    "Broadcast",
    "StoredAudio",
    "StoredVideo",
    "Scan",
];

/// Media-plugin methods that are known to exist but are deliberately left alone.
/// `ReloadDatabase` is what Load Project sends after `Download`; it takes no parameters.
const NOT_MEDIA: &[&str] = &["ReloadDatabase"];

/// Whether `method` is a media-database or media-scan method (and so goes through [`check`]).
pub fn is_media_method(method: &str) -> bool {
    !NOT_MEDIA.contains(&method)
        && (REQUIRED.iter().any(|(m, _)| *m == method)
            || MEDIA_WORDS.iter().any(|w| method.contains(w)))
}

/// Refuse a media call that would reach Director without a parameter it needs. Any other call
/// passes. Present means there, and not empty: an id above 0, text that isn't blank, and a
/// `type` Director knows for that method.
pub fn check(call: &Call) -> Result<(), String> {
    let method = call.method.as_str();
    if !is_media_method(method) {
        return Ok(());
    }
    let Some((_, needs)) = REQUIRED.iter().find(|(m, _)| *m == method) else {
        return Err(format!(
            "{method} isn't sent: its parameters aren't known, and a media call Director doesn't expect can crash it"
        ));
    };
    let get = |name: &str| call.params.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    for &name in *needs {
        let ok = match get(name) {
            None => false,
            Some(Value::Number(n)) => *n > 0 || (name == "sequence" && *n == 0),
            Some(Value::String(s) | Value::XmlString(s)) => !s.trim().is_empty(),
            Some(Value::Bool(_)) => true,
        };
        if !ok {
            return Err(format!(
                "{method} isn't sent without its {name}: Director can crash on a media call missing a parameter"
            ));
        }
    }
    if needs.contains(&"type") {
        let t = match get("type") {
            Some(Value::String(s) | Value::XmlString(s)) => s.as_str(),
            _ => "",
        };
        let ok = match method {
            "RemoveMediaByDevice" => t == "ALL" || MediaType::parse(t).is_some(),
            "GetStoredAudio" => t == "ALBUM_WITH_TRACKS",
            _ => MediaType::parse(t).is_some(),
        };
        if !ok {
            return Err(format!(
                "{method} isn't sent with type “{t}”: it takes one of ALBUM, PLAYLIST, SONG, MOVIE, BROADCAST_AUDIO, BROADCAST_VIDEO"
            ));
        }
    }
    Ok(())
}

// ---- channel lists ---------------------------------------------------------------------------

/// Radio stations or TV channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// `BROADCAST_AUDIO`: AM, FM, satellite and internet radio.
    Audio,
    /// `BROADCAST_VIDEO`: cable, satellite and off-air (UHF/VHF) TV.
    Video,
}

impl ChannelKind {
    pub fn media_type(self) -> MediaType {
        match self {
            Self::Audio => MediaType::BroadcastAudio,
            Self::Video => MediaType::BroadcastVideo,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Audio => "station",
            Self::Video => "channel",
        }
    }
}

/// One channel as Director has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Channel {
    /// The record's id in the media database (`idmedia`).
    pub id: u32,
    pub device: u32,
    pub kind: ChannelKind,
    pub name: String,
    /// The channel or station number as text: `101.1`, `1080`, `5`, `7.1`.
    pub channel: String,
    pub genre: String,
    pub description: String,
    pub audio_only: bool,
    /// The record's `img`: where its logo is, when it has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
}

/// What a channel is set to: the fields Composer's channel editor has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChannelSpec {
    pub name: String,
    /// The channel or station number as text, e.g. `101.1` or `7.1`.
    pub channel: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub description: String,
}

impl ChannelSpec {
    pub fn of(c: &Channel) -> Self {
        Self {
            name: c.name.clone(),
            channel: c.channel.clone(),
            genre: c.genre.clone(),
            description: c.description.clone(),
        }
    }

    /// Composer refuses an empty name or an empty channel.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a channel needs a name".into());
        }
        if self.channel.trim().is_empty() {
            return Err("a channel needs its number (e.g. 101.1 or 7.1)".into());
        }
        Ok(())
    }

    /// The `info` XML Composer writes. It leaves `location` and `img` out: the number goes in
    /// the `location` param. `audio_only` follows the record's type.
    pub fn info_xml(&self, kind: ChannelKind) -> String {
        format!(
            "<broadcast><name>{}</name><description>{}</description><genre>{}</genre><audio_only>{}</audio_only><cover_art></cover_art></broadcast>",
            escape(self.name.trim()),
            escape(self.description.trim()),
            escape(self.genre.trim()),
            if kind == ChannelKind::Audio {
                "True"
            } else {
                "False"
            }
        )
    }
}

/// `GetMediaByDevice` for one kind of channel. Composer reads a tuner's list with two of these,
/// one per kind, and merges them.
pub fn list_call(device: u32, kind: ChannelKind) -> Call {
    Call::new("GetMediaByDevice")
        .num("iddevice", device)
        .str("type", kind.media_type().wire())
}

/// Every `<broadcast>` record in a reply to [`list_call`] for `kind`, at any depth (the list
/// comes as `<broadcasts>`).
pub fn parse_channels(xml: &str, kind: ChannelKind) -> Vec<Channel> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return vec![];
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("broadcast"))
        .filter_map(|b| {
            let t = |name: &str| {
                b.children()
                    .find(|c| c.has_tag_name(name))
                    .and_then(|c| c.text())
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            let id = t("id").parse().ok().filter(|id| *id > 0)?;
            Some(Channel {
                id,
                device: t("device_id").parse().unwrap_or(0),
                kind,
                name: t("name"),
                channel: t("location"),
                genre: t("genre"),
                description: t("description"),
                audio_only: t("audio_only").eq_ignore_ascii_case("true"),
                image: t("img"),
            })
        })
        .collect()
}

/// A tuner's channels sorted the way a person reads a lineup: by number, then name.
pub fn sort_channels(list: &mut [Channel]) {
    let key = |c: &Channel| {
        c.channel
            .split(['.', '-'])
            .map(|p| p.trim().parse::<u64>().unwrap_or(u64::MAX))
            .collect::<Vec<_>>()
    };
    list.sort_by(|a, b| {
        key(a)
            .cmp(&key(b))
            .then_with(|| a.channel.cmp(&b.channel))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// A change to one tuner's channel list. Closed set, so the approval card says exactly what
/// happens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChannelChange {
    Add {
        kind: ChannelKind,
        channel: ChannelSpec,
        /// The id Director gave the new channel, filled in once it is added (for undo).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        id: Option<u32>,
    },
    Modify {
        id: u32,
        kind: ChannelKind,
        channel: ChannelSpec,
        /// What it was, filled in from the list just before the change (for undo).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        before: Option<ChannelSpec>,
    },
    Remove {
        id: u32,
        kind: ChannelKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        before: Option<ChannelSpec>,
    },
}

impl ChannelChange {
    pub fn kind(&self) -> ChannelKind {
        match self {
            Self::Add { kind, .. } | Self::Modify { kind, .. } | Self::Remove { kind, .. } => *kind,
        }
    }

    /// The channel this change edits or deletes (`None` for an add until Director answers).
    pub fn id(&self) -> Option<u32> {
        match self {
            Self::Add { id, .. } => *id,
            Self::Modify { id, .. } | Self::Remove { id, .. } => Some(*id),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Add { channel, .. } | Self::Modify { channel, .. } => channel.validate()?,
            Self::Remove { .. } => {}
        }
        match self.id() {
            Some(0) => Err("a channel id is required".into()),
            _ => Ok(()),
        }
    }

    /// Composer refuses a channel whose name and number another channel on the tuner already
    /// has. `existing` is the tuner's list as it is now.
    pub fn check_against(&self, existing: &[Channel]) -> Result<(), String> {
        let (spec, except) = match self {
            Self::Add { channel, .. } => (channel, None),
            Self::Modify { channel, id, .. } => (channel, Some(*id)),
            Self::Remove { id, .. } => {
                return if existing.iter().any(|c| c.id == *id) {
                    Ok(())
                } else {
                    Err(format!(
                        "this tuner has no channel #{id}; read its list again"
                    ))
                };
            }
        };
        if let Some(id) = except
            && !existing.iter().any(|c| c.id == id)
        {
            return Err(format!(
                "this tuner has no channel #{id}; read its list again"
            ));
        }
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        match existing.iter().find(|c| {
            Some(c.id) != except && same(&c.name, &spec.name) && same(&c.channel, &spec.channel)
        }) {
            Some(c) => Err(format!(
                "this tuner already has “{}” on {} (#{})",
                c.name, c.channel, c.id
            )),
            None => Ok(()),
        }
    }

    /// The call Composer sends. Add is answered with the new id; modify and remove are sent
    /// async and answered by [`Self::event`].
    pub fn call(&self, device: u32) -> Call {
        let t = self.kind().media_type().wire();
        match self {
            Self::Add { kind, channel, .. } => Call::new("AddMediaInfo")
                .num("iddevice", device)
                .str("type", t)
                .str("location", channel.channel.trim())
                .xml("info", channel.info_xml(*kind)),
            Self::Modify {
                id, kind, channel, ..
            } => Call::new("ModifyMediaInfo")
                .num("iddevice", device)
                .num("idmedia", *id)
                .str("type", t)
                .str("location", channel.channel.trim())
                .xml("info", channel.info_xml(*kind)),
            // This order is the one Composer uses on the wire.
            Self::Remove { id, .. } => Call::new("RemoveMediaData")
                .num("iddevice", device)
                .num("idmedia", *id)
                .str("type", t),
        }
    }

    /// Whether Composer sends it async (no reply; the event says it happened).
    pub fn is_async(&self) -> bool {
        !matches!(self, Self::Add { .. })
    }

    /// The event Director raises once the change is made.
    pub fn event(&self) -> &'static str {
        match self {
            Self::Add { .. } => "OnMediaInfoAdded",
            Self::Modify { .. } => "OnMediaInfoModified",
            Self::Remove { .. } => "OnMediaDataRemoved",
        }
    }

    /// One line for an approval card. `device` is the tuner's name.
    pub fn describe(&self, device: &str) -> String {
        let what = self.kind().label();
        match self {
            Self::Add { channel, .. } => format!(
                "Add {what} {} “{}” to {device}",
                channel.channel.trim(),
                channel.name.trim()
            ),
            Self::Modify {
                id,
                channel,
                before,
                ..
            } => match before {
                Some(b) => format!(
                    "Change {what} {} “{}” on {device} to {} “{}”",
                    b.channel,
                    b.name,
                    channel.channel.trim(),
                    channel.name.trim()
                ),
                None => format!(
                    "Change {what} #{id} on {device} to {} “{}”",
                    channel.channel.trim(),
                    channel.name.trim()
                ),
            },
            Self::Remove { id, before, .. } => match before {
                Some(b) => format!("Delete {what} {} “{}” from {device}", b.channel, b.name),
                None => format!("Delete {what} #{id} from {device}"),
            },
        }
    }

    /// The change that takes this one back, once it has been made (an add needs its id, the
    /// others what the channel was). `None` when that isn't known.
    pub fn undo(&self) -> Option<Self> {
        match self {
            Self::Add { kind, channel, id } => Some(Self::Remove {
                id: (*id)?,
                kind: *kind,
                before: Some(channel.clone()),
            }),
            Self::Modify {
                id,
                kind,
                channel,
                before,
            } => Some(Self::Modify {
                id: *id,
                kind: *kind,
                channel: before.clone()?,
                before: Some(channel.clone()),
            }),
            // It comes back as a new record, with a new id.
            Self::Remove { kind, before, .. } => Some(Self::Add {
                kind: *kind,
                channel: before.clone()?,
                id: None,
            }),
        }
    }
}

/// The new id in `AddMediaInfo`'s reply body (a bare integer; `0` means it wasn't added).
pub fn added_id(body: &str) -> Option<u32> {
    body.trim().parse::<u32>().ok().filter(|id| *id > 0)
}

/// Whether a tuner keeps a channel list, from its driver's `<capabilities>`: Composer offers
/// one for every device that declares a `broadcast_search_type` (FM, AM, CABLE,
/// OFF_AIR_BROADCAST, DIRECTV…). Returns that search type and the kind new channels default to
/// (`audio_only_default`).
pub fn tuner_kind<'a>(
    capabilities: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<(String, ChannelKind)> {
    let mut search = None;
    let mut audio = false;
    for (k, v) in capabilities {
        match k {
            "broadcast_search_type" if !v.trim().is_empty() && !v.eq_ignore_ascii_case("NONE") => {
                search = Some(v.trim().to_string())
            }
            "audio_only_default" => audio = v.trim().eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    let search = search?;
    // Radio searches are audio even when the driver doesn't say so.
    let radio = ["FM", "AM", "XM", "SIRIUS", "INTERNET_RADIO"]
        .iter()
        .any(|r| search.eq_ignore_ascii_case(r));
    Some((
        search,
        if audio || radio {
            ChannelKind::Audio
        } else {
            ChannelKind::Video
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guard_refuses_media_calls_missing_a_parameter() {
        // The two calls that crashed a Director.
        assert!(check(&Call::new("GetMediaInfo")).is_err());
        assert!(check(&Call::new("GetMediaByDevice").num("iddevice", 549)).is_err());
        // Complete ones pass.
        assert!(
            check(
                &Call::new("GetMediaInfo")
                    .num("idmedia", 3)
                    .str("type", "BROADCAST_AUDIO")
            )
            .is_ok()
        );
        assert!(check(&list_call(549, ChannelKind::Audio)).is_ok());
        // Zero ids and blank text count as missing.
        assert!(
            check(
                &Call::new("GetMediaByDevice")
                    .num("iddevice", 0)
                    .str("type", "BROADCAST_AUDIO")
            )
            .is_err()
        );
        assert!(
            check(
                &Call::new("RemoveMediaData")
                    .num("iddevice", 549)
                    .num("idmedia", 1)
                    .str("type", " ")
            )
            .is_err()
        );
        // A type the method doesn't take.
        assert!(
            check(
                &Call::new("GetMediaByDevice")
                    .num("iddevice", 549)
                    .str("type", "ALL")
            )
            .is_err()
        );
        assert!(
            check(
                &Call::new("RemoveMediaByDevice")
                    .num("iddevice", 549)
                    .str("type", "ALL")
            )
            .is_ok()
        );
        assert!(
            check(
                &Call::new("GetStoredAudio")
                    .xml(
                        "iddevices",
                        "<sources><source><id>45</id></source></sources>"
                    )
                    .str("type", "ALBUM_WITH_TRACKS")
            )
            .is_ok()
        );
        // AddMediaInfo needs its number and its info.
        let add = ChannelChange::Add {
            kind: ChannelKind::Audio,
            channel: ChannelSpec {
                name: "KXYZ".into(),
                channel: "101.1".into(),
                ..Default::default()
            },
            id: None,
        };
        assert!(check(&add.call(549)).is_ok());
        assert!(
            check(
                &Call::new("AddMediaInfo")
                    .num("iddevice", 549)
                    .str("type", "BROADCAST_AUDIO")
                    .str("location", "101.1")
            )
            .is_err()
        );
        // Sequence 0 is a real position in a playlist.
        assert!(
            check(
                &Call::new("AddSongToPlaylist")
                    .num("idplaylist", 2)
                    .num("idsong", 9)
                    .num("sequence", 0)
            )
            .is_ok()
        );
    }

    #[test]
    fn unknown_media_methods_are_refused_and_others_pass() {
        assert!(check(&Call::new("GetBroadcastGenres")).is_err());
        assert!(check(&Call::new("GetMediaByDevices").num("iddevice", 1)).is_err());
        assert!(check(&Call::new("GetScanStatus")).is_err());
        assert!(check(&Call::new("GetScanSchedule")).is_ok());
        assert!(check(&Call::new("GetItems")).is_ok());
        assert!(check(&Call::new("ReloadDatabase")).is_ok());
        assert!(check(&Call::new("GetZigbeeMeshInfo").num("iddevice", 30)).is_ok());
    }

    #[test]
    fn channel_calls_match_composer() {
        let spec = ChannelSpec {
            name: "K&XYZ".into(),
            channel: " 101.1 ".into(),
            genre: "Rock".into(),
            description: String::new(),
        };
        let add = ChannelChange::Add {
            kind: ChannelKind::Audio,
            channel: spec.clone(),
            id: None,
        }
        .call(549)
        .encode(false);
        assert!(add.contains(r#"name="AddMediaInfo""#), "{add}");
        assert!(add.contains(r#"<param name="iddevice" type="number">549</param><param name="type" type="string">BROADCAST_AUDIO</param><param name="location" type="string">101.1</param>"#), "{add}");
        // The number stays out of info, which goes in raw with the name escaped.
        assert!(add.contains(r#"<param name="info" type="string"><broadcast><name>K&amp;XYZ</name><description></description><genre>Rock</genre><audio_only>True</audio_only><cover_art></cover_art></broadcast></param>"#), "{add}");

        let modify = ChannelChange::Modify {
            id: 7,
            kind: ChannelKind::Video,
            channel: spec,
            before: None,
        };
        let m = modify.call(783).encode(true);
        assert!(
            m.contains(r#"async="True""#)
                && m.contains(r#"<param name="idmedia" type="number">7</param>"#)
                && m.contains("<audio_only>False</audio_only>"),
            "{m}"
        );
        assert_eq!(modify.event(), "OnMediaInfoModified");

        let rm = ChannelChange::Remove {
            id: 7,
            kind: ChannelKind::Video,
            before: None,
        }
        .call(783)
        .encode(true);
        assert!(rm.contains(r#"<param name="iddevice" type="number">783</param><param name="idmedia" type="number">7</param><param name="type" type="string">BROADCAST_VIDEO</param>"#), "{rm}");
    }

    #[test]
    fn reads_a_tuner_list() {
        // The shape the Virtual Director answered with.
        let xml = "<c4soap name=\"GetMediaByDevice\" result=\"1\"><broadcasts><broadcast><id>1</id><device_id>549</device_id><name>KXYZ</name><location>101.1</location><audio_only>True</audio_only><genre>Rock</genre><description/><img/></broadcast><broadcast><id>2</id><device_id>549</device_id><name>KABC</name><location>99.5</location><audio_only>True</audio_only><genre/><description/><img/></broadcast></broadcasts></c4soap>";
        let mut list = parse_channels(xml, ChannelKind::Audio);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (
                list[0].id,
                list[0].device,
                list[0].channel.as_str(),
                list[0].audio_only
            ),
            (1, 549, "101.1", true)
        );
        sort_channels(&mut list);
        assert_eq!(list[0].name, "KABC");
        assert!(parse_channels("<broadcasts/>", ChannelKind::Video).is_empty());
        assert!(
            parse_channels("<broadcast/>", ChannelKind::Video).is_empty(),
            "an unknown id answers an empty record"
        );
        assert_eq!(added_id("1"), Some(1));
        assert_eq!(added_id("0"), None);
    }

    #[test]
    fn duplicates_and_blanks_are_refused() {
        let have = vec![Channel {
            id: 1,
            device: 549,
            kind: ChannelKind::Audio,
            name: "KXYZ".into(),
            channel: "101.1".into(),
            genre: String::new(),
            description: String::new(),
            audio_only: true,
            image: String::new(),
        }];
        let spec = |n: &str, c: &str| ChannelSpec {
            name: n.into(),
            channel: c.into(),
            ..Default::default()
        };
        let add = |s| ChannelChange::Add {
            kind: ChannelKind::Audio,
            channel: s,
            id: None,
        };
        assert!(add(spec("kxyz", "101.1")).check_against(&have).is_err());
        assert!(add(spec("KXYZ", "101.3")).check_against(&have).is_ok());
        assert!(add(spec("", "101.3")).validate().is_err());
        assert!(add(spec("KXYZ", " ")).validate().is_err());
        // A channel keeps its own name and number when edited.
        let same = ChannelChange::Modify {
            id: 1,
            kind: ChannelKind::Audio,
            channel: spec("KXYZ", "101.1"),
            before: None,
        };
        assert!(same.check_against(&have).is_ok());
        let gone = ChannelChange::Remove {
            id: 9,
            kind: ChannelKind::Audio,
            before: None,
        };
        assert!(gone.check_against(&have).is_err());
    }

    #[test]
    fn undo_puts_a_channel_back() {
        let s = ChannelSpec {
            name: "KXYZ".into(),
            channel: "101.1".into(),
            ..Default::default()
        };
        let t = ChannelSpec {
            name: "KXYZ-FM".into(),
            channel: "101.1".into(),
            ..Default::default()
        };
        assert_eq!(
            ChannelChange::Add {
                kind: ChannelKind::Audio,
                channel: s.clone(),
                id: None
            }
            .undo(),
            None
        );
        assert_eq!(
            ChannelChange::Add {
                kind: ChannelKind::Audio,
                channel: s.clone(),
                id: Some(4)
            }
            .undo(),
            Some(ChannelChange::Remove {
                id: 4,
                kind: ChannelKind::Audio,
                before: Some(s.clone())
            })
        );
        assert_eq!(
            ChannelChange::Modify {
                id: 4,
                kind: ChannelKind::Audio,
                channel: t.clone(),
                before: Some(s.clone())
            }
            .undo(),
            Some(ChannelChange::Modify {
                id: 4,
                kind: ChannelKind::Audio,
                channel: s.clone(),
                before: Some(t)
            })
        );
        assert_eq!(
            ChannelChange::Remove {
                id: 4,
                kind: ChannelKind::Audio,
                before: Some(s.clone())
            }
            .undo(),
            Some(ChannelChange::Add {
                kind: ChannelKind::Audio,
                channel: s,
                id: None
            })
        );
    }

    #[test]
    fn tuners_are_known_by_their_search_type() {
        let caps = |pairs: &[(&'static str, &'static str)]| tuner_kind(pairs.iter().copied());
        assert_eq!(
            caps(&[
                ("audio_only_default", "true"),
                ("broadcast_search_type", "FM")
            ]),
            Some(("FM".into(), ChannelKind::Audio))
        );
        assert_eq!(
            caps(&[
                ("broadcast_search_type", "OFF_AIR_BROADCAST"),
                ("media_type", "8")
            ]),
            Some(("OFF_AIR_BROADCAST".into(), ChannelKind::Video))
        );
        assert_eq!(
            caps(&[("broadcast_search_type", "AM")]),
            Some(("AM".into(), ChannelKind::Audio))
        );
        assert_eq!(caps(&[("media_type", "2")]), None);
        assert_eq!(caps(&[("broadcast_search_type", "NONE")]), None);
    }
}
