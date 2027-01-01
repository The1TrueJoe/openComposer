//! Health checks for a Control4 system as openComposer sees it: each check a pure function
//! from plain numbers to a [`Check`] (pass, warn, fail or skip), with a sentence a homeowner can
//! read and a fix where one exists. The caller reads the controller and the app; these only
//! judge.
//!
//! Thresholds are openComposer's own, not Control4's.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Skip,
    Warn,
    Fail,
}

/// Where to go to fix it: an app page (`view`, with an optional `tab`) or a web page (`url`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Fix {
    pub fn view(label: &str, view: &str, tab: Option<&str>) -> Self {
        Self {
            label: label.into(),
            view: Some(view.into()),
            tab: tab.map(Into::into),
            url: None,
        }
    }
    pub fn url(label: &str, url: &str) -> Self {
        Self {
            label: label.into(),
            view: None,
            tab: None,
            url: Some(url.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub status: Status,
    /// One sentence.
    pub summary: String,
    /// The particulars, a line each.
    pub detail: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

/// Every check, in the order the page shows them: id and title.
pub const CHECKS: &[(&str, &str)] = &[
    ("reach", "Controller services"),
    ("director_version", "Director version"),
    ("certificates", "Certificates"),
    ("clock", "Controller clock"),
    ("storage", "Controller storage"),
    ("memory", "Controller memory"),
    ("driver_updates", "Driver updates"),
    ("devices", "Devices"),
    ("zigbee", "Zigbee"),
    ("backups", "Backups"),
    ("approvals", "Pending approvals"),
    ("mcp", "MCP server"),
    ("app_version", "openComposer version"),
];

pub fn title(id: &str) -> String {
    CHECKS
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, t)| t.to_string())
        .unwrap_or_else(|| id.to_string())
}

fn check(id: &str, status: Status, summary: impl Into<String>) -> Check {
    Check {
        id: id.into(),
        title: title(id),
        status,
        summary: summary.into(),
        detail: vec![],
        fix: None,
    }
}

impl Check {
    pub fn detail(mut self, lines: impl IntoIterator<Item = String>) -> Self {
        self.detail.extend(lines);
        self
    }
    pub fn fix(mut self, f: Fix) -> Self {
        self.fix = Some(f);
        self
    }
}

/// A check that couldn't run, and why.
pub fn skipped(id: &str, why: impl Into<String>) -> Check {
    check(id, Status::Skip, why)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Which of the controller's services answer: `(name, port, reachable)`.
pub fn reach(services: &[(&str, u16, bool)]) -> Check {
    let down: Vec<String> = services
        .iter()
        .filter(|s| !s.2)
        .map(|(n, p, _)| format!("{n} (port {p}) doesn't answer"))
        .collect();
    let director_down = services.iter().any(|(n, _, ok)| n.eq_ignore_ascii_case("director") && !ok);
    if services.is_empty() {
        return skipped("reach", "No controller address to check.");
    }
    if down.is_empty() {
        return check("reach", Status::Pass, "Director, the web API and the system manager all answer.");
    }
    let c = if director_down {
        check(
            "reach",
            Status::Fail,
            "Director doesn't answer, so nothing in the project can be read or changed.",
        )
    } else {
        check(
            "reach",
            Status::Warn,
            "Some of the controller's services don't answer from this computer; pages that use them won't work.",
        )
    };
    c.detail(down).fix(Fix::view("Check the controller's address", "settings", Some("directors")))
}

/// The Director's version, whether openComposer has been tested on that line, and whether it
/// could be read at all.
pub fn director_version(version: &str, recognised: bool, tested: bool) -> Check {
    if !recognised {
        return check(
            "director_version",
            Status::Warn,
            format!("openComposer couldn't make sense of the Director version “{version}”."),
        );
    }
    if tested {
        check(
            "director_version",
            Status::Pass,
            format!("Director {version}, a version openComposer has been tested on."),
        )
    } else {
        check(
            "director_version",
            Status::Warn,
            format!(
                "Director {version} works with openComposer but hasn't been tested on this version line; check changes before relying on them."
            ),
        )
    }
}

/// Days until a certificate expires: fail when expired, warn within 30 days.
pub fn expiry(what: &str, days_left: i64) -> (Status, String) {
    match days_left {
        d if d < 0 => (Status::Fail, format!("{what} expired {} ago", plural((-d) as usize, "day", "days"))),
        d if d < 30 => (Status::Warn, format!("{what} expires in {}", plural(d as usize, "day", "days"))),
        d => (
            Status::Pass,
            format!("{what} is good for {}", plural(d as usize, "more day", "more days")),
        ),
    }
}

/// The client certificate and, when openComposer has one, the takeover CA.
pub fn certificates(client_days: Option<i64>, ca_days: Option<i64>) -> Check {
    let Some(client) = client_days else {
        return check(
            "certificates",
            Status::Fail,
            "There is no client certificate, so openComposer can't connect to a controller.",
        )
        .fix(Fix::view("Import a certificate", "settings", Some("setup")));
    };
    let mut parts = vec![expiry("The client certificate", client)];
    if let Some(ca) = ca_days {
        parts.push(expiry("The takeover CA", ca));
    }
    let worst = parts.iter().map(|p| p.0).max().unwrap_or(Status::Pass);
    let summary = match worst {
        Status::Fail => "A certificate has expired: controllers will refuse openComposer until it is replaced.",
        Status::Warn => "A certificate expires soon: replace it before controllers start refusing openComposer.",
        _ => "The certificates openComposer uses are valid.",
    };
    let c = check("certificates", worst, summary).detail(parts.into_iter().map(|p| format!("{}.", p.1)));
    if worst >= Status::Warn {
        c.fix(Fix::view("Manage certificates", "settings", Some("setup")))
    } else {
        c
    }
}

/// How far the controller's clock is from this computer's, in seconds (positive: ahead).
pub fn clock(drift_secs: Option<i64>) -> Check {
    let Some(d) = drift_secs else {
        return skipped("clock", "The controller didn't say what time it is.");
    };
    let side = if d >= 0 { "ahead of" } else { "behind" };
    let off = d.unsigned_abs();
    let fix = Fix::view("Sync the controller's clock", "system", None);
    match off {
        0..=60 => check(
            "clock",
            Status::Pass,
            format!("The controller's clock is within a minute of this computer's ({off} s {side})."),
        ),
        61..=300 => check(
            "clock",
            Status::Warn,
            format!("The controller's clock is {off} s {side} this computer's; schedules and logs will be off."),
        )
        .fix(fix),
        _ => check(
            "clock",
            Status::Fail,
            format!(
                "The controller's clock is {} min {side} this computer's: timed programming runs at the wrong time.",
                off / 60
            ),
        )
        .fix(fix),
    }
}

/// Local disks: `(mount, size_kb, available_kb)`. Fail at 95% or under 50 MB free, warn at 85%.
pub fn storage(disks: &[(&str, u64, u64)]) -> Check {
    let real: Vec<_> = disks.iter().filter(|d| d.1 > 0).collect();
    if real.is_empty() {
        return skipped("storage", "The controller didn't list its disks.");
    }
    let mut worst = Status::Pass;
    let mut lines = Vec::new();
    for (mount, size, avail) in real {
        let used = 100.0 - (*avail as f64 / *size as f64) * 100.0;
        let s = if used >= 95.0 || *avail < 50 * 1024 {
            Status::Fail
        } else if used >= 85.0 {
            Status::Warn
        } else {
            Status::Pass
        };
        worst = worst.max(s);
        if s != Status::Pass {
            lines.push(format!("{mount}: {used:.0}% used, {} MB free.", avail / 1024));
        }
    }
    match worst {
        Status::Pass => check("storage", Status::Pass, "Every disk on the controller has room."),
        s => check(
            "storage",
            s,
            if s == Status::Fail {
                "A disk on the controller is nearly full: updates, logs and backups can fail."
            } else {
                "A disk on the controller is filling up."
            },
        )
        .detail(lines)
        .fix(Fix::view("See the controller's disks", "system", Some("network"))),
    }
}

/// Memory: fail under 5% available, warn under 15%.
pub fn memory(total_kb: u64, available_kb: u64) -> Check {
    if total_kb == 0 {
        return skipped("memory", "The controller didn't report its memory.");
    }
    let pct = available_kb as f64 / total_kb as f64 * 100.0;
    let line = format!("{} MB of {} MB available ({pct:.0}%).", available_kb / 1024, total_kb / 1024);
    let fix = Fix::view("See what uses memory", "system", Some("processes"));
    match pct {
        p if p < 5.0 => check(
            "memory",
            Status::Fail,
            "The controller is almost out of memory; it may slow down or restart services.",
        )
        .detail([line])
        .fix(fix),
        p if p < 15.0 => check("memory", Status::Warn, "The controller is low on memory.")
            .detail([line])
            .fix(fix),
        _ => check("memory", Status::Pass, "The controller has memory to spare.").detail([line]),
    }
}

/// Drivers with a newer version in Control4's database or Open C4 Drivers.
pub fn driver_updates(updates: &[String], checked: usize, unreachable: &[String]) -> Check {
    let c = if updates.is_empty() {
        check(
            "driver_updates",
            Status::Pass,
            format!("All {} with a known version are up to date.", plural(checked, "driver", "drivers")),
        )
    } else {
        check(
            "driver_updates",
            Status::Warn,
            format!("{} can be updated.", plural(updates.len(), "driver", "drivers")),
        )
        .detail(updates.iter().cloned())
        .fix(Fix::view("Update drivers", "drivers", Some("updates")))
    };
    c.detail(unreachable.iter().map(|u| format!("Not checked: {u}.")))
}

/// Identified devices reported offline, and devices with a network connection but no identity.
pub fn devices(offline: &[String], unidentified: &[String]) -> Check {
    if offline.is_empty() && unidentified.is_empty() {
        return check(
            "devices",
            Status::Pass,
            "Every identified device is online and every network device is identified.",
        );
    }
    let mut parts = Vec::new();
    if !offline.is_empty() {
        parts.push(format!("{} offline", plural(offline.len(), "device is", "devices are")));
    }
    if !unidentified.is_empty() {
        parts.push(format!(
            "{} no network identity",
            plural(unidentified.len(), "device has", "devices have")
        ));
    }
    let lines = offline
        .iter()
        .map(|d| format!("Offline: {d}."))
        .chain(unidentified.iter().map(|d| format!("Not identified: {d}.")));
    check("devices", Status::Warn, format!("{}.", capitalise(&parts.join(" and "))))
        .detail(lines)
        .fix(Fix::view("Open Network", "network", None))
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Zigbee nodes by health verdict.
pub fn zigbee(nodes: usize, warning: &[String], critical: &[String]) -> Check {
    let fix = Fix::view("Open Zigbee", "network", Some("zigbee"));
    if nodes == 0 {
        return check("zigbee", Status::Pass, "No Zigbee nodes to check.");
    }
    let lines = critical
        .iter()
        .map(|n| format!("Unhealthy: {n}."))
        .chain(warning.iter().map(|n| format!("Struggling: {n}.")));
    if !critical.is_empty() {
        check(
            "zigbee",
            Status::Fail,
            format!(
                "{} of {nodes} Zigbee nodes are unhealthy (offline, failing or rebooting).",
                critical.len()
            ),
        )
        .detail(lines)
        .fix(fix)
    } else if !warning.is_empty() {
        check(
            "zigbee",
            Status::Warn,
            format!("{} of {nodes} Zigbee nodes have a weak signal or some failures.", warning.len()),
        )
        .detail(lines)
        .fix(fix)
    } else {
        check("zigbee", Status::Pass, format!("All {nodes} Zigbee nodes look healthy."))
    }
}

/// The newest backup of this project, in days; warn past `max_days`, fail with none.
pub fn backups(newest_days: Option<f64>, max_days: u32) -> Check {
    let fix = Fix::view("Back up now", "backups", None);
    match newest_days {
        None => check("backups", Status::Fail, "There is no backup of this project on this computer.").fix(fix),
        Some(d) if d > max_days as f64 => check(
            "backups",
            Status::Warn,
            format!(
                "The newest backup is {} old (more than {max_days}).",
                plural(d.floor() as usize, "day", "days")
            ),
        )
        .fix(fix),
        Some(d) if d < 1.0 => check("backups", Status::Pass, "This project was backed up in the last day."),
        Some(d) => check(
            "backups",
            Status::Pass,
            format!("The newest backup is {} old.", plural(d.floor() as usize, "day", "days")),
        ),
    }
}

/// Changes waiting for someone to approve them.
pub fn approvals(pending: &[String]) -> Check {
    if pending.is_empty() {
        return check("approvals", Status::Pass, "No changes are waiting for approval.");
    }
    check(
        "approvals",
        Status::Warn,
        format!(
            "{} waiting for approval; nothing happens until someone decides.",
            plural(pending.len(), "change is", "changes are")
        ),
    )
    .detail(pending.iter().cloned())
    .fix(Fix::view("Open approvals", "approvals", None))
}

/// The MCP server: listening on the configured port, on a fallback, or not at all.
pub fn mcp(listening: bool, port: u16, configured: u16, error: Option<&str>) -> Check {
    let fix = Fix::view("MCP settings", "settings", Some("mcp"));
    match (listening, error) {
        (_, Some(e)) => check("mcp", Status::Fail, "The MCP server isn't running, so assistants can't reach openComposer.").detail([e.to_string()]).fix(fix),
        (true, None) if port != configured && configured != 0 => check(
            "mcp",
            Status::Warn,
            format!("Port {configured} was taken by another program, so the MCP server listens on {port}; assistants set up for {configured} won't find it."),
        )
        .fix(fix),
        (true, None) => check("mcp", Status::Pass, format!("The MCP server is listening on port {port}.")),
        (false, None) => check("mcp", Status::Warn, "The MCP server isn't listening.").fix(fix),
    }
}

/// `1.2.3` from `v1.2.3`, `1.2.3+45` or `1.2.3-beta`.
pub fn version_triple(v: &str) -> Option<(u32, u32, u32)> {
    let core = v.trim().trim_start_matches('v').split(['+', '-', ' ']).next()?;
    let mut p = core.split('.').map(|x| x.parse::<u32>().ok());
    Some((p.next()??, p.next().flatten().unwrap_or(0), p.next().flatten().unwrap_or(0)))
}

/// This build against the latest published release.
pub fn app_version(current: &str, latest: Option<&str>, releases_url: &str) -> Check {
    let Some(latest) = latest else {
        return skipped(
            "app_version",
            format!("Couldn't ask GitHub for the latest release; this is openComposer {current}."),
        );
    };
    match (version_triple(current), version_triple(latest)) {
        (Some(c), Some(l)) if l > c => check(
            "app_version",
            Status::Warn,
            format!("openComposer {latest} is out; this is {current}."),
        )
        .fix(Fix::url("See what's new", releases_url)),
        (Some(_), Some(_)) => check(
            "app_version",
            Status::Pass,
            format!("openComposer {current} is the latest release ({latest}) or newer."),
        ),
        _ => skipped("app_version", format!("Couldn't compare {current} with {latest}.")),
    }
}

/// The worst status of a set: what the report's headline says.
pub fn overall(checks: &[Check]) -> Status {
    checks
        .iter()
        .map(|c| c.status)
        .filter(|s| *s != Status::Skip)
        .max()
        .unwrap_or(Status::Pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_rules() {
        assert_eq!(
            reach(&[("director", 5021, true), ("web API", 443, true), ("system manager", 5810, true)]).status,
            Status::Pass
        );
        assert_eq!(reach(&[("director", 5021, true), ("web API", 443, false)]).status, Status::Warn);
        let c = reach(&[("director", 5021, false), ("web API", 443, true)]);
        assert_eq!(c.status, Status::Fail);
        assert_eq!(c.detail, ["director (port 5021) doesn't answer"]);
        assert_eq!(reach(&[]).status, Status::Skip);
    }

    #[test]
    fn director_version_rules() {
        assert_eq!(director_version("3.3.3.660628", true, true).status, Status::Pass);
        assert_eq!(director_version("3.4.3", true, false).status, Status::Warn);
        assert_eq!(director_version("??", false, false).status, Status::Warn);
    }

    #[test]
    fn certificate_rules() {
        assert_eq!(expiry("x", 400).0, Status::Pass);
        assert_eq!(expiry("x", 29).0, Status::Warn);
        assert_eq!(expiry("x", -1).0, Status::Fail);
        assert_eq!(certificates(None, None).status, Status::Fail);
        assert_eq!(certificates(Some(365), None).status, Status::Pass);
        assert_eq!(certificates(Some(365), Some(10)).status, Status::Warn);
        let c = certificates(Some(-3), Some(3650));
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail[0].contains("expired 3 days ago"));
        assert!(c.fix.is_some());
    }

    #[test]
    fn clock_rules() {
        assert_eq!(clock(Some(5)).status, Status::Pass);
        assert_eq!(clock(Some(-60)).status, Status::Pass);
        assert_eq!(clock(Some(-120)).status, Status::Warn);
        assert_eq!(clock(Some(301)).status, Status::Fail);
        assert_eq!(clock(None).status, Status::Skip);
        assert!(clock(Some(-120)).summary.contains("behind"));
    }

    #[test]
    fn storage_and_memory_rules() {
        let gb = 1024 * 1024;
        assert_eq!(storage(&[("/", 4 * gb, 2 * gb)]).status, Status::Pass);
        assert_eq!(storage(&[("/", 10 * gb, gb)]).status, Status::Warn);
        assert_eq!(storage(&[("/", 10 * gb, gb / 4)]).status, Status::Fail);
        assert_eq!(
            storage(&[("/boot", 200 * 1024, 40 * 1024)]).status,
            Status::Fail,
            "under 50 MB free"
        );
        assert_eq!(storage(&[]).status, Status::Skip);
        assert_eq!(memory(1000, 500).status, Status::Pass);
        assert_eq!(memory(1000, 100).status, Status::Warn);
        assert_eq!(memory(1000, 40).status, Status::Fail);
        assert_eq!(memory(0, 0).status, Status::Skip);
    }

    #[test]
    fn project_rules() {
        assert_eq!(driver_updates(&[], 12, &[]).status, Status::Pass);
        assert_eq!(driver_updates(&["Sonos".into()], 12, &[]).status, Status::Warn);
        assert_eq!(devices(&[], &[]).status, Status::Pass);
        let d = devices(&["Den TV".into()], &["Garage camera".into()]);
        assert_eq!(d.status, Status::Warn);
        assert_eq!(d.summary, "1 device is offline and 1 device has no network identity.");
        assert_eq!(zigbee(0, &[], &[]).status, Status::Pass);
        assert_eq!(zigbee(10, &["a".into()], &[]).status, Status::Warn);
        assert_eq!(zigbee(10, &[], &["b".into()]).status, Status::Fail);
        assert_eq!(zigbee(10, &[], &[]).status, Status::Pass);
    }

    #[test]
    fn app_rules() {
        assert_eq!(backups(None, 30).status, Status::Fail);
        assert_eq!(backups(Some(0.2), 30).status, Status::Pass);
        assert_eq!(backups(Some(45.0), 30).status, Status::Warn);
        assert_eq!(approvals(&[]).status, Status::Pass);
        assert_eq!(approvals(&["Rename".into()]).status, Status::Warn);
        assert_eq!(mcp(true, 7710, 7710, None).status, Status::Pass);
        assert_eq!(mcp(true, 7711, 7710, None).status, Status::Warn);
        assert_eq!(mcp(false, 0, 7710, Some("address in use")).status, Status::Fail);
        assert_eq!(mcp(false, 0, 7710, None).status, Status::Warn);
        let url = "https://example.com/releases";
        assert_eq!(app_version("0.4.0", Some("0.4.1"), url).status, Status::Warn);
        assert_eq!(app_version("0.4.0+123", Some("v0.4.0"), url).status, Status::Pass);
        assert_eq!(app_version("0.5.0", Some("0.4.9"), url).status, Status::Pass);
        assert_eq!(app_version("0.4.0", None, url).status, Status::Skip);
        assert_eq!(version_triple("v1.2"), Some((1, 2, 0)));
    }

    #[test]
    fn overall_ignores_skips() {
        let all = [skipped("clock", "x"), clock(Some(0)), memory(1000, 100)];
        assert_eq!(overall(&all), Status::Warn);
        assert_eq!(overall(&[skipped("clock", "x")]), Status::Pass);
    }
}
