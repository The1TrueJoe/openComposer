//! Moving a project to another controller, for an upgrade (an HC-800 to an EA-5 or a CORE) or a
//! replacement: `plan_migration` reads both sides and shows what will happen, `apply_migration`
//! does it as a few steps through the normal approvals.
//!
//! What it is: reads (the source project, the target controller, both controller models'
//! connections, tuners' channel lists) and ops. The person approves the whole move on one card;
//! the later steps are pre-approved batches, each with its own checks, restore point and
//! verification, and the move stops at the first one that fails.
//! What it is not: a mover of what lives in the controller rather than the project (the Zigbee
//! mesh, Z-Wave, licences, the account). The plan's checklist says what to do about those.
//! The planning itself is `c4_migrate`, which knows nothing about the app.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use c4_ops::Op;
use c4_project::catalog::Catalog;
use c4_migrate::{ChannelList, DriverState, DriverUpload, ModelDef, Outcome, Plan, StepKind, StepResult, TargetFacts};
use c4_project::{ItemKind, Project};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{self, BackupArgs};
use crate::approvals::{self, Status};
use crate::backups;
use c4_site::Site;
use crate::reports::doc::{Block, Report, Section, Table, fact};
use crate::state::{App, AppError, AppResult, Session};

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct MigrationArgs {
    /// The project to move: `live` (the active Director), `live:<director>` or `backup:<file>` (list_backups).
    pub source: String,
    /// The Director to move it to: a saved Director's id, name or host.
    pub target: String,
    /// The new controller's model as its driver file (control4_ea5.c4i, control4_core5.c4i…), when the
    /// target doesn't say (a Virtual Director has no model).
    #[serde(default)]
    pub target_model: Option<String>,
    /// That model's driver file on this computer, or a folder holding it, when the target can't hand it over.
    #[serde(default)]
    pub model_file: Option<String>,
    /// The new controller's SDDP identity (`c4:control4_ea5-<host>`, from discover_sddp) when it isn't
    /// found on the network by itself.
    #[serde(default)]
    pub target_usn: Option<String>,
    /// The project's controller device to move, when it has more than one (default: the primary).
    #[serde(default)]
    pub controller: Option<u32>,
    /// Port choices: old controller connection id → new connection id, or null to leave it on the old
    /// controller device. Without one, ports move port-for-port.
    #[serde(default)]
    pub ports: BTreeMap<u32, Option<u32>>,
    /// Copy tuners' channel lists (default yes; live sources only).
    #[serde(default = "yes")]
    pub channels: bool,
    /// apply_migration only: the target's name, typed, when it already has a project.
    #[serde(default)]
    pub confirm: Option<String>,
    /// apply_migration only: why, for the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

fn yes() -> bool {
    true
}

struct Source {
    label: String,
    xml: String,
    project: Project,
    version: String,
    controller: Option<u32>,
    address: Option<String>,
    catalog: Option<Arc<Catalog>>,
    session: Option<Arc<Session>>,
    backup: Option<std::path::PathBuf>,
}

struct Target {
    session: Arc<Session>,
    saved: Site,
    facts: TargetFacts,
    project: Project,
    catalog: Arc<Catalog>,
}

/// Everything both commands need: the plan and what applying it uses.
struct Gathered {
    plan: Plan,
    source: Source,
    target: Target,
    uploads: Vec<Op>,
    /// Where each model's connections were read from, for the person.
    models: Value,
}

async fn read_source(app: &Arc<App>, src: &str) -> AppResult<Source> {
    if let Some(file) = src.strip_prefix("backup:") {
        let path = backups::resolve(app, file)?;
        let (xml, project) = backups::read_project(&path)?;
        let version = c4_migrate::project_version(&xml).map(|v| format!("{}.{}.{}.{}", v.major, v.minor, v.patch, v.build)).unwrap_or_default();
        return Ok(Source { label: format!("backup {file}"), xml, project, version, controller: None, address: None, catalog: None, session: None, backup: Some(path) });
    }
    let Some(rest) = src.strip_prefix("live") else {
        return Err(AppError::Other("source must be live, live:<director> or backup:<file>".into()));
    };
    let which = Some(rest.trim_start_matches(':')).filter(|r| !r.is_empty());
    let s = app.session(which).await?;
    let saved = app.resolve_director(Some(&s.id))?;
    let snap = s.snapshot(true).await?;
    let catalog = s.catalog(false).await?;
    let (host, port) = c4_soap::soap::split_addr(&saved.host, 0);
    let address = (port == 0 && host.parse::<std::net::Ipv4Addr>().is_ok()).then_some(host);
    let info = &s.director.info;
    Ok(Source {
        label: format!("live {} ({})", saved.name, saved.host),
        xml: snap.xml.clone(),
        project: snap.project.clone(),
        version: info.version.clone(),
        controller: (info.device_id != 0).then_some(info.device_id),
        address,
        catalog: Some(catalog),
        session: Some(s.clone()),
        backup: None,
    })
}

/// "control4_ea5.c4i" from an SDDP type `c4:control4_ea5`.
fn model_from_type(device_type: &str) -> Option<String> {
    let t = device_type.strip_prefix("c4:")?.split(':').next()?;
    t.starts_with("control4_").then(|| format!("{t}.c4i"))
}

async fn read_target(app: &Arc<App>, a: &MigrationArgs) -> AppResult<Target> {
    let saved = app.resolve_director(Some(&a.target))?;
    let s = app.session(Some(&saved.id)).await?;
    let snap = s.snapshot(true).await?;
    let catalog = s.catalog(false).await?;
    let info = s.director.info.clone();
    let p = &snap.project;
    let own = info.device_id;
    let mut family = vec![];
    if own != 0 {
        family.push(own);
        family.extend(p.items.get(&own).map(|i| i.children.clone()).unwrap_or_default());
    }
    let devices = p.items.values().filter(|i| i.kind == ItemKind::Device && !family.contains(&i.id)).count();
    let mut model = if own != 0 { p.items.get(&own).and_then(|i| i.driver.clone()) } else { None };
    let (mut usn, mut search_type) = p
        .network_bindings
        .iter()
        .find(|n| own != 0 && n.device == own && !n.uuid.is_empty())
        .map(|n| (n.uuid.clone(), n.search_type.clone()))
        .unwrap_or_default();
    if let Some(u) = a.target_usn.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        usn = u.to_string();
        search_type.clear();
    }
    if model.is_none() {
        model = a.target_model.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(String::from);
    }
    let (host, port) = c4_soap::soap::split_addr(&saved.host, 0);
    // Still missing the model or the identity: ask the network, when the target is on this LAN.
    if (model.is_none() || usn.is_empty()) && port == 0 {
        let addrs: Vec<String> = match tokio::net::lookup_host((host.as_str(), 0)).await {
            Ok(it) => it.map(|sa| sa.ip().to_string()).collect(),
            Err(_) => vec![],
        };
        if let Ok(found) = c4_director::discovery::discover("*", Duration::from_secs(3)).await {
            if let Some(d) = found.iter().find(|d| d.is_controller() && addrs.contains(&d.address)) {
                if usn.is_empty() {
                    usn = c4_migrate::controller_usn(&d.device_type, &d.host);
                    search_type = d.device_type.clone();
                }
                if model.is_none() {
                    model = model_from_type(&d.device_type);
                }
            }
        }
    }
    if search_type.is_empty() {
        search_type = usn.split_once('-').map(|(t, _)| t.to_string()).unwrap_or_default();
    }
    let address = if port == 0 { host } else { saved.host.clone() };
    let facts = TargetFacts { name: saved.name.clone(), address, version: info.version.clone(), model, usn, search_type, project: p.name.clone(), devices };
    Ok(Target { session: s.clone(), saved, facts, project: p.clone(), catalog })
}

