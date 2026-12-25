//! The controller's digital-media scan (Composer's Media › Scanning settings, Scan Now and
//! Stop): which storage devices it scans for music and movies, how often, and what it does
//! with what it finds.
//!
//! `GetScanSchedule` reads the settings as one `<xml>` document, `SetScanSchedule` writes the
//! same document back, `StartDigitalScan` scans now with the same choices, `StopDigitalScan`
//! stops. The last three are sent async, with no reply. These match what Composer sends; none
//! has been seen answering (the Virtual Director doesn't serve them), so they are untested.
//! How a client learns that a scan finished isn't known either.

use control4_soap::soap::Call;
use control4_soap::xml::escape;
use serde::{Deserialize, Serialize};

/// The extensions Composer uses when the controller names none.
pub const DEFAULT_AUDIO: &[&str] = &[
    ".mp3", ".flac", ".m4a", ".ogg", ".wma", ".wav", ".aif", ".aiff",
];
pub const DEFAULT_VIDEO: &[&str] = &[
    "VIDEO_TS.IFO",
    ".iso",
    ".avi",
    ".wmv",
    ".mpg",
    ".mp4",
    ".mkv",
    ".mov",
    ".divx",
];

/// When the controller scans by itself.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    #[default]
    Never,
    /// Every `frequency` days.
    EveryNDays,
    /// On the weekdays in `days_of_week`.
    Weekdays,
}

impl ScanMode {
    fn code(self) -> u32 {
        match self {
            Self::Never => 0,
            Self::EveryNDays => 1,
            Self::Weekdays => 2,
        }
    }
}

/// The scan settings, as `GetScanSchedule` answers and `SetScanSchedule` takes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanSchedule {
    pub mode: ScanMode,
    /// Days between scans, for `every_n_days`.
    pub frequency: u32,
    /// Weekdays, for `weekdays`: Sunday 1, Monday 2, Tuesday 4 … Saturday 64.
    pub days_of_week: u32,
    /// Minutes after midnight.
    pub time_of_day: u32,
    /// The storage devices to scan.
    pub devices: Vec<u32>,
    pub audio_extensions: Vec<String>,
    pub video_extensions: Vec<String>,
    /// Look up album and movie details online.
    pub server_lookup: bool,
    /// Take cover art from that lookup.
    pub image_from_lookup: bool,
    /// Read titles from the files' tags.
    pub sync_from_tags: bool,
    /// Remove media whose files are gone.
    pub remove_stale: bool,
    pub playlists: bool,
    pub itunes: bool,
    /// Only written back when the controller reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mqa: Option<bool>,
}

impl Default for ScanSchedule {
    fn default() -> Self {
        Self {
            mode: ScanMode::Never,
            frequency: 1,
            days_of_week: 0,
            time_of_day: 180,
            devices: vec![],
            audio_extensions: DEFAULT_AUDIO.iter().map(|s| s.to_string()).collect(),
            video_extensions: DEFAULT_VIDEO.iter().map(|s| s.to_string()).collect(),
            server_lookup: true,
            image_from_lookup: false,
            sync_from_tags: true,
            remove_stale: true,
            playlists: true,
            itunes: false,
            mqa: None,
        }
    }
}

