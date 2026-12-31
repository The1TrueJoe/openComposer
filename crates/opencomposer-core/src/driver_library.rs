//! Browsing the online driver sources (Control4's database and the Open C4 Drivers registry)
//! by manufacturer, category and model, and downloading one, several or every result into the
//! driver library (`library.rs`) as a background job.
//!
//! One job at a time. It is saved to `driver-downloads.json` in the data folder as it goes, so a
//! job cut short (the app quit, the network dropped, Cancel) carries on with Resume: what isn't
//! done runs again, and anything a cut-short run already stored counts as current and is skipped.
//! Files already in the library at the same or a newer version are skipped without a download.
//!
//! The sources are asked gently: at most [`PER_SOURCE`] downloads at once from each, [`GAP`]
//! between starts, and a growing pause for the whole source when it answers 429 or 5xx. A run
//! takes at most [`MAX_ITEMS`] drivers. Every file is checked (md5 for Control4's, sha256 for
//! the registry's) before it is kept.
//!
//! What it is not: an install. Nothing here talks to a controller; `install_driver` and
//! `add_driver` take files from the library afterwards. A file is resumed whole, not by bytes.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c4_drivers::browse::{self, Count, Filter};
use c4_drivers::updates::Source;
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::state::{App, AppError, AppResult};

/// The most drivers one run downloads; a filter matching more is refused with a way to narrow it.
pub const MAX_ITEMS: usize = 5000;
/// Downloads at once from each source.
pub const PER_SOURCE: usize = 2;
/// The pause between starting two downloads from one source.
pub const GAP: Duration = Duration::from_millis(400);
/// Tries per file before it is marked failed.
const TRIES: u32 = 4;
/// Rows per page when listing every result of a filter.
const LIST_PAGE: u32 = 200;
const FILE: &str = "driver-downloads.json";
/// The event the UI follows a job by.
pub const EVENT: &str = "driver-downloads";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Pending,
    Done,
    Skipped,
    Failed,
}

/// One driver in a job.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub source: Source,
    pub filename: String,
    #[serde(default)]
    pub name: String,
    /// The registry's id (registry drivers only).
    #[serde(default)]
    pub id: String,
    /// The version the source lists up front (Control4's database does; the registry's is read
    /// from its record when the file is fetched).
    #[serde(default)]
    pub version: Option<i64>,
    /// Control4's md5 for the file, so the index isn't asked again per file.
    #[serde(default)]
    pub md5: String,
    pub state: ItemState,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub started: DateTime<Utc>,
    /// What was asked for, in words.
    pub label: String,
    pub items: Vec<Item>,
    /// Downloading now. A saved job read back with this set was cut short.
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub finished: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub total: usize,
    pub pending: usize,
    pub done: usize,
    pub skipped: usize,
    pub failed: usize,
}

impl Job {
    pub fn counts(&self) -> Counts {
        let mut c = Counts { total: self.items.len(), ..Default::default() };
        for i in &self.items {
            match i.state {
                ItemState::Pending => c.pending += 1,
                ItemState::Done => c.done += 1,
                ItemState::Skipped => c.skipped += 1,
                ItemState::Failed => c.failed += 1,
            }
        }
        c
    }

    /// What the UI and the MCP get: the counts, what failed (up to 100) and, when asked, every item.
    fn summary(&self, items: bool) -> Value {
        let failed: Vec<&Item> = self.items.iter().filter(|i| i.state == ItemState::Failed).take(100).collect();
        let mut v = json!({
            "id": self.id, "label": self.label, "started": self.started, "finished": self.finished,
            "running": self.running, "cancelled": self.cancelled, "counts": self.counts(), "failed": failed,
            "interrupted": !self.running && !self.cancelled && self.finished.is_none(),
        });
        if items {
            v["items"] = json!(self.items);
        }
        v
    }
}

/// The job in memory, once read or started.
static JOB: Mutex<Option<Job>> = Mutex::new(None);
/// Set while a run's task is alive (not saved: a job read from disk never is).
static ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

fn path(app: &App) -> std::path::PathBuf {
    app.paths.data.join(FILE)
}

