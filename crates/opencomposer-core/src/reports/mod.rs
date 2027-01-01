//! Printable, exportable reports of a project (Composer Pro's Reports): connections,
//! programming, lighting with the keycap engraving list, and the system; and one for the people
//! who live in the house, room by room in plain words.
//!
//! What it is: reads only. Reports come from the snapshot and catalog a session already holds,
//! plus a few reads Director answers for nothing else (keypad buttons, Zigbee meshes, the
//! controller's identity). What it is not: a writer of anything on the controller. The HTML
//! and print layout are the UI's; `doc` renders Markdown and CSV for assistants and exports.

pub mod doc;
pub mod kinds;

use std::sync::Arc;
use std::time::Duration;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{App, AppError, AppResult, Session};
use doc::{Branding, Report};
use kinds::KeypadRead;

/// A live read the report can do without: one that doesn't answer in time is noted, not fatal.
const LIVE_WAIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    /// Every device's inputs and outputs and what each is wired to, by room, plus network addresses.
    Connections,
    /// Every event that has programming, with its script.
    Programming,
    /// Loads, keypads with button names and LED colours, the keycap engraving list, scenes.
    Lighting,
    /// Controllers, OS version, devices and drivers with versions, Zigbee, agents.
    System,
    /// For the homeowner, in plain words: room by room what's there and what each keypad button
    /// does, then the house's lighting scenes and schedules.
    Homeowner,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    #[default]
    Markdown,
    Csv,
    /// The report as data (sections, tables, scripts), as the app renders it.
    Json,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReportArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub kind: ReportKind,
    /// markdown (default), csv or json.
    #[serde(default)]
    pub format: ReportFormat,
    /// With csv: only this table, by id (connections, network, events, loads, paddle_leds, keypad_buttons,
    /// engraving, scenes, controllers, devices, drivers, zigbee, agents; the home guide's scenes, schedules and
    /// room_<id>_things / _buttons / _automatic). Without it, every table of the report.
    #[serde(default)]
    pub table: Option<String>,
    /// Write the Markdown or CSV here as well (the app's Save dialog).
    #[serde(default)]
    #[schemars(skip)]
    pub path: Option<String>,
}

pub fn branding(app: &App) -> Branding {
    let c = app.config().reports;
    let some = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    Branding { dealer: some(c.dealer), contact: some(c.contact), logo: c.logo }
}

/// Build one report from the active (or named) Director's project.
pub async fn build(app: &Arc<App>, director: Option<&str>, kind: ReportKind) -> AppResult<Report> {
    let s = app.session(director).await?;
    let snap = s.snapshot(false).await?;
    let cat = s.catalog(false).await?;
    let p = &snap.project;
    let mut r = match kind {
        ReportKind::Connections => kinds::connections(p, &crate::views::connections(p, &cat, None, None, false)),
        ReportKind::Programming => {
            // The same read as get_programming: live event names and runtime variables resolved.
            let prog = crate::actions::programming(app, crate::actions::ProgrammingArgs { director: Some(s.id.clone()), device: None }).await?;
            kinds::programming(p, &prog)
        }
        ReportKind::Lighting => kinds::lighting(p, &cat, &snap.agents, keypads(&s, p).await),
        ReportKind::Homeowner => {
            let prog = crate::actions::programming(app, crate::actions::ProgrammingArgs { director: Some(s.id.clone()), device: None }).await?;
            kinds::homeowner(p, &snap.agents, keypads(&s, p).await, &prog)
        }
        ReportKind::System => {
            let saved = app.resolve_director(Some(&s.id))?;
            let mut notes = Vec::new();
            let about = match app.sysman_target(&s).await {
                Ok((host, identity, pin)) => match tokio::time::timeout(LIVE_WAIT, c4_sysman::about(&host, &identity, pin.as_deref())).await {
                    Ok(Ok(a)) => Some(a),
                    Ok(Err(e)) => {
                        notes.push(format!("The controller's system manager didn't answer ({e}), so its model and service tag are missing."));
                        None
                    }
                    Err(_) => {
                        notes.push("The controller's system manager didn't answer in time, so its model and service tag are missing.".into());
                        None
                    }
                },
                Err(e) => {
                    notes.push(format!("The controller's model and service tag are missing: {e}"));
                    None
                }
            };
            let zigbee = match tokio::time::timeout(LIVE_WAIT * 2, crate::actions::zigbee_overview_of(&s, p, None)).await {
                Ok(z) => Some(z),
                Err(_) => {
                    notes.push("The Zigbee meshes didn't answer in time, so only the project's Zigbee devices are counted.".into());
                    None
                }
            };
            let extras = kinds::SystemExtras { director_name: saved.name.clone(), host: saved.host.clone(), about, zigbee };
            let mut r = kinds::system(p, &cat, &s.director.info, extras);
            notes.append(&mut r.notes);
            r.notes = notes;
            r
        }
    };
    r.generated = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    r.branding = branding(app);
    Ok(r)
}

