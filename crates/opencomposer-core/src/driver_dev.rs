//! Driver development: driver projects on this computer, building them, pushing them to a
//! controller, rebuilding on save, the test bench and saved tests, and working on an Open C4
//! Drivers driver (fork, fix, pull request).
//!
//! New projects come only from Finite Labs' template, run with the user's own `copier`; they
//! build with their own `make package`. A folder with no build of its own (a registry driver
//! that ships plain source) is packed by `c4-driver-pack`. Pushing to a controller is the
//! existing InstallDriver / UpdateDriver ops, so every push is an approval on an Approve
//! controller. Nothing here posts anything on the user's behalf: a pull request is prepared
//! here and opened by the user in their browser.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use c4_driver_dev::tests::{self as dtests, Bench};
use c4_driver_dev::{Cmd, build, git, template, tools::Tools};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::actions::{self, CommandArgs, InstallDriverArgs, UpdateDriverArgs};
use crate::config::{DriverProject, RegistryLink};
use crate::state::{App, AppError, AppResult, Session};

fn other(e: impl std::fmt::Display) -> AppError {
    AppError::Other(e.to_string())
}

// ---- projects ------------------------------------------------------------------------------

fn key(path: &str) -> String {
    // absolute, not canonicalize: no \\?\ prefix on Windows, which make and copier don't take.
    let p = PathBuf::from(path.trim());
    std::path::absolute(&p).unwrap_or(p).display().to_string()
}

/// A project by path or name.
fn project(app: &App, which: &str) -> AppResult<DriverProject> {
    let want = which.trim();
    let list = app.config().driver_projects;
    let k = key(want);
    list.iter()
        .find(|p| key(&p.path) == k || p.path == want)
        .or_else(|| list.iter().find(|p| p.name.eq_ignore_ascii_case(want)))
        .cloned()
        .ok_or_else(|| AppError::Other(format!("{want} isn't one of your driver projects; add its folder first (add_driver_project)")))
}

fn upsert(app: &App, p: DriverProject) -> AppResult<()> {
    let k = key(&p.path);
    app.update_config(
        |c| match c.driver_projects.iter_mut().find(|x| key(&x.path) == k) {
            Some(x) => *x = p,
            None => c.driver_projects.push(p),
        },
    )
    .map_err(other)?;
    Ok(())
}