fn save(app: &App, job: &Job) {
    let tmp = path(app).with_extension("json.part");
    let r = serde_json::to_vec(job).map_err(std::io::Error::other).and_then(|b| std::fs::write(&tmp, b)).and_then(|_| std::fs::rename(&tmp, path(app)));
    if let Err(e) = r {
        tracing::warn!("driver downloads: couldn't save the job's progress: {e}");
    }
}

/// The current job, read from disk the first time. One saved as running, with no run alive in
/// this process, was cut short: it is shown as interrupted, ready to resume.
fn current(app: &App) -> Option<Job> {
    let mut g = JOB.lock().unwrap();
    if g.is_none() {
        *g = std::fs::read(path(app)).ok().and_then(|b| serde_json::from_slice::<Job>(&b).ok());
    }
    if let Some(j) = g.as_mut() {
        if j.running && !ACTIVE.load(Ordering::SeqCst) {
            j.running = false;
        }
    }
    g.clone()
}

fn with_job<T>(f: impl FnOnce(&mut Job) -> T) -> Option<T> {
    JOB.lock().unwrap().as_mut().map(f)
}

fn parse_source(s: Option<&str>) -> AppResult<Option<Source>> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("all") => Ok(None),
        Some("control4") => Ok(Some(Source::Control4)),
        Some("openc4drivers") | Some("registry") => Ok(Some(Source::Openc4drivers)),
        Some(other) => Err(AppError::Other(format!("source must be control4, openc4drivers or all, not “{other}”"))),
    }
}

/// The library's files by lowercase name, with the newest version any copy has (`None`: a copy
/// whose driver.xml gives no version).
fn library_versions(app: &App) -> BTreeMap<String, Option<i64>> {
    let mut out: BTreeMap<String, Option<i64>> = BTreeMap::new();
    for d in crate::library::list(app) {
        let e = out.entry(d.meta.filename.to_ascii_lowercase()).or_insert(d.meta.version);
        *e = (*e).max(d.meta.version);
    }
    out
}

/// Whether a library copy at `have` is current for a source listing `want`. A copy with no
/// version, or a source that doesn't say, is not assumed current.
pub fn is_current(have: Option<Option<i64>>, want: Option<i64>) -> bool {
    matches!((have, want), (Some(Some(h)), Some(w)) if h >= w)
}

// ---- browse --------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct BrowseArgs {
    /// Free text: name, manufacturer, model…
    #[serde(default)]
    pub text: String,
    /// Exact manufacturer, from the `facets` list.
    #[serde(default)]
    pub manufacturer: String,
    /// A category from the `facets` list; Control4's and the registry's names for the same
    /// category match each other (Audio/Video = av, Lights = lighting…).
    #[serde(default)]
    pub category: String,
    /// Part of the model name, any case.
    #[serde(default)]
    pub model: String,
    /// `control4`, `openc4drivers` or `all` (default).
    #[serde(default)]
    pub source: Option<String>,
    /// Page number from 0; each source gives up to `rows` per page.
    #[serde(default)]
    pub page: u32,
    /// Rows per source per page (default 50, max 200).
    #[serde(default)]
    pub rows: Option<u32>,
    /// Also return the manufacturers and categories to filter by (two extra light queries).
    #[serde(default)]
    pub facets: bool,
}

impl BrowseArgs {
    fn filter(&self) -> Filter {
        Filter { text: self.text.clone(), manufacturer: self.manufacturer.clone(), category: self.category.clone(), model: self.model.clone() }
    }
}

/// One merged filter list: each name once (manufacturers by case, categories through their
/// aliases, the database's name kept), with how many drivers each source has.
fn merge_counts(c4: &[Count], reg: &[Count], same: impl Fn(&str, &str) -> bool) -> Vec<Value> {
    let mut rows: Vec<(String, u64, u64)> = c4.iter().map(|c| (c.name.clone(), c.count, 0)).collect();
    for r in reg {
        match rows.iter_mut().find(|x| same(&x.0, &r.name)) {
            Some(x) => x.2 += r.count,
            None => rows.push((r.name.clone(), 0, r.count)),
        }
    }
    rows.sort_by_key(|r| r.0.to_ascii_lowercase());
    rows.into_iter().map(|(name, a, b)| json!({ "name": name, "control4": a, "openc4drivers": b })).collect()
}