/// Every keypad's buttons: a keypad proxy's from its GET_PROPERTIES, an older keypad's LEDs from
/// its saved state. Read at once; one that doesn't answer is noted in the report.
async fn keypads(s: &Session, p: &c4_project::Project) -> Vec<KeypadRead> {
    let proxies: Vec<u32> = p
        .items
        .values()
        .filter(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("keypad_proxy.c4i")))
        .map(|i| i.id)
        .collect();
    let older: Vec<u32> = p.items.keys().copied().filter(|id| crate::keypad_leds::is_keypad(p, *id)).collect();
    let d = &s.director;
    let proxy_reads = futures_util::future::join_all(proxies.into_iter().map(|id| async move {
        let read = match tokio::time::timeout(LIVE_WAIT, d.agent_read(id, "GET_PROPERTIES", &[])).await {
            Ok(Ok(reply)) => c4_ops::keypad::parse_buttons(&reply).ok_or_else(|| "it reported no buttons".to_string()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("it didn't answer in time".into()),
        };
        KeypadRead::Buttons(id, read)
    }));
    let older_reads = futures_util::future::join_all(older.into_iter().map(|id| async move {
        let read = match tokio::time::timeout(LIVE_WAIT, d.item_state(id)).await {
            Ok(Ok(state)) => state.as_deref().and_then(c4_ops::keypad::parse_button_leds).ok_or_else(|| "its saved state has no button settings".to_string()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("it didn't answer in time".into()),
        };
        KeypadRead::Leds(id, read)
    }));
    let (mut a, b) = tokio::join!(proxy_reads, older_reads);
    a.extend(b);
    a
}

/// The `project_report` tool: a report as Markdown, CSV or data.
pub async fn project_report(app: &Arc<App>, a: ReportArgs) -> AppResult<Value> {
    let r = build(app, a.director.as_deref(), a.kind).await?;
    let file_name = |ext: &str, table: Option<&str>| {
        let base = format!("{} {}", r.subject, r.title);
        let base = match table {
            Some(t) => format!("{base} {t}"),
            None => base,
        };
        format!("{}.{ext}", base.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"))
    };
    let write = |text: &str| -> AppResult<()> {
        if let Some(path) = &a.path {
            std::fs::write(path, text).map_err(|e| AppError::Other(format!("couldn't write {path}: {e}")))?;
        }
        Ok(())
    };
    Ok(match a.format {
        ReportFormat::Json => json!({ "report": r }),
        ReportFormat::Markdown => {
            let md = r.to_markdown();
            write(&md)?;
            json!({ "kind": r.kind, "title": r.title, "file_name": file_name("md", None), "markdown": md, "path": a.path })
        }
        ReportFormat::Csv => match &a.table {
            Some(id) => {
                let t = r.table(id).ok_or_else(|| {
                    let ids: Vec<&str> = r.tables().map(|t| t.id.as_str()).collect();
                    AppError::Other(format!("the {} has no table {id}; its tables are {}", r.title.to_lowercase(), ids.join(", ")))
                })?;
                let csv = t.to_csv();
                write(&csv)?;
                json!({ "table": t.id, "title": t.title, "rows": t.rows.len(), "file_name": file_name("csv", Some(&t.id)), "csv": csv, "path": a.path })
            }
            None => {
                if a.path.is_some() {
                    return Err(AppError::Other("pick one table to save as CSV".into()));
                }
                let tables: Vec<Value> = r.tables().map(|t| json!({ "table": t.id, "title": t.title, "rows": t.rows.len(), "csv": t.to_csv() })).collect();
                json!({ "kind": r.kind, "title": r.title, "tables": tables, "notes": r.notes })
            }
        },
    })
}