fn tools() -> Tools {
    Tools::detect(crate::proc::which)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectArg {
    /// The project's folder (absolute path) or its name, as driver_projects lists it.
    pub project: String,
}

/// The projects, each with how it builds, its last build, whether watch mode is on, its saved
/// tests, and (when the Director is connected) the devices running its driver.
pub async fn driver_projects(app: &Arc<App>, a: actions::DirectorArg) -> AppResult<Value> {
    // Connects on demand (the server has no session until asked); a controller that doesn't
    // answer soon only leaves the devices out.
    let session = match app.resolve_director(a.director.as_deref()) {
        Ok(d) => tokio::time::timeout(Duration::from_secs(8), app.session(Some(&d.id)))
            .await
            .ok()
            .and_then(Result::ok),
        Err(_) => None,
    };
    let snap = match &session {
        Some(s) => s.snapshot(false).await.ok(),
        None => None,
    };
    let mut out = Vec::new();
    for p in app.config().driver_projects {
        let dir = PathBuf::from(&p.path);
        let last = last_build(&p.path);
        let filename = p
            .filename
            .clone()
            .or_else(|| last.as_ref().and_then(|b| b.filename.clone()));
        let devices: Option<Vec<Value>> = snap.as_ref().map(|s| match &filename {
            Some(f) => devices_running(&s.project, f)
                .into_iter()
                .map(|(id, name)| json!({ "id": id, "name": name }))
                .collect(),
            None => vec![],
        });
        let tests = dtests::load(&dir).map(|t| t.tests.len()).ok();
        out.push(json!({
            "path": p.path,
            "name": if p.name.is_empty() { dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { p.name.clone() },
            "exists": dir.is_dir(),
            "build": build::plan(&dir, p.build_command.as_deref()),
            "build_command": p.build_command,
            "filename": filename,
            "registry": p.registry,
            "last_build": last,
            "watching": watching(&p.path),
            "tests": tests,
            "devices": devices,
        }));
    }
    Ok(json!({ "projects": out, "connected": session.is_some() }))
}

/// Protocol devices and project agents need the running driver reloaded on the next push.
fn devices_running(p: &c4_project::Project, filename: &str) -> Vec<(u32, String)> {
    let mut v: Vec<(u32, String)> = p
        .devices_running(filename)
        .filter(|it| matches!(it.kind, c4_project::ItemKind::Device | c4_project::ItemKind::Agent))
        .map(|it| (it.id, p.name_of(it.id)))
        .collect();
    v.sort();
    v
}

/// Director matches project entries without case, but the file store uses
/// the exact package name. The build path remains the upload source.
fn push_target(p: &c4_project::Project, filename: String) -> (String, Vec<(u32, String)>) {
    let devices = devices_running(p, &filename);
    let running = match devices.as_slice() {
        [(id, _)] => p.item(*id).filter(|it| it.kind == c4_project::ItemKind::Agent).and_then(|it| it.driver.clone()),
        _ => None,
    };
    (running.unwrap_or(filename), devices)
}

/// What's needed to develop drivers on this computer: the tools found and where to get the
/// missing ones, and the template's credit and licence.
pub fn driver_dev_tools() -> Value {
    let t = tools();
    json!({
        "tools": t,
        "copier": t.copier(),
        "template": {
            "name": template::TEMPLATE_NAME,
            "url": template::TEMPLATE_URL,
            "author": template::AUTHOR,
            "author_url": template::AUTHOR_URL,
            "license": template::LICENSE,
            "license_url": template::LICENSE_URL,
            "license_note": template::LICENSE_NOTE,
            "build_note": template::BUILD_NOTE,
        },
        "sdk_docs": "https://snap-one.github.io/docs-driverworks/",
        "packager_note": "Folders with no build of their own are packed by openComposer as a plain, unencrypted .c4z. Encrypted drivers are out of scope.",
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewDriverArgs {
    /// Folder to make the project in (absolute path); the project gets its own folder inside,
    /// named after project_name.
    pub folder: String,
    #[serde(flatten)]
    pub answers: template::Answers,
    /// Run copier even if the command can't be shown to the user first. Default false: the
    /// answer is the command, for the user to confirm, unless `run` is true.
    #[serde(default)]
    pub run: bool,
}

/// A new driver project from Finite Labs' template, made by the user's own copier. Without
/// `run`, only says what it would run.
pub async fn new_driver_project(app: &Arc<App>, a: NewDriverArgs) -> AppResult<Value> {
    if let Some(why) = a.answers.problem() {
        return Err(AppError::Other(why));
    }
    let parent = PathBuf::from(a.folder.trim());
    if !parent.is_absolute() {
        return Err(AppError::Other("folder needs an absolute path".into()));
    }
    let dest = parent.join(a.answers.project_name.trim());
    if dest.exists()
        && std::fs::read_dir(&dest)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return Err(AppError::Other(format!(
            "{} already exists and isn't empty; pick another folder or name",
            dest.display()
        )));
    }
    let t = tools();
    let Some(copier) = t.copier() else {
        return Ok(json!({
            "status": "needs_copier",
            "message": "copier isn't on this computer. Install uv (uvx then runs copier) or pipx install copier, then try again.",
            "install": [t.uvx, t.pipx, t.copier],
        }));
    };
    let cmd = template::copier_command(&copier, &a.answers, &dest);
    let notes = json!({ "license": template::LICENSE, "license_note": template::LICENSE_NOTE, "credit": template::AUTHOR, "credit_url": template::AUTHOR_URL, "template": template::TEMPLATE_URL, "build_note": template::BUILD_NOTE });
    if !a.run {
        return Ok(
            json!({ "status": "ready", "command": cmd.display(), "folder": dest, "notes": notes,
            "message": "Nothing was run. Show the user the command and the licence note; call again with run=true once they agree." }),
        );
    }
    std::fs::create_dir_all(&parent)
        .map_err(|e| other(format!("can't use {}: {e}", parent.display())))?;
    let k = key(&dest.display().to_string());
    log_start(
        &k,
        &format!(
            "Making {} from the {}",
            dest.display(),
            template::TEMPLATE_NAME
        ),
    );
    let ok = run_streamed(&k, &cmd).await?;
    if !ok || !dest.is_dir() {
        log_end(&k, None);
        return Ok(
            json!({ "status": "failed", "command": cmd.display(), "log": log_text(&k),
            "message": "copier didn't finish; its output is in log." }),
        );
    }
    let p = DriverProject {
        path: key(&dest.display().to_string()),
        name: a.answers.project_name.trim().to_string(),
        ..Default::default()
    };
    upsert(app, p.clone())?;
    log_end(&k, None);
    Ok(
        json!({ "status": "made", "project": p.path, "command": cmd.display(), "notes": notes, "log": log_text(&k) }),
    )
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddProjectArgs {
    /// The project's folder (absolute path).
    pub path: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Your own build command, run in the folder. Empty: the project's `make package`, or
    /// openComposer's packager for a plain folder.
    #[serde(default)]
    pub build_command: Option<String>,
    /// The driver's file name on the controller. Empty: the built package's name.
    #[serde(default)]
    pub filename: Option<String>,
}

/// Add a driver folder to the projects, or change one's settings.
pub fn add_driver_project(app: &App, a: AddProjectArgs) -> AppResult<Value> {
    let path = PathBuf::from(a.path.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err(AppError::Other(format!(
            "{} isn't a folder on this computer",
            path.display()
        )));
    }
    let k = key(&a.path);
    let mut p = app
        .config()
        .driver_projects
        .into_iter()
        .find(|p| key(&p.path) == k)
        .unwrap_or_else(|| DriverProject {
            path: k.clone(),
            ..Default::default()
        });
    if let Some(n) = a.name {
        p.name = n.trim().to_string();
    }
    if p.name.is_empty() {
        p.name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    if let Some(b) = a.build_command {
        p.build_command = Some(b.trim().to_string()).filter(|b| !b.is_empty());
    }
    if let Some(f) = a.filename {
        p.filename = Some(f.trim().to_string()).filter(|f| !f.is_empty());
    }
    let plan = build::plan(&path, p.build_command.as_deref());
    upsert(app, p.clone())?;
    Ok(json!({ "project": p, "build": plan }))
}

/// Take a project off the list. Its folder is left as it is.
pub fn remove_driver_project(app: &App, a: ProjectArg) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    stop_watch(&p.path);
    let k = key(&p.path);
    app.update_config(|c| c.driver_projects.retain(|x| key(&x.path) != k))
        .map_err(other)?;
    Ok(json!({ "removed": p.path, "note": "The folder itself wasn't touched." }))
}

// ---- builds --------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct BuildOutcome {
    pub ok: bool,
    pub c4z: Option<String>,
    pub filename: Option<String>,
    pub version: Option<String>,
    pub files: Vec<String>,
    pub message: String,
    pub seconds: f64,
    pub finished: chrono::DateTime<chrono::Utc>,
}

#[derive(Default)]
struct BuildLog {
    seq: u64,
    lines: VecDeque<(u64, String)>,
    running: bool,
    last: Option<BuildOutcome>,
}

const KEEP_LINES: usize = 4000;

fn logs() -> &'static Mutex<HashMap<String, BuildLog>> {
    static L: OnceLock<Mutex<HashMap<String, BuildLog>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Builds whose log changed since the window last heard: see [`forward_build_logs`].
fn changed() -> &'static tokio::sync::broadcast::Sender<String> {
    static C: OnceLock<tokio::sync::broadcast::Sender<String>> = OnceLock::new();
    C.get_or_init(|| tokio::sync::broadcast::channel(256).0)
}

/// Tell the window when a build's log grows or the build ends (`build-log`, by project
/// path), at most 4 times a second, so the Build tab follows without asking.
pub async fn forward_build_logs(app: Arc<App>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut rx = changed().subscribe();
    let mut dirty = std::collections::BTreeSet::<String>::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            k = rx.recv() => match k {
                Ok(k) => { dirty.insert(k); }
                // Some were missed: an empty path tells every Build tab to re-read.
                Err(RecvError::Lagged(_)) => { dirty.insert(String::new()); }
                Err(RecvError::Closed) => break,
            },
            _ = tick.tick(), if !dirty.is_empty() => {
                for path in std::mem::take(&mut dirty) {
                    app.emit("build-log", json!({ "path": path }));
                }
            }
        }
    }
}

fn log_line(k: &str, line: impl Into<String>) {
    let _ = changed().send(k.to_string());
    let mut g = logs().lock().unwrap();
    let l = g.entry(k.to_string()).or_default();
    l.seq += 1;
    let seq = l.seq;
    l.lines.push_back((seq, line.into()));
    while l.lines.len() > KEEP_LINES {
        l.lines.pop_front();
    }
}

/// Start a run: false if one is already running for this project.
fn log_start(k: &str, first: &str) -> bool {
    {
        let mut g = logs().lock().unwrap();
        let l = g.entry(k.to_string()).or_default();
        if l.running {
            return false;
        }
        l.running = true;
        l.lines.clear();
    }
    log_line(k, first);
    true
}

fn log_end(k: &str, outcome: Option<BuildOutcome>) {
    let _ = changed().send(k.to_string());
    let mut g = logs().lock().unwrap();
    let l = g.entry(k.to_string()).or_default();
    l.running = false;
    if outcome.is_some() {
        l.last = outcome;
    }
}

fn log_text(k: &str) -> String {
    logs()
        .lock()
        .unwrap()
        .get(k)
        .map(|l| {
            l.lines
                .iter()
                .map(|(_, t)| t.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn last_build(path: &str) -> Option<BuildOutcome> {
    logs()
        .lock()
        .unwrap()
        .get(&key(path))
        .and_then(|l| l.last.clone())
}

/// Run a command, each output line into the project's log as it comes. True when it exits 0.
async fn run_streamed(k: &str, cmd: &Cmd) -> AppResult<bool> {
    log_line(k, format!("$ {}", cmd.display()));
    let mut c = tokio::process::Command::new(&cmd.program);
    c.args(&cmd.args)
        .env("PATH", crate::proc::search_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(d) = &cmd.cwd {
        c.current_dir(d);
    }
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            log_line(k, format!("couldn't start {}: {e}", cmd.program));
            return Ok(false);
        }
    };
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let pump = |r: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>, k: String| async move {
        if let Some(r) = r {
            let mut lines = BufReader::new(r).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                log_line(&k, l);
            }
        }
    };
    let a = tokio::spawn(pump(
        out.map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        k.to_string(),
    ));
    let b = tokio::spawn(pump(
        err.map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        k.to_string(),
    ));
    // A build that hangs is stopped after half an hour.
    let status = match tokio::time::timeout(Duration::from_secs(1800), child.wait()).await {
        Ok(s) => s.map_err(other)?,
        Err(_) => {
            let _ = child.kill().await;
            log_line(k, "stopped: still running after 30 minutes");
            return Ok(false);
        }
    };
    let _ = tokio::join!(a, b);
    log_line(
        k,
        format!(
            "exit {}",
            status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".into())
        ),
    );
    Ok(status.success())
}

/// Build a project: its own command or Makefile, else the packager. Output goes to its log.
async fn build_project(p: &DriverProject) -> AppResult<BuildOutcome> {
    let k = key(&p.path);
    let dir = PathBuf::from(&k);
    if !log_start(&k, &format!("Building {}", dir.display())) {
        return Err(AppError::Other(
            "a build of this project is already running".into(),
        ));
    }
    let started = Instant::now();
    let since = SystemTime::now() - Duration::from_secs(1);
    let r = build_inner(&k, &dir, p, since).await;
    let outcome = match r {
        Ok(o) => o,
        Err(e) => BuildOutcome {
            ok: false,
            c4z: None,
            filename: None,
            version: None,
            files: vec![],
            message: e.to_string(),
            seconds: 0.0,
            finished: chrono::Utc::now(),
        },
    };
    let outcome = BuildOutcome {
        seconds: started.elapsed().as_secs_f64(),
        finished: chrono::Utc::now(),
        ..outcome
    };
    log_line(
        &k,
        if outcome.ok {
            format!(
                "Built {} ({:.1} s)",
                outcome.c4z.as_deref().unwrap_or("?"),
                outcome.seconds
            )
        } else {
            format!("Build failed: {}", outcome.message)
        },
    );
    log_end(&k, Some(outcome.clone()));
    Ok(outcome)
}

async fn build_inner(
    k: &str,
    dir: &Path,
    p: &DriverProject,
    since: SystemTime,
) -> AppResult<BuildOutcome> {
    let plan = build::plan(dir, p.build_command.as_deref());
    let fail = |m: String| BuildOutcome {
        ok: false,
        c4z: None,
        filename: None,
        version: None,
        files: vec![],
        message: m,
        seconds: 0.0,
        finished: chrono::Utc::now(),
    };
    let c4z: PathBuf = match &plan {
        build::Plan::Unknown { reason } => return Ok(fail(reason.clone())),
        build::Plan::Pack { dir: src } => {
            let name = p
                .filename
                .clone()
                .unwrap_or_else(|| build::default_filename(dir));
            let out = dir.join("build").join(&name);
            log_line(
                k,
                format!(
                    "No build of its own: packing {} with openComposer's packager (a plain, unencrypted zip)",
                    src.display()
                ),
            );
            let (src, out2) = (src.clone(), out.clone());
            let opts = c4_driver_pack::Options {
                modified: Some(c4_driver_pack::modified_stamp(
                    chrono::Local::now().naive_local(),
                )),
                ..Default::default()
            };
            let packed =
                tokio::task::spawn_blocking(move || c4_driver_pack::pack_to(&src, &out2, &opts))
                    .await
                    .map_err(other)?;
            match packed {
                Ok(pk) => {
                    for f in &pk.files {
                        log_line(k, format!("  {f}"));
                    }
                    // Keeps the package out of a commit in repositories that don't ignore build/.
                    let ignore = dir.join("build").join(".gitignore");
                    if !ignore.exists() {
                        let _ = std::fs::write(&ignore, "*\n");
                    }
                    out
                }
                Err(e) => return Ok(fail(e.to_string())),
            }
        }
        build::Plan::Make { .. } | build::Plan::Command { .. } => {
            let make = match &plan {
                build::Plan::Make { .. } => match crate::proc::which("make") {
                    Some(m) => m.display().to_string(),
                    None => {
                        return Ok(fail(format!(
                            "make isn't on this computer. {}",
                            tools().make.install_hint
                        )));
                    }
                },
                _ => String::new(),
            };
            for step in build::steps(&plan, dir, &make) {
                if !run_streamed(k, &step).await? {
                    return Ok(fail(format!(
                        "{} failed; see the build output",
                        step.display()
                    )));
                }
            }
            let found = build::built_packages(dir, since);
            let pick = match &p.filename {
                Some(f) => found
                    .iter()
                    .find(|x| {
                        x.file_name()
                            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(f))
                    })
                    .or(found.first()),
                None => found.first(),
            };
            match pick {
                Some(c) => c.clone(),
                None => return Ok(fail("the build finished but wrote no .c4z; set the driver's file name or a build command that makes one".into())),
            }
        }
    };
    let bytes =
        std::fs::read(&c4z).map_err(|e| other(format!("can't read {}: {e}", c4z.display())))?;
    let xml = c4_updates::driver_update::driver_xml(&bytes);
    let version = xml.as_deref().and_then(c4_driver_pack::version_of);
    let files = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map(|z| {
            z.file_names()
                .filter_map(|n| n.ok().map(|n| n.into_owned()))
                .collect()
        })
        .unwrap_or_default();
    let filename = p
        .filename
        .clone()
        .or_else(|| c4z.file_name().map(|n| n.to_string_lossy().into_owned()));
    if xml.is_none() {
        return Ok(BuildOutcome {
            c4z: Some(c4z.display().to_string()),
            ..fail(format!("{} has no driver.xml at its root", c4z.display()))
        });
    }
    Ok(BuildOutcome {
        ok: true,
        c4z: Some(c4z.display().to_string()),
        filename,
        version,
        files,
        message: "built".into(),
        seconds: 0.0,
        finished: chrono::Utc::now(),
    })
}

/// Build a project and say what it made. Changes nothing on a controller.
pub async fn build_driver(app: &Arc<App>, a: ProjectArg) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let o = build_project(&p).await?;
    Ok(json!({ "project": p.path, "build": o, "log": tail(&log_text(&key(&p.path)), 60) }))
}

fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BuildLogArgs {
    pub project: String,
    /// Only lines after this `seq` (an earlier answer's `last_seq`).
    #[serde(default)]
    pub after: Option<u64>,
}

/// A project's build output: lines since `after`, whether a build is running, the last result.
pub fn driver_build_log(app: &App, a: BuildLogArgs) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let g = logs().lock().unwrap();
    let after = a.after.unwrap_or(0);
    Ok(match g.get(&key(&p.path)) {
        Some(l) => json!({
            "lines": l.lines.iter().filter(|(s, _)| *s > after).map(|(s, t)| json!({ "seq": s, "text": t })).collect::<Vec<_>>(),
            "last_seq": l.seq, "running": l.running, "last": l.last,
        }),
        None => json!({ "lines": [], "last_seq": 0, "running": false, "last": null }),
    })
}

