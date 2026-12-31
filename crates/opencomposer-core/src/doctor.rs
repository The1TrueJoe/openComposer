//! The Doctor page (System › Doctor) and its tools: one run of every health check, each a rule
//! in [`c4_doctor`] fed from what openComposer already reads (reach checks, the system manager,
//! the project, Zigbee, driver updates, backups, approvals, the MCP server, the latest
//! release), and the result as a printable report.
//!
//! What it is not: a fixer. Every check only reads; a fix is a link to the page that does it.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

use c4_doctor::{self as rules, Check, Status};
use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::reports::doc::{Block, Fact, Report, Section, Table, fact};
use crate::state::{App, AppError, AppResult, Session};

const RELEASES: &str = "https://github.com/The1TrueJoe/openComposer/releases";
const LATEST: &str = "https://github.com/The1TrueJoe/openComposer/releases/latest/download/latest.json";
const DEFAULT_BACKUP_DAYS: u32 = 14;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct DoctorArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Run only these checks (ids: reach, director_version, certificates, clock, storage,
    /// memory, driver_updates, devices, zigbee, backups, approvals, mcp, app_version). Omit for
    /// all of them.
    #[serde(default)]
    pub checks: Vec<String>,
    /// A backup older than this many days is a warning (default 14).
    #[serde(default)]
    pub backup_days: Option<u32>,
}