/// A driver file named `driver` at `path`, or inside the folder `path` (as a package keeps it).
fn model_from_path(driver: &str, path: &str) -> Option<ModelDef> {
    let p = Path::new(path);
    let file = if p.is_dir() {
        [p.join(driver), p.join("Drivers").join("Virtual").join(driver)].into_iter().find(|f| f.is_file())?
    } else {
        p.to_path_buf()
    };
    ModelDef::from_driver_file(driver, &std::fs::read(file).ok()?)
}

/// A controller model's connections: from a device already running it, the driver library, the
/// target's web API, or a file the person points at. `None` when none of them has it.
async fn model_def(app: &Arc<App>, driver: &str, known: &[(&Project, &Catalog)], target: &Session, file: Option<&str>) -> Option<(ModelDef, String)> {
    if let Some(f) = file.map(str::trim).filter(|f| !f.is_empty())
        && let Some(m) = model_from_path(driver, f)
    {
        return Some((m, format!("the file {f}")));
    }
    for (p, cat) in known {
        let running = p.items.values().filter(|i| i.kind == ItemKind::Device && i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(driver)));
        for i in running {
            if let Some(info) = cat.devices.get(&i.id).filter(|d| !d.connections.is_empty()) {
                return Some((ModelDef::from_info(driver, info), format!("“{}” in the project", p.name_of(i.id))));
            }
        }
    }
    if let Some((bytes, _)) = crate::library::find(app, driver)
        && let Some(m) = ModelDef::from_driver_file(driver, &bytes)
    {
        return Some((m, "My Drivers".into()));
    }
    if let Ok(b) = app.broker(target).await
        && let Ok(Some(bytes)) = b.download_driver(driver).await
        && let Some(m) = ModelDef::from_driver_file(driver, &bytes)
    {
        return Some((m, "the new controller".into()));
    }
    None
}