// ---- push ----------------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PushArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub project: String,
    /// Build first (default true). False pushes the last build.
    #[serde(default)]
    pub build: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Build and put the driver on the controller: devices already running it are moved to the new
/// file and restarted on it (as update_drivers does, even at the same version); otherwise the
/// file is installed. One approval on an Approve controller.
pub async fn push_driver(app: &Arc<App>, a: PushArgs, source: &str) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let built = if a.build.unwrap_or(true) {
        build_project(&p).await?
    } else {
        last_build(&p.path).ok_or_else(|| {
            AppError::Other("this project hasn't been built yet; push with build=true".into())
        })?
    };
    if !built.ok {
        return Ok(
            json!({ "status": "build_failed", "build": built, "log": tail(&log_text(&key(&p.path)), 40) }),
        );
    }
    let (Some(c4z), Some(filename)) = (built.c4z.clone(), built.filename.clone()) else {
        return Err(AppError::Other("the build has no package to push".into()));
    };
    let s = app.session(Some(&saved.id)).await?;
    let (filename, devices) = push_target(&s.snapshot(true).await?.project, filename);
    let reason = a
        .reason
        .or_else(|| Some(format!("Push {filename} from {}", p.name)));
    log_line(
        &key(&p.path),
        format!(
            "Pushing {filename} to {} ({})",
            saved.name,
            if devices.is_empty() {
                "install"
            } else {
                "update the devices running it"
            }
        ),
    );
    let result = if devices.is_empty() {
        actions::install_driver(
            app,
            InstallDriverArgs {
                director: Some(saved.id.clone()),
                filename: filename.clone(),
                from: format!("path:{c4z}"),
                reason,
            },
            source,
        )
        .await?
    } else {
        // Force: a development build often keeps its version, and the agent asks before
        // replacing an equal one. Equal versions reload the driver (seen on the Virtual Director).
        actions::update_driver(
            app,
            UpdateDriverArgs {
                director: Some(saved.id.clone()),
                filename: filename.clone(),
                from: format!("path:{c4z}"),
                force: true,
                reason,
                wait_secs: 0,
                also: vec![],
            },
            source,
        )
        .await?
    };
    log_line(
        &key(&p.path),
        format!(
            "Push {}: {}",
            result["status"].as_str().unwrap_or("done"),
            result["message"].as_str().unwrap_or("")
        ),
    );
    Ok(json!({
        "status": result["status"].clone(),
        "action": if devices.is_empty() { "install" } else { "update" },
        "filename": filename,
        "devices": devices.iter().map(|(id, n)| json!({ "id": id, "name": n })).collect::<Vec<_>>(),
        "build": built,
        "result": result,
        "note": "A reloaded driver starts fresh: turn the event tap on again (driver_event_tap) to see its events.",
    }))
}

