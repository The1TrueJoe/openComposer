//! The draft plan: rooms, the equipment in each, the driver picked for it and the connections
//! suggested between items. It is what the check screen edits, what the export writes and what
//! loading reads, so every field has a default and an edited plan round-trips through JSON.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A draft project read from a proposal.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    /// The file it was read from.
    #[serde(default)]
    pub source: String,
    /// How the equipment was found: `tables` (column headings), `lines` ("Room: item" and room
    /// headings) or `agent` (the in-app agent read the text).
    #[serde(default)]
    pub read_by: String,
    #[serde(default)]
    pub rooms: Vec<Room>,
    /// Connections such a system usually has. Proposals only: nothing is wired unless accepted.
    #[serde(default)]
    pub connections: Vec<Suggestion>,
    /// Things to check: lines that looked like equipment but had no room, sources that didn't answer.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Room {
    pub name: String,
    #[serde(default)]
    pub items: Vec<Item>,
}

/// One line of the proposal: a piece of equipment, how many, and the driver for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    /// Stable within the plan (`i1`, `i2`…): connections name items by it.
    pub id: String,
    /// The device name to use in the project. Several units are numbered after it.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "one")]
    pub quantity: u32,
    #[serde(default)]
    pub kind: Kind,
    /// A keypad's button count, when the proposal says.
    #[serde(default)]
    pub buttons: Option<u32>,
    /// The driver to add it with; none means it isn't loaded.
    #[serde(default)]
    pub driver: Option<DriverPick>,
    /// Other drivers that might fit, best first.
    #[serde(default)]
    pub candidates: Vec<DriverPick>,
    /// How sure the pick is.
    #[serde(default)]
    pub confidence: Confidence,
    /// Left out of the project: equipment with no driver (speakers, mounts, cable, labour), or
    /// the person said so.
    #[serde(default)]
    pub skip: bool,
    /// Where it was read: page and the text as it stood.
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub line: String,
}

fn one() -> u32 {
    1
}

/// What an item is, which decides the drivers searched for and the connections suggested.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tv,
    Projector,
    Receiver,
    Amplifier,
    Soundbar,
    Matrix,
    VideoSource,
    AudioSource,
    Speaker,
    Keypad,
    Lighting,
    Thermostat,
    Camera,
    Doorbell,
    Lock,
    Controller,
    Touchscreen,
    Remote,
    Network,
    Power,
    /// Mounts, cable, racks, labour: nothing to add to a project.
    Passive,
    #[default]
    Other,
}

impl Kind {
    /// What people call it, for default device names.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Tv => "TV",
            Kind::Projector => "Projector",
            Kind::Receiver => "Receiver",
            Kind::Amplifier => "Amplifier",
            Kind::Soundbar => "Soundbar",
            Kind::Matrix => "Matrix",
            Kind::VideoSource => "Video source",
            Kind::AudioSource => "Audio source",
            Kind::Speaker => "Speakers",
            Kind::Keypad => "Keypad",
            Kind::Lighting => "Light",
            Kind::Thermostat => "Thermostat",
            Kind::Camera => "Camera",
            Kind::Doorbell => "Door station",
            Kind::Lock => "Lock",
            Kind::Controller => "Controller",
            Kind::Touchscreen => "Touch screen",
            Kind::Remote => "Remote",
            Kind::Network => "Network",
            Kind::Power => "Power",
            Kind::Passive => "Accessory",
            Kind::Other => "Device",
        }
    }

    /// Kinds that never get a driver of their own.
    pub fn needs_no_driver(self) -> bool {
        matches!(self, Kind::Speaker | Kind::Passive)
    }

    /// Words a fitting driver's name or proxies contain.
    pub fn driver_words(self) -> &'static [&'static str] {
        match self {
            Kind::Tv => &["tv", "television", "display"],
            Kind::Projector => &["projector", "tv"],
            Kind::Receiver => &["receiver", "avswitch", "avr"],
            Kind::Amplifier => &["amplifier", "amp", "avswitch", "receiver"],
            Kind::Soundbar => &["soundbar", "receiver"],
            Kind::Matrix => &["matrix", "switch", "avswitch"],
            Kind::VideoSource => &["mediaplayer", "media", "player", "satellite", "cable", "bluray", "dvd", "streaming", "tuner"],
            Kind::AudioSource => &["media", "player", "streaming", "tuner", "audio"],
            Kind::Keypad => &["keypad", "button"],
            Kind::Lighting => &["light", "dimmer", "switch"],
            Kind::Thermostat => &["thermostat", "hvac"],
            Kind::Camera => &["camera", "nvr"],
            Kind::Doorbell => &["doorbell", "intercom", "camera", "door"],
            Kind::Lock => &["lock"],
            Kind::Controller => &["controller"],
            Kind::Touchscreen => &["touch", "screen", "navigator"],
            Kind::Remote => &["remote"],
            Kind::Network => &["network", "switch", "router"],
            Kind::Power => &["power", "pdu", "outlet", "ups"],
            Kind::Speaker | Kind::Passive | Kind::Other => &[],
        }
    }
}