/// A page of drivers from both sources for a filter, each marked with what the library holds.
pub async fn browse(app: &Arc<App>, a: BrowseArgs) -> AppResult<Value> {
    let only = parse_source(a.source.as_deref())?;
    let rows = a.rows.unwrap_or(50).clamp(1, 200);
    let f = a.filter();
    let want = |s: Source| only.is_none_or(|o| o == s);
    let c4 = async {
        if !want(Source::Control4) {
            return None;
        }
        Some(browse::control4_page(&app.http, &f, a.page as u64 * rows as u64, rows).await)
    };
    let reg = async {
        if !want(Source::Openc4drivers) {
            return None;
        }
        Some(c4_drivers::registry::catalog(&app.http).await)
    };
    let (c4, reg) = tokio::join!(c4, reg);
    let lib = library_versions(app);
    let mut drivers = Vec::new();
    let mut sources = serde_json::Map::new();
    let mut total = 0u64;
    match &c4 {
        Some(Ok(r)) => {
            total += r.total;
            for d in &r.drivers {
                let have = lib.get(&d.filename.to_ascii_lowercase()).copied();
                let mut v = serde_json::to_value(d).unwrap_or_default();
                v["source"] = json!("control4");
                v["install_from"] = json!("online");
                v["library_version"] = json!(have.flatten());
                v["in_library"] = json!(have.is_some());
                v["current"] = json!(is_current(have, d.version));
                drivers.push(v);
            }
            sources.insert("control4".into(), json!({ "total": r.total, "shown": r.drivers.len() }));
        }
        Some(Err(e)) => {
            sources.insert("control4".into(), json!({ "error": format!("driver database unreachable: {e}") }));
        }
        None => {}
    }
    let mut reg_all = Vec::new();
    match reg {
        Some(Ok(all)) => {
            reg_all = all.clone();
            let hits = browse::registry_filter(all, &f);
            total += hits.len() as u64;
            let start = (a.page as usize).saturating_mul(rows as usize);
            let page: Vec<_> = hits.iter().skip(start).take(rows as usize).collect();
            for d in &page {
                let have = lib.get(&d.filename.to_ascii_lowercase()).copied();
                let mut v = serde_json::to_value(d).unwrap_or_default();
                v["source"] = json!("openc4drivers");
                v["install_from"] = json!(format!("registry:{}", d.id));
                v["library_version"] = json!(have.flatten());
                v["in_library"] = json!(have.is_some());
                // The registry's list doesn't carry the driver's version; the download checks it.
                v["current"] = json!(false);
                drivers.push(v);
            }
            sources.insert("openc4drivers".into(), json!({ "total": hits.len(), "shown": page.len() }));
        }
        Some(Err(e)) => {
            sources.insert("openc4drivers".into(), json!({ "error": e.to_string() }));
        }
        None => {}
    }
    if c4.as_ref().is_none_or(|r| r.is_err()) && sources.get("openc4drivers").is_none_or(|s| s.get("error").is_some()) {
        let why: Vec<String> = sources.iter().filter_map(|(k, v)| v["error"].as_str().map(|e| format!("{k}: {e}"))).collect();
        return Err(AppError::Other(format!("no driver source answered ({})", why.join("; "))));
    }
    let mut out = json!({ "total": total, "page": a.page, "rows": rows, "sources": sources, "drivers": drivers, "max_per_run": MAX_ITEMS });
    if a.facets {
        let c4f = if want(Source::Control4) { browse::control4_facets(&app.http, &f).await.unwrap_or_default() } else { Default::default() };
        let regf = if want(Source::Openc4drivers) {
            // Each list leaves out its own filter, as the database's does.
            let m = browse::registry_facets(&browse::registry_filter(reg_all.clone(), &Filter { manufacturer: String::new(), ..f.clone() }));
            let c = browse::registry_facets(&browse::registry_filter(reg_all, &Filter { category: String::new(), ..f.clone() }));
            browse::Facets { manufacturers: m.manufacturers, categories: c.categories }
        } else {
            Default::default()
        };
        out["facets"] = json!({
            "manufacturers": merge_counts(&c4f.manufacturers, &regf.manufacturers, |a, b| a.eq_ignore_ascii_case(b)),
            "categories": merge_counts(&c4f.categories, &regf.categories, browse::same_category),
        });
    }
    Ok(out)
}

