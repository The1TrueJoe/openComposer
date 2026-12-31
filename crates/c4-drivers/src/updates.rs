//! "Check for driver updates": which driver files a project uses have a newer version in
//! Control4's database ([`crate`]) or the Open C4 Drivers registry
//! ([`crate::registry`]).
//!
//! Driver versions are the integer `<version>` in `driver.xml`; both sources publish it. This
//! module only compares; fetching is in those two modules, and applying an update is the
//! Driver Update agent's job (`c4_updates::driver_update`).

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
    /// The oldest controller OS the offered version runs on, when the source says (Control4's does).
    #[serde(default)]
    pub min_os: Option<String>,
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
    /// The oldest controller OS the new version runs on, when its source says.
    #[serde(default)]
    pub min_os: Option<String>,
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
            min_os: o.min_os.clone(),
        });
    }
    out.updates.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

/// The leading numbers of a version string: `3.3.3.123456-res` → [3, 3, 3, 123456].
fn numbers(v: &str) -> Vec<u64> {
    v.trim().split(|c: char| !c.is_ascii_digit()).take_while(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
}

/// Whether a controller on `os` is older than the `min_os` a driver asks for. Unknown either side
/// (empty, unparsable) counts as not older: this is a warning, not a block.
pub fn os_older_than(os: &str, min_os: &str) -> bool {
    let (have, want) = (numbers(os), numbers(min_os));
    if have.is_empty() || want.is_empty() {
        return false;
    }
    // Compare as many places as the driver gives: 3.3.3.123456 meets 3.3.3.
    let n = want.len();
    let pad = |v: &[u64]| (0..n).map(|i| v.get(i).copied().unwrap_or(0)).collect::<Vec<_>>();
    pad(&have) < pad(&want)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(f: &str, v: Option<i64>) -> Installed {
        Installed { filename: f.into(), name: f.into(), version: v, devices: vec![7] }
    }

    fn offer(f: &str, v: i64, source: Source) -> Offer {
        let from = if source == Source::Control4 { "online".into() } else { format!("registry:{f}@v{v}") };
        Offer { filename: f.into(), version: v, source, from, release: None, notes_url: None, min_os: None }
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
    fn os_versions_compare_by_number() {
        assert!(os_older_than("3.3.3.123456-res", "3.4.0"));
        assert!(!os_older_than("3.3.3.123456-res", "3.3.3"));
        assert!(!os_older_than("3.4.3", "2.9.0"));
        assert!(os_older_than("2.10.6", "3.0"));
        assert!(!os_older_than("3.10.0", "3.9.0"));
        assert!(!os_older_than("", "3.0.0"));
        assert!(!os_older_than("3.3.3", "none"));
    }

    #[test]
    fn a_tie_goes_to_control4() {
        let c = compare(&[inst("a.c4z", Some(1))], &[offer("a.c4z", 2, Source::Openc4drivers), offer("a.c4z", 2, Source::Control4)]);
        assert_eq!(c.updates[0].source, Source::Control4);
        assert_eq!(c.updates[0].from, "online");
    }
}