/// How far a controller's clock (`date` and `time` as its system manager says them, in its own
/// `zone`) is from `now`, in seconds; positive when it is ahead.
pub fn drift(date: &str, time: &str, zone: &str, now: DateTime<Utc>) -> Option<i64> {
    let tz: chrono_tz::Tz = zone.trim().parse().ok()?;
    let d = ["%m/%d/%Y", "%Y-%m-%d", "%d.%m.%Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(date.trim(), f).ok())?;
    let t = NaiveTime::parse_from_str(time.trim(), "%H:%M:%S").ok()?;
    let local = tz.from_local_datetime(&d.and_time(t)).earliest()?;
    Some((local.with_timezone(&Utc) - now).num_seconds())
}

fn days_until(unix: i64) -> i64 {
    (unix - Utc::now().timestamp()).div_euclid(86_400)
}

async fn reach(app: &Arc<App>, director: Option<&str>) -> Check {
    let Ok(d) = app.resolve_director(director) else {
        return rules::skipped("reach", "No controller is set up.");
    };
    if crate::demo::is_demo(&d) {
        return rules::skipped("reach", "The demo house runs inside openComposer: there is no controller to reach.");
    }
    let route = match crate::state::route_of(&d) {
        Ok(r) => r,
        Err(e) => return rules::skipped("reach", e.to_string()),
    };
    let probes = c4_director::reach::probe(
        &route,
        c4_director::reach::targets(&d.host, d.web_api_addr.as_deref()),
        Duration::from_secs(3),
    )
    .await;
    let label = |s: &str| {
        match s {
            "director" => "Director",
            "web_api" => "web API",
            "sysman" => "system manager",
            o => o,
        }
        .to_string()
    };
    let rows: Vec<(String, u16, bool)> = probes
        .iter()
        .map(|p| (label(p.target.service), p.target.port, p.reachable))
        .collect();
    let refs: Vec<(&str, u16, bool)> = rows.iter().map(|(n, p, r)| (n.as_str(), *p, *r)).collect();
    rules::reach(&refs)
}

fn director_version(s: &Session) -> Check {
    let v = &s.director.info.version;
    match c4_dialect::Version::parse(v) {
        Some(ver) => rules::director_version(v, true, c4_dialect::Dialect::for_version(ver).verified),
        None => rules::director_version(v, false, false),
    }
}

fn certificates(app: &Arc<App>) -> Check {
    let client = app
        .identity
        .read()
        .unwrap()
        .as_ref()
        .and_then(|i| c4_takeover::ca::not_after_of(&i.cert_pem))
        .map(days_until);
    let ca = crate::takeover::stored_ca(app)
        .ok()
        .flatten()
        .and_then(|c| c4_takeover::ca::not_after_of(&c.cert_pem))
        .map(days_until);
    rules::certificates(client, ca)
}

/// Clock, storage and memory, from the system manager in one go.
async fn controller(app: &Arc<App>, s: &Session, want: &(dyn Fn(&str) -> bool + Sync)) -> Vec<Check> {
    let ids: Vec<&str> = ["clock", "storage", "memory"].into_iter().filter(|i| want(i)).collect();
    if ids.is_empty() {
        return vec![];
    }
    let (host, identity, pin) = match app.sysman_target(s).await {
        Ok(t) => t,
        Err(e) => return ids.iter().map(|i| rules::skipped(i, e.to_string())).collect(),
    };
    let before = Utc::now();
    let (about, info) = tokio::join!(
        c4_sysman::about(&host, &identity, pin.as_deref()),
        c4_sysman::sysinfo(&host, &identity, pin.as_deref())
    );
    let after = Utc::now();
    let mid = before + (after - before) / 2;
    let mut out = Vec::new();
    if want("clock") {
        out.push(match &about {
            Ok(a) => rules::clock(drift(&a.date, &a.time, &a.timezone, mid))
                .detail([format!("The controller says {} {} ({}).", a.date, a.time, a.timezone)]),
            Err(e) => rules::skipped("clock", format!("The system manager didn't answer: {e}")),
        });
    }
    match &info {
        Ok(i) => {
            if want("storage") {
                let disks: Vec<(&str, u64, u64)> = i
                    .disks
                    .iter()
                    .filter(|d| !d.network)
                    .map(|d| (d.mount.as_str(), d.size_kb, d.available_kb))
                    .collect();
                out.push(rules::storage(&disks));
            }
            if want("memory") {
                let m = &i.memory;
                let avail = if m.available_kb > 0 {
                    m.available_kb
                } else {
                    m.free_kb + m.buffers_kb + m.cached_kb
                };
                out.push(rules::memory(m.total_kb, avail));
            }
        }
        Err(e) => {
            for id in ["storage", "memory"].into_iter().filter(|i| want(i)) {
                out.push(rules::skipped(id, format!("The system manager didn't answer: {e}")));
            }
        }
    }
    out
}

async fn driver_updates(app: &Arc<App>, director: Option<&str>) -> Check {
    match crate::actions::check_driver_updates(
        app,
        crate::actions::DirectorArg {
            director: director.map(str::to_string),
        },
    )
    .await
    {
        Ok(v) => {
            let updates: Vec<String> = v["updates"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|u| {
                    let name = u["name"]
                        .as_str()
                        .filter(|n| !n.is_empty())
                        .or(u["filename"].as_str())
                        .unwrap_or("a driver");
                    let from = u["current"].as_i64().map(|c| c.to_string()).unwrap_or_else(|| "unknown".into());
                    format!("{name}: version {from} → {}", u["latest"].as_i64().unwrap_or_default())
                })
                .collect();
            let unreachable: Vec<String> = v["sources"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, s)| s["error"].as_str().map(str::to_string))
                .collect();
            rules::driver_updates(&updates, v["checked"].as_u64().unwrap_or(0) as usize, &unreachable)
        }
        Err(e) => rules::skipped("driver_updates", format!("Couldn't check: {e}")),
    }
}