/// Device drivers that don't come with the OS: what the target needs before the project loads.
fn custom_drivers(p: &Project, skip: &[&str]) -> BTreeMap<String, usize> {
    let mut files = p.driver_counts(|i| i.kind == ItemKind::Device);
    // Control4's own device drivers (controllers, remotes, its amplifiers) ship with the OS.
    files.retain(|d, _| {
        !c4_project::c4p::is_builtin_driver(d) && !d.to_ascii_lowercase().starts_with("control4_")
            && !skip.iter().any(|s| s.eq_ignore_ascii_case(d))
    });
    files
}

/// Which custom drivers the target has, and copies of the ones it lacks. The error is why the
/// target couldn't be asked.
async fn driver_plan(app: &Arc<App>, src: &Source, target: &Target) -> (Vec<DriverUpload>, Vec<Op>, Option<String>) {
    let skip: Vec<&str> = target.facts.model.iter().map(String::as_str).collect();
    let mut wanted = custom_drivers(&src.project, &skip);
    if wanted.is_empty() {
        return (vec![], vec![], None);
    }
    let broker = match app.broker(&target.session).await {
        Ok(b) => b,
        Err(e) => return (vec![], vec![], Some(e.to_string())),
    };
    let src_broker = match &src.session {
        Some(s) => app.broker(s).await.ok(),
        None => None,
    };
    let mut backup = src.backup.as_ref().and_then(|p| std::fs::File::open(p).ok()).and_then(|f| c4_project::c4p::Backup::open(f).ok());
    if backups::resolve_driver_case(&mut wanted, backup.as_ref(), src_broker.as_deref()).await.is_err() {
        // The per-file checks below still work without an inventory.
        tracing::warn!("Couldn't list the source driver files. Checking each spelling in the project.");
    }
    let (mut list, mut uploads) = (Vec::new(), Vec::new());
    for (filename, devices) in wanted {
        match broker.driver_info(&filename).await {
            Ok(Some(_)) => {
                list.push(DriverUpload { filename, devices, state: DriverState::OnTarget, from: None });
                continue;
            }
            Ok(None) => {}
            Err(e) => return (vec![], vec![], Some(e.to_string())),
        }
        let mut found: Option<(Vec<u8>, String)> = None;
        if let Some(b) = backup.as_mut()
            && let Ok(bytes) = b.read(&format!("drivers/{filename}"))
        {
            found = Some((bytes, "the backup".into()));
        }
        if found.is_none()
            && let Some(b) = &src_broker
            && let Ok(Some(bytes)) = b.download_driver(&filename).await
        {
            found = Some((bytes, "the old controller".into()));
        }
        if found.is_none()
            && let Some((bytes, _)) = crate::library::find(app, &filename)
        {
            found = Some((bytes, "My Drivers".into()));
        }
        match found {
            Some((bytes, from)) => {
                uploads.push(Op::InstallDriver { filename: filename.clone(), source: from.clone(), bytes });
                list.push(DriverUpload { filename, devices, state: DriverState::Upload, from: Some(from) });
            }
            None => list.push(DriverUpload { filename, devices, state: DriverState::Missing, from: None }),
        }
    }
    (list, uploads, None)
}

/// Every tuner's stations and channels, read with both of the call's parameters.
async fn read_channels(s: &Session, p: &Project, cat: &Catalog) -> (Vec<ChannelList>, Option<String>) {
    let mut out = Vec::new();
    let mut failed = Vec::new();
    for device in c4_migrate::tuners(p, cat) {
        match tokio::time::timeout(Duration::from_secs(30), s.director.channels(device)).await {
            Ok(Ok(channels)) if !channels.is_empty() => out.push(ChannelList { device, name: p.name_of(device), channels }),
            Ok(Ok(_)) => {}
            Ok(Err(e)) => failed.push(format!("{} ({e})", p.name_of(device))),
            Err(_) => failed.push(format!("{} (no answer)", p.name_of(device))),
        }
    }
    let note = (!failed.is_empty()).then(|| format!("These channel lists couldn't be read: {}.", failed.join(", ")));
    (out, note)
}