fn bool_text(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

impl ScanSchedule {
    /// `GetScanSchedule`'s `<xml>`, with Composer's defaults for anything missing.
    pub fn parse(xml: &str) -> Option<Self> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        let root = doc
            .descendants()
            .find(|n| n.has_tag_name("xml") || n.has_tag_name("mode"))?;
        let root = if root.has_tag_name("mode") {
            root.parent()?
        } else {
            root
        };
        let text = |name: &str| {
            root.children()
                .find(|c| c.has_tag_name(name))
                .and_then(|c| c.text())
                .map(|t| t.trim().to_string())
        };
        let flag = |name: &str, default: bool| {
            text(name)
                .map(|t| t.eq_ignore_ascii_case("true") || t == "1")
                .unwrap_or(default)
        };
        let list = |name: &str, item: &str| -> Option<Vec<String>> {
            let n = root.children().find(|c| c.has_tag_name(name))?;
            Some(
                n.children()
                    .filter(|c| c.has_tag_name(item))
                    .filter_map(|c| c.text())
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
            )
        };
        let d = Self::default();
        let mode = match text("mode").and_then(|m| m.parse::<u32>().ok()) {
            Some(1) => ScanMode::EveryNDays,
            Some(2) => ScanMode::Weekdays,
            _ => ScanMode::Never,
        };
        Some(Self {
            mode,
            frequency: text("frequency")
                .and_then(|t| t.parse().ok())
                .filter(|f| *f > 0)
                .unwrap_or(d.frequency),
            days_of_week: text("days_of_week")
                .and_then(|t| t.parse().ok())
                .map(|b: u32| b & 0x7f)
                .unwrap_or(0),
            time_of_day: text("time_of_day")
                .and_then(|t| t.parse().ok())
                .filter(|t| *t < 24 * 60)
                .unwrap_or(d.time_of_day),
            devices: list("device_ids", "id")
                .unwrap_or_default()
                .iter()
                .filter_map(|t| t.parse().ok())
                .collect(),
            audio_extensions: list("audio_extensions", "ext")
                .filter(|l| !l.is_empty())
                .unwrap_or(d.audio_extensions),
            video_extensions: list("video_extensions", "ext")
                .filter(|l| !l.is_empty())
                .unwrap_or(d.video_extensions),
            server_lookup: flag("do_server_lookup", true),
            image_from_lookup: flag("setImageFromLookup", false),
            sync_from_tags: flag("sync_items", true),
            remove_stale: flag("kill_orphans", true),
            playlists: flag("playlists", true),
            itunes: flag("iTunes", false),
            mqa: text("mqaEnabled").map(|t| t.eq_ignore_ascii_case("true")),
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.time_of_day >= 24 * 60 {
            return Err("the scan time is minutes after midnight, under 1440".into());
        }
        match self.mode {
            ScanMode::EveryNDays if self.frequency == 0 => {
                Err("scan at least every day (frequency 1 or more)".into())
            }
            ScanMode::Weekdays if self.days_of_week & 0x7f == 0 => {
                Err("pick at least one weekday to scan on".into())
            }
            _ => Ok(()),
        }
    }

    fn ext_list(tag: &str, items: &[String], item: &str) -> String {
        let inner: String = items
            .iter()
            .map(|e| format!("<{item}>{}</{item}>", escape(e.trim())))
            .collect();
        format!("<{tag}>{inner}</{tag}>")
    }

    fn devices_xml(&self) -> String {
        let ids: String = self
            .devices
            .iter()
            .map(|d| format!("<id>{d}</id>"))
            .collect();
        format!("<device_ids>{ids}</device_ids>")
    }

    /// The document `SetScanSchedule` takes.
    pub fn to_xml(&self) -> String {
        let mut s = format!(
            "<xml><mode>{}</mode><frequency>{}</frequency><days_of_week>{}</days_of_week><time_of_day>{}</time_of_day>{}{}{}",
            self.mode.code(),
            self.frequency,
            self.days_of_week & 0x7f,
            self.time_of_day,
            self.devices_xml(),
            Self::ext_list("audio_extensions", &self.audio_extensions, "ext"),
            Self::ext_list("video_extensions", &self.video_extensions, "ext"),
        );
        s.push_str(&format!(
            "<do_server_lookup>{}</do_server_lookup><setImageFromLookup>{}</setImageFromLookup><sync_items>{}</sync_items><kill_orphans>{}</kill_orphans><playlists>{}</playlists><iTunes>{}</iTunes>",
            bool_text(self.server_lookup),
            bool_text(self.image_from_lookup),
            bool_text(self.sync_from_tags),
            bool_text(self.remove_stale),
            bool_text(self.playlists),
            bool_text(self.itunes)
        ));
        if let Some(m) = self.mqa {
            s.push_str(&format!("<mqaEnabled>{}</mqaEnabled>", bool_text(m)));
        }
        s.push_str("</xml>");
        s
    }

    /// The document `StartDigitalScan` takes: the same choices, always adding new items, and
    /// without the cover-art flag (Composer leaves it out here).
    pub fn scan_now_xml(&self) -> String {
        format!(
            "<xml>{}{}{}<do_server_lookup>{}</do_server_lookup><sync_items>{}</sync_items><kill_orphans>{}</kill_orphans><add_items>True</add_items><playlists>{}</playlists><iTunes>{}</iTunes></xml>",
            self.devices_xml(),
            Self::ext_list("audio_extensions", &self.audio_extensions, "ext"),
            Self::ext_list("video_extensions", &self.video_extensions, "ext"),
            bool_text(self.server_lookup),
            bool_text(self.sync_from_tags),
            bool_text(self.remove_stale),
            bool_text(self.playlists),
            bool_text(self.itunes)
        )
    }
}

/// `GetScanSchedule`: a read, with no parameters.
pub fn schedule_call() -> Call {
    Call::new("GetScanSchedule")
}

/// A change to the controller's media scanning. Untested: no controller has answered these yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "scan", rename_all = "snake_case")]
pub enum ScanAction {
    /// Save the scan settings.
    SetSchedule { schedule: ScanSchedule },
    /// Scan these settings' devices now.
    ScanNow { schedule: ScanSchedule },
    /// Stop a scan that is running.
    Stop,
}

impl ScanAction {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::SetSchedule { schedule } => schedule.validate(),
            // Composer only offers Scan Now with a device ticked.
            Self::ScanNow { schedule } if schedule.devices.is_empty() => {
                Err("pick at least one storage device to scan".into())
            }
            Self::ScanNow { .. } | Self::Stop => Ok(()),
        }
    }

    /// The call Composer sends; every one is sent async.
    pub fn call(&self) -> Call {
        match self {
            Self::SetSchedule { schedule } => {
                Call::new("SetScanSchedule").xml("xml", schedule.to_xml())
            }
            Self::ScanNow { schedule } => {
                Call::new("StartDigitalScan").xml("xml", schedule.scan_now_xml())
            }
            Self::Stop => Call::new("StopDigitalScan"),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::SetSchedule { schedule } => {
                let when = match schedule.mode {
                    ScanMode::Never => "never by itself".to_string(),
                    ScanMode::EveryNDays if schedule.frequency == 1 => "every day".to_string(),
                    ScanMode::EveryNDays => format!("every {} days", schedule.frequency),
                    ScanMode::Weekdays => format!("on {}", weekdays(schedule.days_of_week)),
                };
                let at = if schedule.mode == ScanMode::Never {
                    String::new()
                } else {
                    format!(
                        " at {:02}:{:02}",
                        schedule.time_of_day / 60,
                        schedule.time_of_day % 60
                    )
                };
                format!(
                    "Set the media scan to run {when}{at} on {} storage device(s) (untested)",
                    schedule.devices.len()
                )
            }
            Self::ScanNow { schedule } => format!(
                "Scan {} storage device(s) for media now (untested)",
                schedule.devices.len()
            ),
            Self::Stop => "Stop the media scan (untested)".into(),
        }
    }
}