/// Identified devices offline, and devices whose driver has a network connection with no identity.
pub fn devices(p: &c4_project::Project, cat: &c4_project::catalog::Catalog) -> Check {
    let ignored: HashSet<u32> = c4_ops::diagnostics_ignored(p).1.into_iter().collect();
    let offline: BTreeSet<String> = p
        .network_bindings
        .iter()
        .filter(|b| b.status.eq_ignore_ascii_case("offline") && !ignored.contains(&b.device))
        .map(|b| p.name_of(b.device))
        .collect();
    let bound: HashSet<u32> = p.network_bindings.iter().map(|b| b.device).collect();
    let unidentified: BTreeSet<String> = cat
        .devices
        .iter()
        .filter(|(id, d)| d.connections.iter().any(|c| c.conn_type == 4) && !bound.contains(*id) && !ignored.contains(*id))
        .filter(|(id, _)| {
            p.item(**id).is_some_and(|it| {
                it.kind == c4_project::ItemKind::Device
                    && it
                        .driver
                        .as_deref()
                        .is_some_and(|d| !d.to_ascii_lowercase().starts_with("control4_") && !c4_project::c4p::is_builtin_driver(d))
            })
        })
        .map(|(id, _)| p.name_of(*id))
        .collect();
    rules::devices(
        &offline.into_iter().collect::<Vec<_>>(),
        &unidentified.into_iter().collect::<Vec<_>>(),
    )
}

async fn zigbee(s: &Session, p: &c4_project::Project) -> Check {
    let o = crate::actions::zigbee_overview_of(s, p, None).await;
    let name = |n: &c4_zigbee::Node| n.device.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| n.product.clone());
    let mut warning = Vec::new();
    let mut critical = Vec::new();
    for m in &o.meshes {
        for n in &m.nodes {
            match n.health {
                c4_zigbee::Health::Critical => critical.push(name(n)),
                c4_zigbee::Health::Warning => warning.push(name(n)),
                c4_zigbee::Health::Healthy => {}
            }
        }
    }
    let c = rules::zigbee(o.summary.nodes, &warning, &critical);
    if o.meshes.is_empty() && !o.warnings.is_empty() {
        rules::skipped("zigbee", o.warnings.join(" "))
    } else {
        c
    }
}

fn backups(app: &App, project: Option<&str>, max_days: u32) -> Check {
    let now = std::time::SystemTime::now();
    let newest = crate::backups::list(app)
        .into_iter()
        .filter(|b| project.is_none_or(|p| b.project.is_empty() || b.project == p))
        .filter_map(|b| std::fs::metadata(&b.path).and_then(|m| m.modified()).ok())
        .filter_map(|t| now.duration_since(t).ok())
        .min();
    rules::backups(newest.map(|d| d.as_secs_f64() / 86_400.0), max_days)
}

fn approvals(app: &App) -> Check {
    let pending: Vec<String> = app
        .approvals
        .list()
        .into_iter()
        .filter(|a| a.status == crate::approvals::Status::Pending)
        .map(|a| format!("{} (from {}): {}", a.director_name, a.source, a.descriptions.join("; ")))
        .collect();
    rules::approvals(&pending)
}

fn mcp(app: &App) -> Check {
    let s = crate::mcp_status::status();
    rules::mcp(s.listening, s.port, app.config().mcp.port, s.error.as_deref())
}

async fn app_version(app: &App) -> Check {
    let latest = async {
        let r = app.http.get(LATEST).timeout(Duration::from_secs(8)).send().await.ok()?;
        let v: Value = r.error_for_status().ok()?.json().await.ok()?;
        v["version"].as_str().map(str::to_string)
    }
    .await;
    rules::app_version(env!("CARGO_PKG_VERSION"), latest.as_deref(), RELEASES)
}