async fn gather(app: &Arc<App>, a: &MigrationArgs) -> AppResult<Gathered> {
    let source = read_source(app, a.source.trim()).await?;
    let target = read_target(app, a).await?;
    if source.session.as_ref().is_some_and(|s| s.id == target.session.id) {
        return Err(AppError::Other("the project is already on that Director; pick the controller it moves to".into()));
    }
    let p = &source.project;
    let old = c4_migrate::primary_controller(p, a.controller.or(source.controller));
    let old_driver = old.and_then(|o| p.items.get(&o)).and_then(|i| i.driver.clone());

    let mut known: Vec<(&Project, &Catalog)> = vec![(&target.project, target.catalog.as_ref())];
    if let Some(c) = &source.catalog {
        known.insert(0, (p, c.as_ref()));
    }
    let new_model = match &target.facts.model {
        Some(m) => model_def(app, m, &known, &target.session, a.model_file.as_deref()).await,
        None => None,
    };
    let (mut old_model, mut old_inferred) = (None, false);
    let mut old_from = None;
    if let (Some(o), Some(d)) = (old, &old_driver) {
        if let Some((m, from)) = model_def(app, d, &known, &target.session, None).await {
            old_model = Some(m);
            old_from = Some(from);
        } else {
            old_model = Some(c4_migrate::model_from_wiring(p, o, d, new_model.as_ref().map(|x| &x.0)));
            old_inferred = true;
            old_from = Some("its wiring".to_string());
        }
    }

    let (drivers, uploads, drivers_unchecked) = driver_plan(app, &source, &target).await;
    let (channels, channels_note) = match (&source.session, &source.catalog) {
        _ if !a.channels => (vec![], Some("Channel lists aren't copied (turned off for this move).".to_string())),
        (Some(s), Some(cat)) => read_channels(s, p, cat).await,
        _ => (vec![], Some("A backup doesn't hold the channel lists in a form openComposer reads: move from the live controller to copy them, or enter them again.".to_string())),
    };
    let input = c4_migrate::Input {
        source: Some(p),
        source_label: source.label.clone(),
        source_version: source.version.clone(),
        source_controller: old,
        source_address: source.address.clone(),
        target: target.facts.clone(),
        old_model,
        new_model: new_model.as_ref().map(|x| x.0.clone()),
        ports: a.ports.clone(),
        drivers,
        drivers_unchecked,
        old_model_inferred: old_inferred,
        channels,
        channels_note,
    };
    let plan = c4_migrate::plan(&input);
    let models = json!({ "old": old_from, "new": new_model.as_ref().map(|x| x.1.clone()) });
    Ok(Gathered { plan, source, target, uploads, models })
}

/// The `plan_migration` tool: what moving the project would do, with nothing written.
pub async fn plan_migration(app: &Arc<App>, a: MigrationArgs) -> AppResult<Value> {
    let g = gather(app, &a).await?;
    let report = report(app, &g.plan, None);
    Ok(json!({ "plan": g.plan, "models_from": g.models, "summary": report.to_markdown() }))
}

/// Progress of one move, sent to the window as `migration` events.
struct Run<'a> {
    app: &'a Arc<App>,
    director: String,
    outcome: Outcome,
}

impl Run<'_> {
    fn emit(&self) {
        self.app.emit("migration", json!({ "director": self.director, "outcome": self.outcome }));
    }
    fn set(&mut self, kind: StepKind, status: &str, detail: impl Into<String>) {
        if let Some(s) = self.outcome.steps.iter_mut().find(|s| s.kind == kind) {
            s.status = status.into();
            s.detail = detail.into();
        }
        self.emit();
    }
    fn has(&self, kind: StepKind) -> bool {
        self.outcome.steps.iter().any(|s| s.kind == kind)
    }
    /// Stop here: what didn't run is marked skipped.
    fn stop(&mut self, kind: StepKind, why: String) {
        self.set(kind, "failed", why);
        for s in self.outcome.steps.iter_mut().filter(|s| s.status == "pending") {
            s.status = "skipped".into();
        }
        self.emit();
    }
}

/// What an approval ended as, in words, when it didn't apply.
fn not_applied(a: &approvals::Approval) -> Option<String> {
    match a.status {
        Status::Applied => None,
        Status::Denied => Some(match &a.note {
            Some(n) => format!("declined: {n}"),
            None => "declined".into(),
        }),
        Status::Expired => Some("the approval expired".into()),
        _ => Some(a.error.clone().unwrap_or_else(|| "it didn't apply".into())),
    }
}

