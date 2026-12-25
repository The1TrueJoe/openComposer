//! "Check for driver updates": which driver files a project uses have a newer version in
//! Control4's database ([`crate::drivers`]) or the Open C4 Drivers registry
//! ([`crate::registry`]).
//!
//! Driver versions are the integer `<version>` in `driver.xml`; both sources publish it. This
//! module only compares; fetching is in those two modules, and applying an update is the
//! Driver Update agent's job ([`crate::driver_update`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A driver file the project uses, at the version its devices report.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Installed {
    pub filename: String,
    /// The driver's name, for the list.
    pub name: String,
    /// The oldest version any of its devices runs (`None` when none reports one).
    pub version: Option<i64>,
    pub devices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Control4,
    Openc4drivers,
}

/// A version of a driver file one source offers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub filename: String,
    pub version: i64,
    pub source: Source,
    /// The `from` to install it with: `online`, or `registry:<id>@<tag>`.
    pub from: String,
    /// The release's own label (a registry tag such as `v1.2`), when it has one.
    #[serde(default)]
    pub release: Option<String>,
    /// Release notes or the release page, when the source has them.
    #[serde(default)]
    pub notes_url: Option<String>,
}

/// One driver with a newer version.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Available {
    pub filename: String,
    pub name: String,
    pub current: Option<i64>,
    pub latest: i64,
    pub source: Source,
    pub from: String,
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub notes_url: Option<String>,
    pub devices: Vec<u32>,
    /// Whether the Driver Update agent can move its devices over in place (a `.c4z`).
    pub in_place: bool,
}

/// What a check found.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Check {
    pub updates: Vec<Available>,
    /// Files already at the newest version a source has.
    pub up_to_date: Vec<String>,
    /// Files neither source lists.
    pub unknown: Vec<String>,
}

/// Compare what the project runs with what the sources offer. For a file both sources list, the
/// higher version wins; on a tie, Control4's. A device with no version reported counts as older
/// than anything offered.
pub fn compare(installed: &[Installed], offers: &[Offer]) -> Check {
    let mut best: BTreeMap<String, &Offer> = BTreeMap::new();
    for o in offers {
        let k = o.filename.to_ascii_lowercase();
        match best.get(&k) {
            Some(b) if b.version > o.version || (b.version == o.version && b.source == Source::Control4) => {}
            _ => {
                best.insert(k, o);
            }
        }
    }
    let mut out = Check::default();
    for i in installed {
        let Some(o) = best.get(&i.filename.to_ascii_lowercase()) else {
            out.unknown.push(i.filename.clone());
            continue;
        };
        if i.version.is_some_and(|v| v >= o.version) {
            out.up_to_date.push(i.filename.clone());
            continue;
        }
        out.updates.push(Available {
            filename: i.filename.clone(),
            name: i.name.clone(),
            current: i.version,
            latest: o.version,
            source: o.source,
            from: o.from.clone(),
            release: o.release.clone(),
            notes_url: o.notes_url.clone(),
            devices: i.devices.clone(),
            in_place: i.filename.to_ascii_lowercase().ends_with(".c4z"),
        });
    }
    out.updates.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(f: &str, v: Option<i64>) -> Installed {
        Installed { filename: f.into(), name: f.into(), version: v, devices: vec![7] }
    }

    fn offer(f: &str, v: i64, source: Source) -> Offer {
        let from = if source == Source::Control4 { "online".into() } else { format!("registry:{f}@v{v}") };
        Offer { filename: f.into(), version: v, source, from, release: None, notes_url: None }
    }

    #[test]
    fn newer_versions_are_listed_and_the_rest_sorted_out() {
        let installed = [
            inst("a.c4z", Some(100)),
            inst("B.c4i", Some(5)),
            inst("c.c4z", Some(9)),
            inst("d.c4z", None),
            inst("e.c4z", Some(1)),
        ];
        let offers = [
            offer("a.c4z", 105, Source::Control4),
            offer("a.c4z", 110, Source::Openc4drivers),
            offer("b.c4i", 6, Source::Control4),
            offer("c.c4z", 9, Source::Control4),
            offer("d.c4z", 2, Source::Openc4drivers),
        ];
        let c = compare(&installed, &offers);
        let got: Vec<_> = c.updates.iter().map(|u| (u.filename.as_str(), u.latest, u.source, u.in_place)).collect();
        assert_eq!(got, [
            ("a.c4z", 110, Source::Openc4drivers, true),
            ("B.c4i", 6, Source::Control4, false),
            ("d.c4z", 2, Source::Openc4drivers, true),
        ]);
        assert_eq!(c.up_to_date, ["c.c4z"]);
        assert_eq!(c.unknown, ["e.c4z"]);
        assert_eq!(c.updates[0].from, "registry:a.c4z@v110");
    }

    #[test]
    fn a_tie_goes_to_control4() {
        let c = compare(&[inst("a.c4z", Some(1))], &[offer("a.c4z", 2, Source::Openc4drivers), offer("a.c4z", 2, Source::Control4)]);
        assert_eq!(c.updates[0].source, Source::Control4);
        assert_eq!(c.updates[0].from, "online");
    }
}