/// Every check asked for, in the page's order.
pub async fn checks(app: &Arc<App>, a: &DoctorArgs) -> AppResult<(Vec<Check>, Option<String>, Option<String>)> {
    for c in &a.checks {
        if !rules::CHECKS.iter().any(|(id, _)| id == c) {
            let ids: Vec<&str> = rules::CHECKS.iter().map(|(id, _)| *id).collect();
            return Err(AppError::Other(format!(
                "there is no check called “{c}”; the checks are {}",
                ids.join(", ")
            )));
        }
    }
    let want = |id: &str| a.checks.is_empty() || a.checks.iter().any(|c| c == id);
    let director = a.director.as_deref();
    let session = app.session(director).await;
    let not_connected = |id: &str, e: &AppError| rules::skipped(id, format!("Not connected to the controller: {e}"));
    let mut out: Vec<Check> = Vec::new();
    let (mut project, mut name) = (None, app.resolve_director(director).ok().map(|d| d.name));
    let (reach_c, version_c) = tokio::join!(
        async { if want("reach") { Some(reach(app, director).await) } else { None } },
        async { if want("app_version") { Some(app_version(app).await) } else { None } },
    );
    out.extend(reach_c);
    if want("certificates") {
        out.push(certificates(app));
    }
    match &session {
        Ok(s) => {
            if want("director_version") {
                out.push(director_version(s));
            }
            let snap = s.snapshot(false).await;
            if let Ok(snap) = &snap {
                project = Some(snap.project.name.clone());
                name = Some(s.director.info.name.clone()).filter(|n| !n.is_empty()).or(name);
            }
            let (sys, upd, zig, dev) = tokio::join!(
                controller(app, s, &want),
                async {
                    if want("driver_updates") {
                        Some(driver_updates(app, director).await)
                    } else {
                        None
                    }
                },
                async {
                    match (&snap, want("zigbee")) {
                        (Ok(snap), true) => Some(zigbee(s, &snap.project).await),
                        (Err(e), true) => Some(rules::skipped("zigbee", format!("Couldn't read the project: {e}"))),
                        _ => None,
                    }
                },
                async {
                    if !want("devices") {
                        return None;
                    }
                    match (&snap, s.catalog(false).await) {
                        (Ok(snap), Ok(cat)) => {
                            let p = &snap.project;
                            let mut check = devices(p, &cat);
                            if let Ok(found) = s.director.physical_devices().await {
                                let issues = crate::actions::project_findings(p, &found);
                                let mut lines = Vec::new();
                                for row in issues.iter().filter(|x| x["issue"] != "Director reports offline") {
                                    let id = row["device"].as_u64().unwrap_or_default() as u32;
                                    lines.push(format!("{}: {} ({}).", p.path(id), row["issue"].as_str().unwrap_or_default(), row["previous"].as_str().unwrap_or_default()));
                                }
                                if !lines.is_empty() {
                                    let previous = if check.status == Status::Pass { String::new() } else { check.summary.clone() };
                                    check.summary = format!("Review {} network address findings. {previous}", lines.len());
                                    check.status = Status::Warn;
                                    check = check.detail(lines).fix(rules::Fix::view("Open Network", "network", None));
                                }
                            }
                            Some(check)
                        },
                        (Err(e), _) => Some(rules::skipped("devices", format!("Couldn't read the project: {e}"))),
                        (_, Err(e)) => Some(rules::skipped("devices", format!("Couldn't read the drivers: {e}"))),
                    }
                },
            );
            out.extend(sys);
            out.extend(upd);
            out.extend(dev);
            out.extend(zig);
        }
        Err(e) => {
            for id in [
                "director_version",
                "clock",
                "storage",
                "memory",
                "driver_updates",
                "devices",
                "zigbee",
            ] {
                if want(id) {
                    out.push(not_connected(id, e));
                }
            }
        }
    }
    if want("backups") {
        out.push(backups(app, project.as_deref(), a.backup_days.unwrap_or(DEFAULT_BACKUP_DAYS)));
    }
    if want("approvals") {
        out.push(approvals(app));
    }
    if want("mcp") {
        out.push(mcp(app));
    }
    out.extend(version_c);
    let order = |c: &Check| rules::CHECKS.iter().position(|(id, _)| *id == c.id).unwrap_or(usize::MAX);
    out.sort_by_key(order);
    if let Ok(site) = app.resolve_director(director) {
        app.events.doctor(&site.id, &out);
    }
    Ok((out, name, project))
}

fn word(s: Status) -> &'static str {
    match s {
        Status::Pass => "Pass",
        Status::Warn => "Warning",
        Status::Fail => "Problem",
        Status::Skip => "Not checked",
    }
}