// ---- watch mode ----------------------------------------------------------------------------

struct Watch {
    task: tokio::task::AbortHandle,
    director: Option<String>,
    pushes: u32,
    last: Option<String>,
}

fn watches() -> &'static Mutex<HashMap<String, Watch>> {
    static W: OnceLock<Mutex<HashMap<String, Watch>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

fn watching(path: &str) -> Value {
    match watches().lock().unwrap().get(&key(path)) {
        Some(w) => {
            json!({ "on": true, "director": w.director, "pushes": w.pushes, "last": w.last })
        }
        None => json!({ "on": false }),
    }
}

fn stop_watch(path: &str) -> bool {
    match watches().lock().unwrap().remove(&key(path)) {
        Some(w) => {
            w.task.abort();
            true
        }
        None => false,
    }
}

/// Changes that shouldn't start a build: version control, environments, build output, tests.
fn ignored_change(dir: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(dir).unwrap_or(path);
    let skip_dir = |c: &std::path::Component| {
        matches!(
            c.as_os_str().to_str(),
            Some(
                ".git"
                    | ".venv"
                    | "venv"
                    | "node_modules"
                    | "build"
                    | "dist"
                    | "__pycache__"
                    | ".idea"
                    | ".vscode"
            )
        )
    };
    rel.components().any(|c| skip_dir(&c))
        || rel
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("c4z"))
        || rel.file_name().is_some_and(|n| {
            n == dtests::FILE
                || n.to_string_lossy().ends_with('~')
                || n.to_string_lossy().starts_with(".#")
        })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub project: String,
    /// True to start watching, false to stop.
    pub on: bool,
}