/// `days_of_week` in words: `Mon, Wed`.
pub fn weekdays(mask: u32) -> String {
    const NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let days: Vec<&str> = NAMES
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, n)| *n)
        .collect();
    if days.is_empty() {
        "no day".into()
    } else {
        days.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_settings_with_composers_defaults() {
        let s = ScanSchedule::parse("<xml><mode>2</mode><days_of_week>10</days_of_week><time_of_day>90</time_of_day><device_ids><id>45</id><id>46</id></device_ids><kill_orphans>False</kill_orphans><mqaEnabled>True</mqaEnabled></xml>").unwrap();
        assert_eq!(
            (s.mode, s.days_of_week, s.time_of_day, s.devices.clone()),
            (ScanMode::Weekdays, 10, 90, vec![45, 46])
        );
        assert!(!s.remove_stale && s.server_lookup && s.sync_from_tags);
        assert_eq!(s.audio_extensions.len(), DEFAULT_AUDIO.len());
        assert_eq!(s.mqa, Some(true));
        assert_eq!(weekdays(s.days_of_week), "Mon, Wed");
        let empty = ScanSchedule::parse("<xml/>").unwrap();
        assert_eq!(empty, ScanSchedule::default());
    }

    #[test]
    fn writes_what_composer_writes() {
        let s = ScanSchedule {
            mode: ScanMode::EveryNDays,
            frequency: 7,
            devices: vec![45],
            audio_extensions: vec![".mp3".into()],
            video_extensions: vec![".mkv".into()],
            ..Default::default()
        };
        let set = ScanAction::SetSchedule {
            schedule: s.clone(),
        }
        .call()
        .encode(true);
        assert!(
            set.contains(r#"name="SetScanSchedule""#) && set.contains(r#"async="True""#),
            "{set}"
        );
        assert!(set.contains("<param name=\"xml\" type=\"string\"><xml><mode>1</mode><frequency>7</frequency><days_of_week>0</days_of_week><time_of_day>180</time_of_day><device_ids><id>45</id></device_ids><audio_extensions><ext>.mp3</ext></audio_extensions>"), "{set}");
        assert!(
            !set.contains("mqaEnabled"),
            "not written unless the controller had it"
        );
        let now = ScanAction::ScanNow {
            schedule: s.clone(),
        }
        .call()
        .encode(true);
        assert!(
            now.contains("<add_items>True</add_items>")
                && !now.contains("setImageFromLookup")
                && now.contains(r#"name="StartDigitalScan""#),
            "{now}"
        );
        assert_eq!(
            ScanAction::Stop.call().encode(true),
            r#"<c4soap name="StopDigitalScan" session="0" operation="RWX" category="composer" async="True"></c4soap>"#
        );
        // Round trip.
        assert_eq!(ScanSchedule::parse(&s.to_xml()).unwrap(), s);
    }

    #[test]
    fn checks_settings() {
        assert!(
            ScanAction::ScanNow {
                schedule: ScanSchedule::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            ScanSchedule {
                mode: ScanMode::Weekdays,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            ScanSchedule {
                time_of_day: 1440,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(ScanSchedule::default().validate().is_ok());
        // Every scan call passes the media guard.
        let s = ScanSchedule {
            devices: vec![45],
            ..Default::default()
        };
        for a in [
            ScanAction::SetSchedule {
                schedule: s.clone(),
            },
            ScanAction::ScanNow { schedule: s },
            ScanAction::Stop,
        ] {
            assert!(crate::check(&a.call()).is_ok(), "{a:?}");
        }
        assert!(crate::check(&schedule_call()).is_ok());
    }
}