/// The results as a report, for the Reports print layout and Markdown.
pub fn report(app: &App, checks: &[Check], director: Option<&str>, project: Option<&str>) -> Report {
    let count = |s: Status| checks.iter().filter(|c| c.status == s).count();
    let mut facts: Vec<Fact> = vec![];
    if let Some(d) = director {
        facts.push(fact("Controller", d));
    }
    facts.push(fact("Result", word(rules::overall(checks))));
    facts.push(fact("Passed", count(Status::Pass)));
    facts.push(fact("Warnings", count(Status::Warn)));
    facts.push(fact("Problems", count(Status::Fail)));
    let mut t = Table::new("checks", "Checks", &["Check", "Result", "What it found", "To fix"]).widths(&[3, 2, 8, 3]);
    for c in checks {
        let found = std::iter::once(c.summary.clone())
            .chain(c.detail.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        t.push(vec![
            c.title.clone(),
            word(c.status).into(),
            found,
            c.fix.as_ref().map(|f| f.label.clone()).unwrap_or_default(),
        ]);
    }
    Report {
        kind: "doctor".into(),
        title: "Doctor report".into(),
        subject: project.or(director).unwrap_or("openComposer").to_string(),
        generated: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        branding: crate::reports::branding(app),
        facts,
        sections: vec![
            Section::new("Checks")
                .intro("Each check only reads. Thresholds are openComposer's own.")
                .block(Block::Table(t)),
        ],
        notes: vec![],
    }
}

/// Run the checks (all, or the named ones): pass, warn, fail or skip each, with a fix where
/// there is one, and the printable report.
pub async fn doctor(app: &Arc<App>, a: DoctorArgs) -> AppResult<Value> {
    let (checks, director, project) = checks(app, &a).await?;
    let report = report(app, &checks, director.as_deref(), project.as_deref());
    Ok(json!({
        "overall": rules::overall(&checks),
        "checks": checks,
        "director": director,
        "project": project,
        "ran_at": Utc::now().to_rfc3339(),
        "report": report,
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportArgs {
    #[serde(flatten)]
    pub doctor: DoctorArgs,
    /// Where to write the report on this computer (a .md or .json file).
    pub path: String,
    /// markdown (the default) or json.
    #[serde(default)]
    pub format: Option<String>,
}

/// Run the checks and save the report as Markdown or JSON at `path`.
pub async fn export(app: &Arc<App>, a: ExportArgs) -> AppResult<Value> {
    let fmt = a
        .format
        .as_deref()
        .unwrap_or(if a.path.to_ascii_lowercase().ends_with(".json") {
            "json"
        } else {
            "markdown"
        })
        .to_ascii_lowercase();
    let (checks, director, project) = checks(app, &a.doctor).await?;
    let text = match fmt.as_str() {
        "markdown" | "md" => report(app, &checks, director.as_deref(), project.as_deref()).to_markdown(),
        "json" => serde_json::to_string_pretty(
            &json!({ "overall": rules::overall(&checks), "checks": checks, "director": director, "project": project }),
        )
        .map_err(|e| AppError::Other(e.to_string()))?,
        other => return Err(AppError::Other(format!("“{other}” isn't a format; use markdown or json"))),
    };
    std::fs::write(&a.path, text).map_err(|e| AppError::Other(format!("couldn't write {}: {e}", a.path)))?;
    Ok(json!({ "path": a.path, "format": fmt, "overall": rules::overall(&checks), "checks": checks.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_reads_the_controllers_clock_in_its_zone() {
        // What a 3.3.3 EA-1's system manager answered: date, time, timezone.
        let now = Utc.with_ymd_and_hms(2026, 12, 26, 3, 59, 46).unwrap();
        assert_eq!(drift("12/25/2026", "22:59:46", "America/New_York", now), Some(0));
        assert_eq!(drift("12/25/2026", "23:01:46", "America/New_York", now), Some(120));
        assert_eq!(drift("2026-12-26", "03:59:40", "UTC", now), Some(-6));
        assert_eq!(drift("12/25/2026", "22:59:46", "Not/AZone", now), None);
        assert_eq!(drift("garbage", "22:59:46", "UTC", now), None);
    }
}