/// Watch mode: on each save in the project folder, rebuild and push. Each push is an approval
/// on an Approve controller and goes straight through on Auto or Bypass.
pub async fn watch_driver(app: &Arc<App>, a: WatchArgs, source: &str) -> AppResult<Value> {
    use notify::Watcher;
    let p = project(app, &a.project)?;
    let k = key(&p.path);
    if !a.on {
        let was = stop_watch(&k);
        return Ok(json!({ "watching": false, "was_on": was }));
    }
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    stop_watch(&k);
    let dir = PathBuf::from(&k);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        if let Ok(e) = r {
            if !matches!(e.kind, notify::EventKind::Access(_)) {
                for path in e.paths {
                    let _ = tx.send(path);
                }
            }
        }
    })
    .map_err(|e| other(format!("can't watch the folder: {e}")))?;
    watcher
        .watch(&dir, notify::RecursiveMode::Recursive)
        .map_err(|e| other(format!("can't watch {}: {e}", dir.display())))?;
    let (app2, director, src, project_path) = (
        app.clone(),
        saved.id.clone(),
        format!("{source} (watch mode)"),
        k.clone(),
    );
    let task = tokio::spawn(async move {
        let _watcher = watcher; // dropped (and the watch ended) when the task is aborted
        while let Some(first) = rx.recv().await {
            if ignored_change(&dir, &first) {
                continue;
            }
            // Wait until saves stop for a moment, so one save of several files is one push.
            let mut changed = vec![first];
            while let Ok(Some(more)) =
                tokio::time::timeout(Duration::from_millis(800), rx.recv()).await
            {
                changed.push(more);
            }
            let names: Vec<String> = changed
                .iter()
                .filter(|p| !ignored_change(&dir, p))
                .filter_map(|p| p.strip_prefix(&dir).ok())
                .map(|p| p.display().to_string())
                .collect();
            let r = push_driver(
                &app2,
                PushArgs {
                    director: Some(director.clone()),
                    project: project_path.clone(),
                    build: Some(true),
                    reason: Some(format!(
                        "Watch mode: rebuilt after saving {}",
                        names.join(", ")
                    )),
                },
                &src,
            )
            .await;
            let status = match &r {
                Ok(v) => v["status"].as_str().unwrap_or("done").to_string(),
                Err(e) => format!("error: {e}"),
            };
            if let Some(w) = watches().lock().unwrap().get_mut(&project_path) {
                w.pushes += 1;
                w.last = Some(status);
            }
            // What the build itself wrote is not a save.
            while rx.try_recv().is_ok() {}
        }
    });
    watches().lock().unwrap().insert(
        k.clone(),
        Watch {
            task: task.abort_handle(),
            director: Some(saved.id.clone()),
            pushes: 0,
            last: None,
        },
    );
    Ok(
        json!({ "watching": true, "project": k, "director": saved.name,
        "note": if matches!(saved.mode, c4_site::AccessMode::Approve) { "Each push waits for an approval on this controller." } else { "Each push goes straight through on this controller." } }),
    )
}

// ---- event tap -----------------------------------------------------------------------------

/// Lua that makes a driver print each event it fires (Director tells clients nothing when a
/// driver fires an event). It wraps the driver's `C4` object so `C4:FireEvent` and
/// `C4:FireEventByID` print a marked line, then go on as before. Lasts until the driver reloads.
/// ponytail: a driver that kept its own reference to C4 before the tap isn't seen.
const EVENT_TAP_LUA: &str = r#"if not OC_EVENT_TAP then
  local real = C4
  OC_EVENT_TAP = real
  local wrap = {}
  C4 = setmetatable({}, { __index = function(_, k)
    local v = real[k]
    if type(v) ~= "function" then return v end
    if not wrap[k] then
      if k == "FireEvent" or k == "FireEventByID" then
        wrap[k] = function(_, ...) print("[openComposer event] " .. tostring((...))) return v(real, ...) end
      else
        wrap[k] = function(_, ...) return v(real, ...) end
      end
    end
    return wrap[k]
  end })
  print("[openComposer event tap on]")
end"#;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EventTapArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The driver's device id (the protocol device, not its proxy).
    pub device: u32,
}

/// Turn the event tap on in a driver: runs Lua in it, so it's an approval on an Approve
/// controller.
pub async fn driver_event_tap(app: &Arc<App>, a: EventTapArgs, source: &str) -> AppResult<Value> {
    let lua = vec![c4_ops::CodeParam {
        name: "COMMANDS".into(),
        r#type: "STRING".into(),
        value: EVENT_TAP_LUA.into(),
    }];
    actions::send_command(
        app,
        CommandArgs {
            director: a.director,
            device: a.device,
            command: "LUA_COMMANDS".into(),
            params: lua,
            mute_seconds: None,
            watch_seconds: None,
            watch_devices: vec![],
        },
        source,
    )
    .await
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BenchArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The driver's device id (the protocol device).
    pub device: u32,
    /// Lua lines after this `seq` (the last answer's `last_lua`).
    #[serde(default)]
    pub after_lua: Option<u64>,
    /// Variable changes after this `seq` (the last answer's `last_variable`).
    #[serde(default)]
    pub after_variable: Option<u64>,
}