/// The `apply_migration` tool: back up the target, then load, swap, rebind, copy and refresh.
pub async fn apply_migration(app: &Arc<App>, a: MigrationArgs, source: &str) -> AppResult<Value> {
    let g = gather(app, &a).await?;
    let plan = g.plan.clone();
    if let Some(why) = &plan.refused {
        return Err(AppError::Other(why.clone()));
    }
    if let Some(name) = &plan.confirm_name
        && a.confirm.as_deref().map(str::trim) != Some(name.as_str())
    {
        return Err(AppError::Other(format!(
            "{name} already has a project ({} devices). Type its name, “{name}”, as confirm to replace it; it's backed up first.",
            plan.target.devices
        )));
    }
    let target = g.target.saved.id.clone();
    app.ensure_writable(&g.target.saved)?;
    let steps = plan.steps.iter().map(|s| StepResult { kind: s.kind, title: s.title.clone(), status: "pending".into(), detail: String::new() }).collect();
    let mut run = Run { app, director: target.clone(), outcome: Outcome { steps, ..Default::default() } };
    run.emit();
    let finish = |run: &Run, plan: &Plan| -> Value {
        let report = report(app, plan, Some(&run.outcome));
        json!({
            "outcome": run.outcome,
            "plan": plan,
            "report": report,
            "summary": report.to_markdown(),
            "undo": run.outcome.target_backup.as_ref().map(|b| json!({ "backup": b, "director": target })),
        })
    };

    // Past the backup, an error marks the running step failed rather than losing the undo.
    if let Err(e) = run_steps(app, &a, &g, &plan, &target, &mut run, source).await {
        let at = run.outcome.steps.iter().find(|s| s.status == "running").or_else(|| run.outcome.steps.iter().find(|s| s.status == "pending")).map(|s| s.kind);
        match at {
            Some(k) => run.stop(k, e.to_string()),
            None => return Err(e),
        }
    }
    run.outcome.finished = run.outcome.steps.iter().all(|s| s.status == "done" || s.kind == StepKind::Refresh);
    run.emit();
    Ok(finish(&run, &plan))
}

/// Wiring onto a connection the new controller repeats on its proxy goes to the proxy, which
/// owns it (the binding check refuses the device's copy).
fn onto_owners(ops: Vec<Op>, p: &Project, cat: &Catalog) -> Vec<Op> {
    let owner = |dev: u32, binding: u32, class: &str| -> u32 {
        cat.devices
            .get(&dev)
            .and_then(|d| d.connections.iter().find(|c| c.id == binding))
            .and_then(|c| crate::views::proxy_connection_owner(p, cat, dev, c, class))
            .unwrap_or(dev)
    };
    let mut out: Vec<Op> = Vec::new();
    for op in ops {
        let op = match op {
            Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, class, consumer_name } => Op::AddConnection {
                consumer_device: owner(consumer_device, consumer_binding, &class),
                consumer_binding,
                provider_device: owner(provider_device, provider_binding, &class),
                provider_binding,
                class,
                consumer_name,
            },
            other => other,
        };
        if !out.contains(&op) {
            out.push(op);
        }
    }
    out
}

