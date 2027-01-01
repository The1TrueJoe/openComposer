//! The project handover check (System › Project check) and its tools: reads the project, its
//! drivers, the controller's driver files and the keypads' buttons, then judges them with
//! [`c4_ops::handover`]. The result has the Doctor's shape, so Home can list what needs
//! attention from both, plus every finding with where to fix it, and a printable report.
//!
//! What it is not: the controller's health (Doctor), and not a fixer. A fix is a jump to the
//! page that makes it, or a change proposed for approval.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use c4_doctor::Status;
use c4_ops::handover::{self as rules, KeypadRead, ProjectCheck};
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::reports::doc::{Block, Report, Section, Table, fact};
use crate::state::{App, AppError, AppResult, Session};

/// One read of the controller (driver files, a keypad) that doesn't answer mustn't hold up the rest.
const LIVE_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct HandoverArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Run only these checks (ids: network_address, control_inputs, room_sources,
    /// removed_devices, empty_programming, unused_drivers, keypad_buttons). Omit for all.
    #[serde(default)]
    pub checks: Vec<String>,
}

fn other(e: impl std::fmt::Display) -> AppError {
    AppError::Other(e.to_string())
}

async fn driver_files(app: &Arc<App>, s: &Session) -> Result<Vec<String>, String> {
    let b = app.broker(s).await.map_err(|e| e.to_string())?;
    let list = match tokio::time::timeout(LIVE_WAIT, b.list_drivers()).await {
        Ok(Ok(l)) => l,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err("the controller's web API didn't answer in time".into()),
    };
    Ok(list.iter().filter_map(|d| d["filename"].as_str().map(str::to_string)).collect())
}

/// Every keypad proxy's buttons with their button link connections, read at once.
async fn keypads(s: &Session, p: &c4_project::Project) -> BTreeMap<u32, KeypadRead> {
    let proxies: Vec<u32> = p
        .items
        .values()
        .filter(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("keypad_proxy.c4i")))
        .map(|i| i.id)
        .collect();
    let d = &s.director;
    let reads = futures_util::future::join_all(proxies.into_iter().map(|id| async move {
        let read = async {
            let reply = d.agent_read(id, "GET_PROPERTIES", &[]).await.map_err(|e| e.to_string())?;
            let buttons = c4_ops::keypad::parse_buttons(&reply).ok_or_else(|| "it reported no buttons".to_string())?;
            // Each button's link is named after it, as `keypad_buttons` finds it.
            let links = d.live_connections(id).await.unwrap_or_default();
            Ok::<Vec<(c4_ops::keypad::KeypadButton, Option<u32>)>, String>(buttons
                .into_iter()
                .map(|b| {
                    let want = format!("{} Button Link", b.name);
                    let link = links.iter().find(|c| c.name == want && c.classes.iter().any(|k| k == "BUTTON_LINK")).map(|c| c.id);
                    (b, link)
                })
                .collect())
        };
        let r = match tokio::time::timeout(LIVE_WAIT, read).await {
            Ok(r) => r,
            Err(_) => Err("it didn't answer in time".into()),
        };
        (id, r)
    }));
    reads.await.into_iter().collect()
}

/// Every check asked for, in the page's order, with the controller's and project's names.
pub async fn checks(app: &Arc<App>, a: &HandoverArgs) -> AppResult<(Vec<ProjectCheck>, String, String)> {
    for c in &a.checks {
        if !rules::CHECKS.iter().any(|(id, _)| id == c) {
            let ids: Vec<&str> = rules::CHECKS.iter().map(|(id, _)| *id).collect();
            return Err(other(format!("there is no project check called “{c}”; the checks are {}", ids.join(", "))));
        }
    }
    let want = |id: &str| a.checks.is_empty() || a.checks.iter().any(|c| c == id);
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let cat = s.catalog(false).await?;
    let p = &snap.project;
    let (files, keys) = tokio::join!(
        async { if want("unused_drivers") { driver_files(app, &s).await } else { Ok(vec![]) } },
        async { if want("keypad_buttons") || want("empty_programming") || want("removed_devices") { keypads(&s, p).await } else { BTreeMap::new() } },
    );
    let inputs = rules::Inputs {
        project: p,
        catalog: &cat,
        driver_files: files,
        keypads: keys,
        ignored: c4_ops::diagnostics_ignored(p).1.into_iter().collect::<BTreeSet<u32>>(),
        system_events: rules::system_events(&snap.agents),
    };
    let out = rules::run(&inputs, &a.checks);
    Ok((out, s.director.info.name.clone(), p.name.clone()))
}