/// How well the picked driver fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Nothing fits: the item is flagged.
    #[default]
    None,
    /// The maker fits but not the model: pick one by hand.
    Low,
    /// The maker and the kind of device fit.
    Medium,
    /// The model is in the driver's list.
    High,
}

impl Confidence {
    pub fn of(score: f32) -> Self {
        if score >= 0.8 {
            Confidence::High
        } else if score >= 0.5 {
            Confidence::Medium
        } else if score >= 0.25 {
            Confidence::Low
        } else {
            Confidence::None
        }
    }
}

/// A driver for an item, from one of the sources openComposer searches.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DriverPick {
    pub filename: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub model: String,
    /// `controller`, `library`, `control4` or `openc4drivers`.
    #[serde(default)]
    pub source: String,
    /// Where to install it from when the controller lacks it, as install_driver takes it
    /// (`online`, `registry:<id>`); none for a file already on the controller or in the library.
    #[serde(default)]
    pub install_from: Option<String>,
    #[serde(default)]
    pub score: f32,
    /// Why it was picked, in words.
    #[serde(default)]
    pub reason: String,
}

/// A connection the plan's equipment usually has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Suggestion {
    pub id: String,
    #[serde(default)]
    pub kind: Link,
    /// The item that sends (a source, a receiver, an amplifier).
    pub from: String,
    /// Which unit of it, when there are several (1-based).
    #[serde(default = "one")]
    pub from_unit: u32,
    /// The item that takes it in; none for an amplifier zone, which goes to `room`.
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default = "one")]
    pub to_unit: u32,
    /// For a zone: the room it plays in, and the amplifier output it uses (1-based).
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub output: Option<u32>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub reason: String,
    /// Ticked by the person. Only accepted suggestions are proposed when the plan is loaded.
    #[serde(default)]
    pub accepted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// Picture (and sound) over HDMI.
    #[default]
    Video,
    /// Sound only.
    Audio,
    /// An amplifier output playing in a room.
    Zone,
}

impl Plan {
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.rooms.iter().flat_map(|r| r.items.iter()).find(|i| i.id == id)
    }

    /// The room an item is in.
    pub fn room_of(&self, id: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.items.iter().any(|i| i.id == id))
    }

    /// Items that will become devices: not skipped and with a driver.
    pub fn loadable(&self) -> impl Iterator<Item = (&Room, &Item)> {
        self.rooms.iter().flat_map(|r| r.items.iter().filter(|i| !i.skip && i.driver.is_some()).map(move |i| (r, i)))
    }

    /// Items that need a driver and have none: what the check screen flags.
    pub fn unmatched(&self) -> impl Iterator<Item = &Item> {
        self.rooms.iter().flat_map(|r| r.items.iter()).filter(|i| !i.skip && i.driver.is_none())
    }
}