/// The move's steps, in order; a step that doesn't apply stops the run and returns `Ok`.
async fn run_steps(app: &Arc<App>, a: &MigrationArgs, g: &Gathered, plan: &Plan, target: &str, run: &mut Run<'_>, source: &str) -> AppResult<()> {
    // 1. A full backup of the target, whatever is on it: "Undo the move" loads it.
    run.set(StepKind::Backup, "running", "");
    match actions::backup_now(app, BackupArgs { director: Some(target.to_string()), zwave_memory: false }, source).await {
        Ok(v) => {
            let file = v["file"].as_str().unwrap_or_default().to_string();
            run.outcome.target_backup = Some(file.clone());
            run.set(StepKind::Backup, "done", file);
        }
        Err(e) => {
            run.stop(StepKind::Backup, format!("nothing was changed: {e}"));
            return Ok(());
        }
    }

    // 2. The one approval: driver files, Clear Project, Load Project.
    let mut ops = g.uploads.clone();
    ops.push(Op::ClearProject);
    ops.push(Op::LoadProject { label: format!("“{}” from {}", g.source.project.name, g.source.label), xml: g.source.xml.clone() });
    let room = plan.controller.as_ref().map(|c| g.source.project.name_of(c.room)).unwrap_or_default();
    let after: Vec<String> = c4_migrate::follow_ups(plan, &room).into_iter().map(|l| format!("• {l}")).collect();
    let reason = format!(
        "Move “{}” from {} to {}. {} was backed up first ({}).{}\nThis card covers the whole move: the changes below, then these steps, which run after it without cards of their own:\n{}",
        g.source.project.name,
        g.source.label,
        plan.target.name,
        plan.target.name,
        run.outcome.target_backup.clone().unwrap_or_default(),
        a.reason.as_deref().map(|r| format!(" {r}")).unwrap_or_default(),
        after.join("\n")
    );
    let load_kind = if run.has(StepKind::Upload) { StepKind::Upload } else { StepKind::Load };
    run.set(load_kind, "running", "");
    let r = approvals::propose_reviewed(app, Some(target), ops, Some(reason), source).await?;
    if let Some(why) = not_applied(&r) {
        run.stop(load_kind, why);
        return Ok(());
    }
    // Every later step names this card: it listed them, and they run only because it was approved.
    let parent = r.id.clone();
    if run.has(StepKind::Upload) {
        run.set(StepKind::Upload, "done", format!("{} file{}", g.uploads.len(), if g.uploads.len() == 1 { "" } else { "s" }));
    }
    let s = app.session(Some(target)).await?;
    let loaded = s.snapshot(true).await?;
    run.outcome.lost_items = c4_migrate::lost_items(&g.source.project, &loaded.project);
    run.outcome.lost_connections = c4_migrate::lost_connections(&g.source.project, &loaded.project);
    let lost = run.outcome.lost_connections.len();
    run.set(StepKind::Load, "done", if lost == 0 { "every connection kept".to_string() } else { format!("{lost} connection{} didn't survive the load; listed below", if lost == 1 { "" } else { "s" }) });

    // 3. The controller: a device for the new model, then the wiring and identity onto it.
    let old = c4_migrate::primary_controller(&loaded.project, plan.controller.as_ref().map(|c| c.device).or(g.source.controller));
    if let Some(c) = &plan.controller {
        run.set(StepKind::AddController, "running", "");
        let add = Op::AddDevice { room: c.room, name: c.to_name.clone(), driver: c.to_driver.clone() };
        let r = approvals::propose_preapproved(app, Some(target), &parent, vec![add], Some(format!("Project move: add the {} controller device", c.to_model)), source).await?;
        if let Some(why) = not_applied(&r) {
            run.stop(StepKind::AddController, why);
            return Ok(());
        }
        let Some(new) = r.applied.iter().flat_map(|x| x.created.iter().copied()).next() else {
            run.stop(StepKind::AddController, "Director didn't say which device it added".into());
            return Ok(());
        };
        run.set(StepKind::AddController, "done", format!("#{new}"));

        run.set(StepKind::Rewire, "running", "");
        let snap = s.snapshot(true).await?;
        let cat = s.catalog(true).await?;
        match c4_migrate::swap_ops(&snap.project, &cat, c.device, new, &a.ports, &plan.target) {
            Ok((ops, sp)) => {
                let ops = onto_owners(ops, &snap.project, &cat);
                let left = c4_ops::swap::left_behind(&sp).count();
                let r = approvals::propose_preapproved(app, Some(target), &parent, ops, Some(format!("Project move: move the wiring and identity onto the {}", c.to_model)), source).await?;
                if let Some(why) = not_applied(&r) {
                    run.stop(StepKind::Rewire, why);
                    return Ok(());
                }
                let detail = if left == 0 { String::new() } else { format!("{left} left on the old controller to reassign") };
                run.set(StepKind::Rewire, "done", detail);
            }
            Err(e) => {
                run.stop(StepKind::Rewire, e);
                return Ok(());
            }
        }
    } else if run.has(StepKind::Identity)
        && let Some(old) = old
    {
        run.set(StepKind::Identity, "running", "");
        let ops = c4_migrate::identity_ops(&loaded.project, old, old, None, &plan.target);
        if !ops.is_empty() {
            let r = approvals::propose_preapproved(app, Some(target), &parent, ops, Some("Project move: identify the new controller".into()), source).await?;
            if let Some(why) = not_applied(&r) {
                run.stop(StepKind::Identity, why);
                return Ok(());
            }
        }
        run.set(StepKind::Identity, "done", "");
    }

    // 4. Settings that held the old controller's address.
    if run.has(StepKind::Addresses) {
        run.set(StepKind::Addresses, "running", "");
        let r = approvals::propose_preapproved(app, Some(target), &parent, c4_migrate::address_ops(plan), Some("Project move: point settings at the new controller".into()), source).await?;
        if let Some(why) = not_applied(&r) {
            run.stop(StepKind::Addresses, why);
            return Ok(());
        }
        run.set(StepKind::Addresses, "done", "");
    }

    // 5. Channel lists, onto the same tuners (the load keeps item ids).
    if run.has(StepKind::Channels) {
        run.set(StepKind::Channels, "running", "");
        let now = s.snapshot(true).await?;
        let mut ops: Vec<Op> = Vec::new();
        for list in plan.channels.iter().filter(|c| now.project.items.contains_key(&c.device)) {
            // What the tuner already has stays as it is: Director refuses a second copy.
            let have = s.director.channels(list.device).await.unwrap_or_default();
            for c in &list.channels {
                let change = c4_media::ChannelChange::Add { kind: c.kind, channel: c4_media::ChannelSpec::of(c), id: None };
                if change.validate().is_ok() && change.check_against(&have).is_ok() {
                    ops.push(Op::MediaChannel { device: list.device, change });
                }
            }
        }
        let n = ops.len();
        if !ops.is_empty() {
            let r = approvals::propose_preapproved(app, Some(target), &parent, ops, Some("Project move: copy the channel lists".into()), source).await?;
            if let Some(why) = not_applied(&r) {
                run.stop(StepKind::Channels, why);
                return Ok(());
            }
        }
        run.set(StepKind::Channels, "done", format!("{n} channel{}", if n == 1 { "" } else { "s" }));
    }

    // 6. Navigators load the new project. Not fatal: it can be done again from Navigators.
    run.set(StepKind::Refresh, "running", "");
    let r = approvals::propose_preapproved(app, Some(target), &parent, vec![Op::RefreshNavigators], Some("Project move: refresh every navigator".into()), source).await?;
    match not_applied(&r) {
        None => run.set(StepKind::Refresh, "done", ""),
        Some(why) => run.set(StepKind::Refresh, "failed", format!("{why}; refresh them from Navigators")),
    }
    Ok(())
}