fn word(s: Status) -> &'static str {
    match s {
        Status::Pass => "Pass",
        Status::Warn => "Warning",
        Status::Fail => "Problem",
        Status::Skip => "Not checked",
    }
}

/// The results as a report, for the print layout, Markdown and CSV: one row per finding.
pub fn report(app: &App, checks: &[ProjectCheck], director: &str, project: &str) -> Report {
    let count = |s: Status| checks.iter().filter(|c| c.check.status == s).count();
    let found: usize = checks.iter().map(|c| c.findings.len()).sum();
    let facts = vec![
        fact("Controller", director),
        fact("Result", word(rules::overall(checks))),
        fact("Findings", found),
        fact("Checks passed", count(Status::Pass)),
        fact("Not checked", count(Status::Skip)),
    ];
    let mut summary = Table::new("checks", "Checks", &["Check", "Result", "What it found"]).widths(&[3, 2, 9]);
    let mut list = Table::new("findings", "Findings", &["Check", "Finding", "Where to fix it"]).widths(&[3, 9, 3]).group_by(0).empty("Nothing to finish.");
    for c in checks {
        summary.push(vec![c.check.title.clone(), word(c.check.status).into(), c.check.summary.clone()]);
        for f in &c.findings {
            let fix = match (&f.op, &f.jump) {
                (Some(_), _) => "Delete it (approve the change)".to_string(),
                (None, Some(j)) => j.label.clone(),
                _ => String::new(),
            };
            list.push(vec![c.check.title.clone(), f.text.clone(), fix]);
        }
    }
    Report {
        kind: "handover".into(),
        title: "Project handover check".into(),
        subject: if project.is_empty() { director.to_string() } else { project.to_string() },
        generated: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        branding: crate::reports::branding(app),
        facts,
        sections: vec![
            Section::new("Checks").intro("What is left to finish in the project before it is handed over. Each check only reads.").block(Block::Table(summary)),
            Section::new("Findings").block(Block::Table(list)),
        ],
        notes: vec![],
    }
}

/// Run the project checks (all, or the named ones): pass, warn, fail or skip each, every
/// finding with where to fix it, and the printable report.
pub async fn handover(app: &Arc<App>, a: HandoverArgs) -> AppResult<Value> {
    let (checks, director, project) = checks(app, &a).await?;
    let report = report(app, &checks, &director, &project);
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
    pub handover: HandoverArgs,
    /// Where to write the report on this computer (a .md, .csv or .json file).
    pub path: String,
    /// markdown (the default), csv (one row per finding) or json.
    #[serde(default)]
    pub format: Option<String>,
}

/// Run the project checks and save the report as Markdown, CSV or JSON at `path`.
pub async fn export(app: &Arc<App>, a: ExportArgs) -> AppResult<Value> {
    let lower = a.path.to_ascii_lowercase();
    let guess = if lower.ends_with(".json") { "json" } else if lower.ends_with(".csv") { "csv" } else { "markdown" };
    let fmt = a.format.as_deref().unwrap_or(guess).to_ascii_lowercase();
    if !matches!(fmt.as_str(), "markdown" | "md" | "csv" | "json") {
        return Err(other(format!("“{fmt}” isn't a format; use markdown, csv or json")));
    }
    let (checks, director, project) = checks(app, &a.handover).await?;
    let r = report(app, &checks, &director, &project);
    let text = match fmt.as_str() {
        "csv" => r.table("findings").map(Table::to_csv).unwrap_or_default(),
        "json" => serde_json::to_string_pretty(&json!({ "overall": rules::overall(&checks), "checks": checks, "director": director, "project": project }))
            .map_err(other)?,
        _ => r.to_markdown(),
    };
    std::fs::write(&a.path, text).map_err(|e| other(format!("couldn't write {}: {e}", a.path)))?;
    let findings: usize = checks.iter().map(|c| c.findings.len()).sum();
    Ok(json!({ "path": a.path, "format": fmt, "overall": rules::overall(&checks), "findings": findings }))
}