/// Everything the test bench shows since the last read: Lua output, the events the tap saw, and
/// variable changes (with names). Read-only.
pub async fn driver_bench(app: &Arc<App>, a: BenchArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (lua_mark, var_mark) = (s.director.lua.mark(), s.director.variables.mark());
    let names = variable_names(&s, a.device).await;
    let lines = s.director.lua.lines(a.device, None);
    let (after_l, after_v) = (a.after_lua.unwrap_or(0), a.after_variable.unwrap_or(0));
    let mut lua = Vec::new();
    let mut events = Vec::new();
    let mut tap_on = false;
    for l in lines.iter().filter(|l| l.seq > after_l) {
        let t = l.text.trim();
        if t == "[openComposer event tap on]" {
            tap_on = true;
        }
        match t.strip_prefix(dtests::EVENT_MARK.trim_end()) {
            Some(name) => {
                events.push(json!({ "seq": l.seq, "time": l.time, "event": name.trim() }))
            }
            None => lua.push(json!({ "seq": l.seq, "time": l.time, "text": l.text })),
        }
    }
    let (changes, _) = s.director.variables.snapshot(&[a.device]);
    let variables: Vec<Value> = changes
        .into_iter()
        .filter(|c| c.seq > after_v)
        .map(|c| json!({ "seq": c.seq, "variable": c.variable, "name": names.get(&c.variable), "value": c.value }))
        .collect();
    Ok(json!({
        "device": a.device,
        "lua": lua, "events": events, "variables": variables,
        "last_lua": lua_mark.max(after_l), "last_variable": var_mark.max(after_v),
        "tap_seen": tap_on || lines.iter().any(|l| l.text.trim() == "[openComposer event tap on]"),
    }))
}

async fn variable_names(s: &Session, device: u32) -> HashMap<u32, String> {
    s.director
        .live_variables(device)
        .await
        .map(|v| v.into_iter().map(|x| (x.id, x.name)).collect())
        .unwrap_or_default()
}

// ---- saved tests ---------------------------------------------------------------------------

fn project_dir(app: &App, which: &str) -> AppResult<PathBuf> {
    Ok(PathBuf::from(key(&project(app, which)?.path)))
}