/// The move as a printable report, in the Reports tab's document style: the plan before it runs,
/// the plan and what happened after.
pub fn report(app: &App, plan: &Plan, outcome: Option<&Outcome>) -> Report {
    let mut facts = vec![
        fact("From", format!("{} (OS {})", plan.source_label, plan.os.from)),
        fact("To", format!("{} at {} (OS {})", plan.target.name, plan.target.address, plan.os.to)),
    ];
    if let Some(c) = &plan.controller {
        facts.push(fact("Controller", format!("{} becomes {}", c.from_model, c.to_model)));
    }
    if let Some(b) = outcome.and_then(|o| o.target_backup.as_ref()) {
        facts.push(fact("Backup taken first", b));
    }
    let mut sections = Vec::new();
    if let Some(o) = outcome {
        let mut t = Table::new("steps", "Steps", &["Step", "Result", "Detail"]).widths(&[4, 1, 4]);
        for s in &o.steps {
            t.push(vec![s.title.clone(), s.status.clone(), s.detail.clone()]);
        }
        sections.push(Section::new("What was done").block(Block::Table(t)));
    } else {
        let mut t = Table::new("steps", "Steps", &["Step"]);
        for s in &plan.steps {
            t.push(vec![s.title.clone()]);
        }
        sections.push(Section::new("What will be done").intro("Nothing is written until the move is approved.").block(Block::Table(t)));
    }
    if !plan.os.notes.is_empty() {
        let mut t = Table::new("os", "OS versions", &["Note"]);
        for n in &plan.os.notes {
            t.push(vec![n.clone()]);
        }
        sections.push(Section::new("OS versions").block(Block::Table(t)));
    }
    if !plan.ports.is_empty() {
        let mut t = Table::new("ports", "Ports", &["Kind", "Old port", "New port", "Wired to"]).widths(&[1, 2, 3, 4]);
        for m in &plan.ports {
            let to = match (&m.to_name, m.status) {
                (Some(n), c4_migrate::PortStatus::Check) => format!("{n} (check)"),
                (Some(n), _) => n.clone(),
                (None, _) => match &m.suggestion {
                    Some(s) => format!("Reassign (suggested: {})", s.name),
                    None => "Reassign".into(),
                },
            };
            t.push(vec![m.kind.clone(), m.from_name.clone(), to, m.links.join(", ")]);
        }
        sections.push(Section::new("Ports").intro("Connections on the old controller and where they go on the new one.").block(Block::Table(t)));
    }
    if !plan.rebinds.is_empty() {
        let mut t = Table::new("rebinds", "Identities and addresses", &["Device", "What", "From", "To", "Done by the move"]);
        for r in &plan.rebinds {
            t.push(vec![r.name.clone(), r.what.clone(), r.from.clone(), r.to.clone(), if r.automatic { "Yes".into() } else { "No".into() }]);
        }
        sections.push(Section::new("Identities and addresses").block(Block::Table(t)));
    }
    let drivers: Vec<&DriverUpload> = plan.drivers.iter().filter(|d| d.state != DriverState::OnTarget).collect();
    if !drivers.is_empty() {
        let mut t = Table::new("drivers", "Custom drivers", &["Driver file", "Devices", "Status"]);
        for d in drivers {
            let st = match d.state {
                DriverState::Upload => format!("Uploaded from {}", d.from.as_deref().unwrap_or("a copy")),
                DriverState::Missing => "No copy found".into(),
                DriverState::OnTarget => "Already there".into(),
            };
            t.push(vec![d.filename.clone(), d.devices.to_string(), st]);
        }
        sections.push(Section::new("Custom drivers").block(Block::Table(t)));
    }
    if !plan.channels.is_empty() {
        let mut t = Table::new("channels", "Channel lists", &["Tuner", "Channels"]);
        for c in &plan.channels {
            t.push(vec![c.name.clone(), c.channels.len().to_string()]);
        }
        sections.push(Section::new("Channel lists").block(Block::Table(t)));
    }
    if let Some(o) = outcome
        && (!o.lost_items.is_empty() || !o.lost_connections.is_empty())
    {
        let mut t = Table::new("lost", "Didn't survive the load", &["What", ""]).widths(&[1, 6]);
        for i in &o.lost_items {
            t.push(vec!["Item".into(), i.clone()]);
        }
        for c in &o.lost_connections {
            t.push(vec!["Connection".into(), c.clone()]);
        }
        sections.push(
            Section::new("Didn't survive the load")
                .intro("The new controller's Director dropped these as it loaded the project: a driver it lacks or no longer allows, or a part of the old OS it doesn't have.")
                .block(Block::Table(t)),
        );
    }
    let mut t = Table::new("checklist", "Still to do", &["", "What", "To do"]).widths(&[2, 4, 4]);
    for c in &plan.checklist {
        let title = if c.untested { format!("{} (untested in openComposer)", c.title) } else { c.title.clone() };
        t.push(vec![title, c.detail.clone(), c.todo.clone()]);
    }
    sections.push(Section::new("Still to do").intro("What a project move can't do by itself.").block(Block::Table(t)));
    let mut notes = plan.warnings.clone();
    if let Some(why) = &plan.refused {
        notes.insert(0, why.clone());
    }
    Report {
        kind: "migration".into(),
        title: "Project move".into(),
        subject: plan.source_project.clone(),
        generated: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        branding: crate::reports::branding(app),
        facts,
        sections,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_from_an_sddp_type() {
        assert_eq!(model_from_type("c4:control4_ea5").as_deref(), Some("control4_ea5.c4i"));
        assert_eq!(model_from_type("c4:control4_core5:C4-CORE5").as_deref(), Some("control4_core5.c4i"));
        assert_eq!(model_from_type("c4:television:sony"), None);
    }

    #[test]
    fn a_move_counts_only_devices_and_skips_each_spelling_of_the_controller() {
        let p = Project::parse(r#"<currentstate><systemitems>
            <item><id>1</id><type>6</type><c4i>Edited.c4z</c4i></item>
            <item><id>2</id><type>6</type><c4i>EDITED.c4z</c4i></item>
            <item><id>3</id><type>7</type><c4i>edited.c4z</c4i></item>
        </systemitems></currentstate>"#).unwrap();
        assert_eq!(custom_drivers(&p, &[]), BTreeMap::from([("Edited.c4z".into(), 1), ("EDITED.c4z".into(), 1)]));
        assert!(custom_drivers(&p, &["edited.C4Z"]).is_empty());
    }

    #[test]
    fn custom_drivers_leave_out_what_the_os_has() {
        let xml = include_str!("../../c4-project/tests/fixtures/sample-project.xml");
        let p = Project::parse(xml).unwrap();
        let all = custom_drivers(&p, &[]);
        assert!(all.keys().all(|d| !d.to_ascii_lowercase().starts_with("control4_")));
        assert!(all.keys().all(|d| !c4_project::c4p::is_builtin_driver(d)));
        if let Some(first) = all.keys().next().cloned() {
            assert!(!custom_drivers(&p, &[first.as_str()]).contains_key(&first));
        }
    }
}