// ---- download ------------------------------------------------------------------------------------

/// A driver picked from a browse result.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Pick {
    /// `control4` or `openc4drivers`, as the result's `source` says.
    pub source: String,
    pub filename: String,
    /// The registry's id (registry drivers).
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The version the result lists (Control4's), to skip a library copy that is current.
    #[serde(default)]
    pub version: Option<i64>,
    /// The result's md5 (Control4's).
    #[serde(default)]
    pub md5: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DownloadArgs {
    /// These drivers, from browse_drivers results. Leave empty and set `all` to take every result
    /// of the filter instead.
    #[serde(default)]
    pub drivers: Vec<Pick>,
    /// Every driver the filter below matches, across every page (at most 5000).
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub model: String,
    /// `control4`, `openc4drivers` or `all` (default).
    #[serde(default)]
    pub source: Option<String>,
}

fn label(f: &Filter, only: Option<Source>, n: usize) -> String {
    let mut parts: Vec<String> = [&f.manufacturer, &f.category].iter().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect();
    if !f.model.trim().is_empty() {
        parts.push(format!("model “{}”", f.model.trim()));
    }
    if !f.text.trim().is_empty() {
        parts.push(format!("“{}”", f.text.trim()));
    }
    if let Some(s) = only {
        parts.push(if s == Source::Control4 { "Control4's database".into() } else { "Open C4 Drivers".into() });
    }
    let what = if parts.is_empty() { "Every driver".to_string() } else { parts.join(", ") };
    format!("{what} ({n} driver{})", if n == 1 { "" } else { "s" })
}

/// One item per file name: a name listed by both sources (or twice) is kept once, the first seen
/// (Control4's database is listed first), and the rest are marked skipped, since the library keeps
/// one file per name.
pub fn dedupe(items: Vec<Item>) -> Vec<Item> {
    let mut seen: BTreeMap<String, Source> = BTreeMap::new();
    items
        .into_iter()
        .map(|mut i| {
            let k = i.filename.to_ascii_lowercase();
            match seen.get(&k) {
                Some(first) if i.state == ItemState::Pending => {
                    i.state = ItemState::Skipped;
                    i.message = Some(format!(
                        "the same file name as the one from {}; the library keeps one file per name",
                        if *first == Source::Control4 { "Control4's database" } else { "Open C4 Drivers" }
                    ));
                }
                Some(_) => {}
                None => {
                    seen.insert(k, i.source);
                }
            }
            i
        })
        .collect()
}

/// Every driver a filter matches, across all pages, as job items (at most [`MAX_ITEMS`]).
async fn list_all(app: &Arc<App>, f: &Filter, only: Option<Source>) -> AppResult<Vec<Item>> {
    let want = |s: Source| only.is_none_or(|o| o == s);
    let mut items = Vec::new();
    if want(Source::Openc4drivers) {
        let all = c4_drivers::registry::catalog(&app.http).await.map_err(|e| AppError::Other(e.to_string()))?;
        for d in browse::registry_filter(all, f) {
            items.push(Item {
                source: Source::Openc4drivers,
                filename: d.filename,
                name: d.name,
                id: d.id,
                version: None,
                md5: String::new(),
                state: ItemState::Pending,
                message: None,
            });
        }
    }
    let mut c4 = Vec::new();
    if want(Source::Control4) {
        let mut start = 0u64;
        loop {
            let page = browse::control4_page(&app.http, f, start, LIST_PAGE).await.map_err(|e| AppError::Other(format!("Control4's driver database: {e}")))?;
            if page.total as usize + items.len() > MAX_ITEMS {
                return Err(too_many(page.total as usize + items.len()));
            }
            let got = page.drivers.len();
            c4.extend(page.drivers.into_iter().map(|d| Item {
                source: Source::Control4,
                filename: d.filename,
                name: d.name,
                id: String::new(),
                version: d.version,
                md5: d.md5,
                state: ItemState::Pending,
                message: None,
            }));
            start += LIST_PAGE as u64;
            if got == 0 || start >= page.total {
                break;
            }
            // The listing is paced too: a few hundred pages is still a lot of asking.
            tokio::time::sleep(GAP).await;
        }
    }
    if c4.len() + items.len() > MAX_ITEMS {
        return Err(too_many(c4.len() + items.len()));
    }
    c4.extend(items);
    Ok(c4)
}

fn too_many(n: usize) -> AppError {
    AppError::Other(format!(
        "{n} drivers match, and one run downloads at most {MAX_ITEMS} so the driver sources aren't flooded. Narrow it with a manufacturer, category or model, and run the rest as another job."
    ))
}

/// Start a job for the picked drivers or every result of a filter. Refused while one runs.
pub async fn download(app: &Arc<App>, a: DownloadArgs) -> AppResult<Value> {
    if ACTIVE.load(Ordering::SeqCst) {
        return Err(AppError::Other("a driver download is already running; wait for it, or cancel it first".into()));
    }
    let only = parse_source(a.source.as_deref())?;
    let f = Filter { text: a.text, manufacturer: a.manufacturer, category: a.category, model: a.model };
    let (items, label) = if !a.drivers.is_empty() {
        let mut items = Vec::new();
        for p in a.drivers {
            let source = parse_source(Some(p.source.as_str()))?
                .ok_or_else(|| AppError::Other(format!("{}: source must be control4 or openc4drivers", p.filename)))?;
            if source == Source::Openc4drivers && p.id.trim().is_empty() {
                return Err(AppError::Other(format!("{}: a registry driver needs its id", p.filename)));
            }
            items.push(Item { source, filename: p.filename, name: p.name, id: p.id, version: p.version, md5: p.md5, state: ItemState::Pending, message: None });
        }
        if items.len() > MAX_ITEMS {
            return Err(too_many(items.len()));
        }
        let n = items.len();
        (items, format!("{n} picked driver{}", if n == 1 { "" } else { "s" }))
    } else if a.all {
        let items = list_all(app, &f, only).await?;
        let n = items.len();
        (items, label(&f, only, n))
    } else {
        return Err(AppError::Other("name the drivers to download, or set all to download every result of the filter".into()));
    };
    if items.is_empty() {
        return Err(AppError::Other("nothing matches that filter, so there's nothing to download".into()));
    }
    // What's in the library at the version the source lists is skipped now, without asking.
    let lib = library_versions(app);
    let items: Vec<Item> = dedupe(items)
        .into_iter()
        .map(|mut i| {
            let have = lib.get(&i.filename.to_ascii_lowercase()).copied();
            if i.state == ItemState::Pending && is_current(have, i.version) {
                i.state = ItemState::Skipped;
                i.message = Some(format!("already in the library at version {}", have.flatten().unwrap_or_default()));
            }
            i
        })
        .collect();
    let job = Job { id: uuid::Uuid::new_v4().to_string(), started: Utc::now(), label, items, running: true, cancelled: false, finished: None };
    *JOB.lock().unwrap() = Some(job.clone());
    save(app, &job);
    spawn(app.clone());
    Ok(job.summary(false))
}

/// Carry on with the saved job: what is pending or failed runs again.
pub async fn resume(app: &Arc<App>) -> AppResult<Value> {
    if ACTIVE.load(Ordering::SeqCst) {
        return Err(AppError::Other("the driver download is already running".into()));
    }
    current(app).ok_or_else(|| AppError::Other("there's no driver download to resume".into()))?;
    let job = with_job(|j| {
        for i in j.items.iter_mut().filter(|i| i.state == ItemState::Failed) {
            i.state = ItemState::Pending;
            i.message = None;
        }
        j.running = true;
        j.cancelled = false;
        j.finished = None;
        j.clone()
    })
    .expect("read above");
    if job.counts().pending == 0 {
        with_job(|j| j.running = false);
        return Ok(json!({ "message": "Nothing is left to download.", "job": current(app).map(|j| j.summary(false)) }));
    }
    save(app, &job);
    spawn(app.clone());
    Ok(job.summary(false))
}

/// Stop after the downloads in flight; Resume carries on.
pub fn cancel(app: &App) -> AppResult<Value> {
    if !ACTIVE.load(Ordering::SeqCst) {
        return Err(AppError::Other("no driver download is running".into()));
    }
    CANCEL.store(true, Ordering::SeqCst);
    Ok(json!({ "message": "Stopping after the downloads in flight. Resume carries on where it stopped.", "job": current(app).map(|j| j.summary(false)) }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StatusArgs {
    /// `status` (default), `cancel` or `resume`.
    #[serde(default)]
    pub action: Option<String>,
    /// Include every item with its state (a job can list thousands).
    #[serde(default)]
    pub items: bool,
}

/// The job's progress, or cancel/resume it.
pub async fn status(app: &Arc<App>, a: StatusArgs) -> AppResult<Value> {
    match a.action.as_deref().unwrap_or("status") {
        "status" => Ok(json!({ "job": current(app).map(|j| j.summary(a.items)) })),
        "cancel" => cancel(app),
        "resume" => resume(app).await,
        other => Err(AppError::Other(format!("action must be status, cancel or resume, not “{other}”"))),
    }
}

fn spawn(app: Arc<App>) {
    ACTIVE.store(true, Ordering::SeqCst);
    CANCEL.store(false, Ordering::SeqCst);
    tokio::spawn(async move {
        run(&app).await;
        let job = with_job(|j| {
            j.running = false;
            j.cancelled = CANCEL.load(Ordering::SeqCst);
            if j.counts().pending == 0 {
                j.finished = Some(Utc::now());
            }
            j.clone()
        });
        ACTIVE.store(false, Ordering::SeqCst);
        if let Some(j) = job {
            save(&app, &j);
            let c = j.counts();
            tracing::info!(target: "opencomposer::activity", "driver downloads: {} downloaded, {} skipped, {} failed of {}", c.done, c.skipped, c.failed, c.total);
            app.emit(EVENT, j.summary(false));
        }
    });
}

/// Paces one source: downloads start [`GAP`] apart, and a source that asked us to slow down
/// holds every download from it until its pause is over.
struct Lane {
    next: tokio::sync::Mutex<tokio::time::Instant>,
}

impl Lane {
    fn new() -> Self {
        Self { next: tokio::sync::Mutex::new(tokio::time::Instant::now()) }
    }

    async fn turn(&self) {
        let at = {
            let mut n = self.next.lock().await;
            let at = (*n).max(tokio::time::Instant::now());
            *n = at + GAP;
            at
        };
        tokio::time::sleep_until(at).await;
    }

    async fn hold(&self, d: Duration) {
        let mut n = self.next.lock().await;
        *n = (*n).max(tokio::time::Instant::now() + d);
    }
}

/// Whether a failed request is worth another try: the source was busy or briefly away (429,
/// 5xx, no answer). A missing file or a bad checksum isn't.
pub fn retryable(status: Option<u16>, network: bool) -> bool {
    match status {
        Some(429) | Some(500..=599) => true,
        Some(_) => false,
        None => network,
    }
}

/// The pause before try `n` (from 1): 2, 4, 8… seconds, at most 60.
pub fn backoff(n: u32) -> Duration {
    Duration::from_secs((1u64 << n.min(6)).min(60))
}

/// Why one download failed, and whether trying again could help.
struct Failure {
    message: String,
    retry: bool,
}

fn from_c4(e: c4_drivers::DownloadError) -> Failure {
    let retry = match &e {
        c4_drivers::DownloadError::Http { source, .. } => retryable(source.status().map(|s| s.as_u16()), source.is_connect() || source.is_timeout() || source.is_request()),
        _ => false,
    };
    Failure { message: e.to_string(), retry }
}

fn from_reg(e: c4_drivers::registry::RegistryError) -> Failure {
    let retry = match &e {
        c4_drivers::registry::RegistryError::Http(source) => retryable(source.status().map(|s| s.as_u16()), source.is_connect() || source.is_timeout() || source.is_request()),
        _ => false,
    };
    Failure { message: e.to_string(), retry }
}

/// What happened to one driver.
enum Fetched {
    Stored(Option<i64>),
    Current(String),
}

async fn fetch_once(app: &Arc<App>, lib: &BTreeMap<String, Option<i64>>, item: &Item) -> Result<Fetched, Failure> {
    let bytes = match item.source {
        Source::Control4 => {
            if item.md5.is_empty() {
                c4_drivers::download(&app.http, &item.filename).await.map_err(from_c4)?
            } else {
                c4_drivers::download_checked(&app.http, &item.filename, &item.md5).await.map_err(from_c4)?
            }
        }
        Source::Openc4drivers => {
            let det = c4_drivers::registry::detail(&app.http, &item.id).await.map_err(from_reg)?;
            let ver = det.preferred().cloned().ok_or_else(|| Failure { message: format!("{} has no downloadable version", item.id), retry: false })?;
            // The registry's record says which version this is, so a current copy isn't fetched.
            let have = lib.get(&item.filename.to_ascii_lowercase()).copied();
            if is_current(have, ver.driver_version) {
                return Ok(Fetched::Current(format!("already in the library at version {}", have.flatten().unwrap_or_default())));
            }
            c4_drivers::registry::download_release(&app.http, &item.filename, &ver).await.map_err(from_reg)?
        }
    };
    let stored = crate::library::store(app, &item.filename, &bytes)
        .map_err(|e| Failure { message: format!("downloaded, but not kept: {e}"), retry: false })?;
    Ok(Fetched::Stored(stored.meta.version))
}

async fn fetch(app: &Arc<App>, lane: &Lane, lib: &BTreeMap<String, Option<i64>>, item: &Item) -> Result<Fetched, String> {
    let mut n = 0;
    loop {
        lane.turn().await;
        match fetch_once(app, lib, item).await {
            Ok(f) => return Ok(f),
            Err(f) if f.retry && n + 1 < TRIES && !CANCEL.load(Ordering::SeqCst) => {
                n += 1;
                // The whole source waits, not just this file: it was the source that was busy.
                lane.hold(backoff(n)).await;
            }
            Err(f) => return Err(if n > 0 { format!("{} (after {} tries)", f.message, n + 1) } else { f.message }),
        }
    }
}

async fn run(app: &Arc<App>) {
    // Read once per run: a resumed job's files that the cut-short run already stored are current
    // now, so they're skipped here rather than downloaded again.
    let lib = library_versions(app);
    let job = with_job(|j| {
        for i in j.items.iter_mut().filter(|i| i.state == ItemState::Pending) {
            let have = lib.get(&i.filename.to_ascii_lowercase()).copied();
            if is_current(have, i.version) {
                i.state = ItemState::Skipped;
                i.message = Some(format!("already in the library at version {}", have.flatten().unwrap_or_default()));
            }
        }
        j.clone()
    });
    let Some(job) = job else { return };
    let lib = &lib;
    let pending = |s: Source| -> Vec<usize> { job.items.iter().enumerate().filter(|(_, i)| i.state == ItemState::Pending && i.source == s).map(|(n, _)| n).collect() };
    let lanes = [(Source::Control4, pending(Source::Control4)), (Source::Openc4drivers, pending(Source::Openc4drivers))];
    let saved = Mutex::new(std::time::Instant::now());
    let work = lanes.into_iter().map(|(_, idx)| {
        let saved = &saved;
        let job = &job;
        async move {
            let lane = Lane::new();
            futures_util::stream::iter(idx)
                .for_each_concurrent(PER_SOURCE, |n| {
                    let lane = &lane;
                    async move {
                        if CANCEL.load(Ordering::SeqCst) {
                            return;
                        }
                        let item = &job.items[n];
                        let (state, message) = match fetch(app, lane, lib, item).await {
                            Ok(Fetched::Stored(v)) => (ItemState::Done, v.map(|v| format!("version {v}"))),
                            Ok(Fetched::Current(m)) => (ItemState::Skipped, Some(m)),
                            Err(m) => (ItemState::Failed, Some(m)),
                        };
                        let snapshot = with_job(|j| {
                            if let Some(i) = j.items.get_mut(n) {
                                i.state = state;
                                i.message = message;
                            }
                            j.summary(false)
                        });
                        // Saved every few seconds, not per file: a cut-short run re-checks the
                        // last few, which the library then has, so they're skipped.
                        let due = {
                            let mut s = saved.lock().unwrap();
                            let due = s.elapsed() >= Duration::from_secs(3);
                            if due {
                                *s = std::time::Instant::now();
                            }
                            due
                        };
                        if due {
                            let j = JOB.lock().unwrap().clone();
                            if let Some(j) = j {
                                save(app, &j);
                            }
                        }
                        if let Some(s) = snapshot {
                            app.emit(EVENT, s);
                        }
                    }
                })
                .await;
        }
    });
    futures_util::future::join_all(work).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(src: Source, f: &str, v: Option<i64>) -> Item {
        Item { source: src, filename: f.into(), name: String::new(), id: String::new(), version: v, md5: String::new(), state: ItemState::Pending, message: None }
    }

    #[test]
    fn current_only_when_both_versions_are_known() {
        assert!(is_current(Some(Some(5)), Some(5)));
        assert!(is_current(Some(Some(6)), Some(5)));
        assert!(!is_current(Some(Some(4)), Some(5)));
        assert!(!is_current(Some(None), Some(5)));
        assert!(!is_current(None, Some(5)));
        assert!(!is_current(Some(Some(5)), None));
    }

    #[test]
    fn a_file_name_is_downloaded_once() {
        let got = dedupe(vec![item(Source::Control4, "a.c4z", Some(1)), item(Source::Openc4drivers, "A.c4z", None), item(Source::Openc4drivers, "b.c4z", None)]);
        let states: Vec<_> = got.iter().map(|i| (i.filename.as_str(), i.state)).collect();
        assert_eq!(states, [("a.c4z", ItemState::Pending), ("A.c4z", ItemState::Skipped), ("b.c4z", ItemState::Pending)]);
        assert!(got[1].message.as_deref().unwrap().contains("Control4's database"));
    }

    #[test]
    fn only_busy_or_unreachable_sources_are_retried() {
        assert!(retryable(Some(429), false));
        assert!(retryable(Some(503), false));
        assert!(!retryable(Some(404), true));
        assert!(!retryable(Some(403), false));
        assert!(retryable(None, true));
        assert!(!retryable(None, false));
        assert_eq!(backoff(1), Duration::from_secs(2));
        assert_eq!(backoff(3), Duration::from_secs(8));
        assert_eq!(backoff(20), Duration::from_secs(60));
    }

    #[test]
    fn counts_and_interrupted() {
        let mut j = Job { id: "x".into(), started: Utc::now(), label: "l".into(), items: vec![item(Source::Control4, "a.c4z", None); 3], running: false, cancelled: false, finished: None };
        j.items[0].state = ItemState::Done;
        j.items[1].state = ItemState::Failed;
        assert_eq!(j.counts(), Counts { total: 3, pending: 1, done: 1, skipped: 0, failed: 1 });
        let s = j.summary(false);
        assert_eq!(s["interrupted"], json!(true));
        assert!(s.get("items").is_none());
        assert_eq!(s["failed"].as_array().unwrap().len(), 1);
        j.cancelled = true;
        assert_eq!(j.summary(true)["interrupted"], json!(false));
    }

    #[test]
    fn filter_lists_merge_by_alias() {
        let c = |n: &str, k: u64| Count { name: n.into(), count: k };
        let rows = merge_counts(&[c("Audio/Video", 10), c("Lights", 3)], &[c("av", 2), c("sensors", 1)], browse::same_category);
        assert_eq!(rows, vec![
            json!({ "name": "Audio/Video", "control4": 10, "openc4drivers": 2 }),
            json!({ "name": "Lights", "control4": 3, "openc4drivers": 0 }),
            json!({ "name": "sensors", "control4": 0, "openc4drivers": 1 }),
        ]);
    }

    #[test]
    fn a_job_is_labelled_by_its_filter() {
        let f = Filter { manufacturer: "Sony".into(), category: "Audio/Video".into(), ..Default::default() };
        assert_eq!(label(&f, None, 3182), "Sony, Audio/Video (3182 drivers)");
        assert_eq!(label(&Filter::default(), Some(Source::Openc4drivers), 1), "Open C4 Drivers (1 driver)");
    }
}