/// The project's saved tests.
pub fn driver_tests(app: &App, a: ProjectArg) -> AppResult<Value> {
    let dir = project_dir(app, &a.project)?;
    let f = dtests::load(&dir).map_err(other)?;
    let summaries: Vec<Value> = f.tests.iter().map(|t| json!({ "name": t.name, "steps": t.steps.iter().map(|s| s.summary()).collect::<Vec<_>>() })).collect();
    Ok(json!({ "file": dir.join(dtests::FILE), "tests": f.tests, "summary": summaries }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddStepArgs {
    pub project: String,
    /// Test name; made if it doesn't exist.
    pub test: String,
    pub step: dtests::Step,
    /// Position in the test (0 = first). Omit to add at the end.
    #[serde(default)]
    pub index: Option<usize>,
}

/// Add a step to a saved test (in the project's opencomposer-tests.json).
pub fn add_driver_test_step(app: &App, a: AddStepArgs) -> AppResult<Value> {
    let dir = project_dir(app, &a.project)?;
    let mut f = dtests::load(&dir).map_err(other)?;
    let summary = a.step.summary();
    dtests::add_step(&mut f, &a.test, a.step, a.index);
    dtests::save(&dir, &f).map_err(other)?;
    let t = f.tests.iter().find(|t| t.name == a.test);
    Ok(json!({ "added": summary, "test": t }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveTestsArgs {
    pub project: String,
    /// The whole test file; replaces what's there.
    pub tests: dtests::TestFile,
}

/// Replace the project's saved tests (the bench's editor saves through this).
pub fn save_driver_tests(app: &App, a: SaveTestsArgs) -> AppResult<Value> {
    let dir = project_dir(app, &a.project)?;
    dtests::save(&dir, &a.tests).map_err(other)?;
    Ok(json!({ "saved": a.tests.tests.len(), "file": dir.join(dtests::FILE) }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunTestsArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub project: String,
    /// The device to test on. Omit when exactly one device runs the project's driver.
    #[serde(default)]
    pub device: Option<u32>,
    /// Run only this test. Omit to run them all.
    #[serde(default)]
    pub test: Option<String>,
}

struct DeviceBench {
    app: Arc<App>,
    s: Arc<Session>,
    director: String,
    device: u32,
    proxy: Option<u32>,
    names: HashMap<u32, String>,
    source: String,
}

impl Bench for DeviceBench {
    fn mark(&self) -> (u64, u64) {
        (self.s.director.lua.mark(), self.s.director.variables.mark())
    }
    fn lua_since(&self, seq: u64) -> Vec<(u64, String)> {
        self.s
            .director
            .lua
            .lines(self.device, None)
            .into_iter()
            .filter(|l| l.seq > seq)
            .map(|l| (l.seq, l.text))
            .collect()
    }
    fn variables_since(&self, seq: u64) -> Vec<(u64, String, String)> {
        let (changes, _) = self.s.director.variables.snapshot(&[self.device]);
        changes
            .into_iter()
            .filter(|c| c.seq > seq)
            .map(|c| {
                (
                    c.seq,
                    self.names
                        .get(&c.variable)
                        .cloned()
                        .unwrap_or_else(|| c.variable.to_string()),
                    c.value,
                )
            })
            .collect()
    }
    async fn variable_now(&self, name: &str) -> Option<String> {
        let vars = self.s.director.live_variables(self.device).await.ok()?;
        vars.into_iter()
            .find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| v.value)
    }
    async fn send(
        &self,
        command: &str,
        params: &[dtests::Param],
        to_proxy: bool,
    ) -> Result<(), String> {
        let device = if to_proxy {
            self.proxy.ok_or("this device has no proxy to send to")?
        } else {
            self.device
        };
        let params = params
            .iter()
            .map(|p| c4_ops::CodeParam {
                name: p.name.clone(),
                r#type: p.kind.clone(),
                value: p.value.clone(),
            })
            .collect();
        let r = actions::send_command(
            &self.app,
            CommandArgs {
                director: Some(self.director.clone()),
                device,
                command: command.into(),
                params,
                mute_seconds: None,
                watch_seconds: None,
                watch_devices: vec![],
            },
            &self.source,
        )
        .await
        .map_err(|e| e.to_string())?;
        if r["status"] == "sent" {
            Ok(())
        } else {
            Err(format!(
                "not sent ({})",
                r["status"].as_str().unwrap_or("?")
            ))
        }
    }
    async fn sleep(&self, d: Duration) {
        tokio::time::sleep(d).await;
    }
}

/// Run the project's saved tests on a device and report pass or fail for each step. Commands
/// are sent at once (as send_command does); turning the event tap on, when a test waits for an
/// event, runs Lua in the driver and so is an approval on an Approve controller.
pub async fn run_driver_tests(app: &Arc<App>, a: RunTestsArgs, source: &str) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let dir = PathBuf::from(key(&p.path));
    let file = dtests::load(&dir).map_err(other)?;
    let tests: Vec<&dtests::Test> = file
        .tests
        .iter()
        .filter(|t| {
            a.test
                .as_deref()
                .is_none_or(|n| t.name.eq_ignore_ascii_case(n))
        })
        .collect();
    if tests.is_empty() {
        return Err(AppError::Other(match a.test {
            Some(n) => format!("there's no test named {n}"),
            None => {
                "this project has no saved tests yet; add steps with add_driver_test_step".into()
            }
        }));
    }
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    let mut snap = s.snapshot(false).await?;
    let filename = p
        .filename
        .clone()
        .or_else(|| last_build(&p.path).and_then(|b| b.filename));
    let device = match a.device {
        Some(d) => d,
        None => {
            let running = |snap: &c4_ops::snapshot::Snapshot| {
                filename
                    .as_deref()
                    .map(|f| devices_running(&snap.project, f))
                    .unwrap_or_default()
            };
            let mut on = running(&snap);
            if on.is_empty() {
                // A device added outside openComposer isn't in the copy yet.
                snap = s.snapshot(true).await?;
                on = running(&snap);
            }
            match on.as_slice() {
                [(id, _)] => *id,
                [] => return Err(AppError::Other("no device runs this project's driver; add one (or push it first), or name the device".into())),
                _ => return Err(AppError::Other(format!("several devices run this driver ({}); name the device to test on", on.iter().map(|(i, n)| format!("{n} #{i}")).collect::<Vec<_>>().join(", ")))),
            }
        }
    };
    let proxy = snap.project.sole_proxy(device).map(|x| x.id);
    let mut tap = Value::Null;
    if tests
        .iter()
        .any(|t| t.steps.iter().any(dtests::Step::needs_events))
    {
        tap = driver_event_tap(
            app,
            EventTapArgs {
                director: Some(saved.id.clone()),
                device,
            },
            source,
        )
        .await?;
        // Give the tap a moment to land before the first command.
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    let bench = DeviceBench {
        app: app.clone(),
        s: s.clone(),
        director: saved.id.clone(),
        device,
        proxy,
        names: variable_names(&s, device).await,
        source: source.to_string(),
    };
    let mut results = Vec::new();
    for t in tests {
        results.push(dtests::run(&bench, t).await);
    }
    let passed = results.iter().filter(|r| r.ok).count();
    Ok(json!({
        "device": device, "passed": passed, "failed": results.len() - passed, "results": results,
        "event_tap": if tap.is_null() { Value::Null } else { tap["status"].clone() },
    }))
}

// ---- registry drivers: fork, fix, pull request ---------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorkOnArgs {
    /// The Open C4 Drivers id (search_drivers' `id` for an openc4drivers result).
    pub id: String,
    /// Folder to clone into (absolute path); the repository gets its own folder inside.
    pub folder: String,
}

/// Fork and clone a registry driver's repository (with gh; plain git clones only) and add it
/// to the projects. Makes a fork under the user's GitHub account when gh is signed in; posts
/// nothing.
pub async fn work_on_registry_driver(app: &Arc<App>, a: WorkOnArgs) -> AppResult<Value> {
    let det = c4_drivers::registry::detail(&app.http, &a.id)
        .await
        .map_err(other)?;
    let repo = git::github_repo(&format!("https://github.com/{}", det.repo))
        .ok_or_else(|| AppError::Other(format!("{} has no GitHub repository listed", det.id)))?;
    let parent = PathBuf::from(a.folder.trim());
    if !parent.is_absolute() {
        return Err(AppError::Other("folder needs an absolute path".into()));
    }
    let dest = parent.join(repo.split('/').nth(1).unwrap_or("driver"));
    let t = tools();
    let Some(gitp) = t.git.path.clone() else {
        return Ok(
            json!({ "status": "needs_git", "message": "git isn't on this computer.", "install": t.git }),
        );
    };
    let mut ran = Vec::new();
    if !dest.join(".git").is_dir() {
        std::fs::create_dir_all(&parent).map_err(other)?;
        let cmds = git::fork_and_clone(&repo, &dest, t.gh.path.as_deref(), &gitp);
        let path = crate::proc::search_path();
        ran = tokio::task::spawn_blocking(move || git::run_all(&cmds, Some(path.as_str())))
            .await
            .map_err(other)?;
        if !dest.join(".git").is_dir() {
            return Ok(
                json!({ "status": "failed", "ran": ran, "message": "The clone didn't finish; see ran." }),
            );
        }
    }
    let forked = t.gh.path.is_some() && ran.iter().all(|r| r.ok);
    let p = DriverProject {
        path: key(&dest.display().to_string()),
        name: if det.name.is_empty() {
            det.id.clone()
        } else {
            det.name.clone()
        },
        filename: Some(det.filename.clone()).filter(|f| !f.is_empty()),
        registry: Some(RegistryLink {
            id: det.id.clone(),
            upstream: repo.clone(),
        }),
        ..Default::default()
    };
    upsert(app, p.clone())?;
    Ok(json!({
        "status": "ready", "project": p.path, "upstream": repo, "forked": forked, "ran": ran,
        "build": build::plan(&dest, None),
        "note": if forked { "Your fork is origin and the original is upstream. Change, build, push and test, then prepare a pull request.".to_string() }
            else if t.gh.path.is_none() { format!("Cloned without a fork (no gh). Fork {repo} on GitHub and add it as a remote named origin before a pull request; {}", t.gh.install_hint) }
            else { "Cloned, but the fork step failed (is gh signed in? run gh auth login). See ran.".to_string() },
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PreparePrArgs {
    pub project: String,
    /// The pull request's title; also the commit message unless `message` is set.
    pub title: String,
    #[serde(default)]
    pub message: Option<String>,
    /// Branch to make. Default: fix/<words of the title>.
    #[serde(default)]
    pub branch: Option<String>,
    /// What to say in the pull request (shown in the commands handed back).
    #[serde(default)]
    pub body: Option<String>,
}

fn origin_owner(dir: &Path) -> Option<String> {
    let o = std::process::Command::new(crate::proc::which("git")?)
        .args(["remote", "get-url", "origin"])
        .current_dir(dir)
        .env("PATH", crate::proc::search_path())
        .output()
        .ok()?;
    git::github_repo(&String::from_utf8_lossy(&o.stdout))
        .and_then(|r| r.split('/').next().map(str::to_string))
}

/// Branch and commit the changes in a registry project (locally only) and hand back how to open
/// the pull request: the push and `gh pr create --web` commands and GitHub's compare page.
/// Opening it is the user's click ("Open a pull request" in the app, or the commands).
pub async fn prepare_driver_pull_request(app: &Arc<App>, a: PreparePrArgs) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let reg = p.registry.clone().ok_or_else(|| {
        AppError::Other("this project isn't a clone of an Open C4 Drivers driver".into())
    })?;
    let dir = PathBuf::from(key(&p.path));
    let gitp = crate::proc::which("git")
        .ok_or_else(|| AppError::Other("git isn't on this computer".into()))?
        .display()
        .to_string();
    let branch = a
        .branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| git::branch_name(&a.title));
    let message = a.message.clone().unwrap_or_else(|| a.title.clone());
    let cmds = git::prepare(&dir, &gitp, &branch, &message);
    let path = crate::proc::search_path();
    let ran = tokio::task::spawn_blocking(move || git::run_all(&cmds, Some(path.as_str())))
        .await
        .map_err(other)?;
    let ok = ran.iter().all(|r| r.ok);
    let owner = origin_owner(&dir);
    let forked = owner
        .as_deref()
        .is_some_and(|o| !reg.upstream.starts_with(&format!("{o}/")));
    let body = a
        .body
        .clone()
        .unwrap_or_else(|| "Tested with openComposer.".into());
    let push = git::push(&dir, "git", &branch).display();
    let pr = git::pr_create(&dir, "gh", &reg.upstream, &a.title, &body).display();
    Ok(json!({
        "status": if ok { "prepared" } else { "failed" },
        "branch": branch, "ran": ran,
        "push_command": push, "pr_command": pr,
        "compare_url": owner.filter(|_| forked).map(|o| git::compare_url(&reg.upstream, &o, &branch)),
        "forked": forked,
        "note": if !forked { format!("origin isn't a fork of {}; fork it and set origin to the fork first.", reg.upstream) }
            else { "Nothing was pushed. Ask the user to click Open a pull request in openComposer (it pushes to their fork and opens the form in their browser), or to run the commands.".into() },
    }))
}

#[derive(Debug, Deserialize)]
pub struct OpenPrArgs {
    pub project: String,
    pub branch: String,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
}

/// The app's "Open a pull request" button (not an assistant tool): push the prepared branch to
/// the user's fork and open GitHub's pull request form in their browser, where they finish it.
pub async fn open_driver_pull_request(app: &Arc<App>, a: OpenPrArgs) -> AppResult<Value> {
    let p = project(app, &a.project)?;
    let reg = p.registry.clone().ok_or_else(|| {
        AppError::Other("this project isn't a clone of an Open C4 Drivers driver".into())
    })?;
    let dir = PathBuf::from(key(&p.path));
    let t = tools();
    let gitp = t
        .git
        .path
        .clone()
        .ok_or_else(|| AppError::Other("git isn't on this computer".into()))?;
    let mut cmds = vec![git::push(&dir, &gitp, &a.branch)];
    if let Some(gh) = &t.gh.path {
        cmds.push(git::pr_create(
            &dir,
            gh,
            &reg.upstream,
            &a.title,
            a.body.as_deref().unwrap_or("Tested with openComposer."),
        ));
    }
    let path = crate::proc::search_path();
    let ran = tokio::task::spawn_blocking(move || git::run_all(&cmds, Some(path.as_str())))
        .await
        .map_err(other)?;
    let compare = origin_owner(&dir).map(|o| git::compare_url(&reg.upstream, &o, &a.branch));
    Ok(
        json!({ "ran": ran, "ok": ran.iter().all(|r| r.ok), "browser": t.gh.path.is_some(), "compare_url": compare }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_targets_the_instantiated_agents_exact_filename() {
        let p = c4_project::Project::parse(r#"<currentstate><systemitems>
            <item><id>1</id><name>Home</name><type>1</type><subitems>
              <item><id>7</id><name>Reports</name><type>9</type><c4i>reports.c4z</c4i></item>
            </subitems></item></systemitems></currentstate>"#).unwrap();
        assert_eq!(push_target(&p, "Reports.c4z".into()), ("reports.c4z".into(), vec![(7, "Reports".into())]));
        assert_eq!(push_target(&p, "New.c4z".into()), ("New.c4z".into(), vec![]));
    }

    #[test]
    fn build_output_and_project_files_are_not_saves() {
        let d = Path::new("/p");
        assert!(ignored_change(d, Path::new("/p/build/oss/x.c4z")));
        assert!(ignored_change(d, Path::new("/p/.git/index")));
        assert!(ignored_change(d, Path::new("/p/opencomposer-tests.json")));
        assert!(ignored_change(d, Path::new("/p/src/driver.lua~")));
        assert!(!ignored_change(d, Path::new("/p/src/driver.lua")));
        assert!(!ignored_change(d, Path::new("/p/driver.xml")));
    }

    #[test]
    fn event_tap_prints_the_mark_the_runner_reads() {
        assert!(EVENT_TAP_LUA.contains(dtests::EVENT_MARK));
    }

    #[test]
    fn one_build_at_a_time() {
        let k = "/tmp/oc-test-one-build";
        assert!(log_start(k, "a"));
        assert!(!log_start(k, "b"));
        log_end(k, None);
        assert!(log_start(k, "c"));
        log_end(k, None);
        assert_eq!(log_text(k), "c");
    }
}
