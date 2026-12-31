//! The backup library: `.c4p` files in the app's data directory.
//!
//! Restore points taken before each approved change land here too, so every change
//! made through openComposer can be compared against, or rolled back to, the project
//! as it was.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use c4_project::c4p::{self, Backup, Extras, NewBackup};
use c4_ops::snapshot::Snapshot;
use c4_project::Project;
use serde::Serialize;

use c4_site::Site;
use crate::state::App;

#[derive(Clone, Debug, Serialize)]
pub struct BackupInfo {
    pub file: String,
    pub path: String,
    pub project: String,
    pub created: String,
    pub source: String,
    pub director: String,
    pub size: u64,
    pub drivers: usize,
    /// The media and identity databases, images and wallpapers it holds.
    pub extras: Extras,
}

pub fn list(app: &App) -> Vec<BackupInfo> {
    let mut out: Vec<BackupInfo> = std::fs::read_dir(app.paths.backups())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("c4p")))
        .filter_map(|e| info(&e.path()).ok())
        .collect();
    out.sort_by(|a, b| b.file.cmp(&a.file));
    if let Some(p) = crate::scope::current() {
        let name = app.config.read().unwrap().directors.iter().find(|d| d.id == p).map(|d| d.name.clone());
        out.retain(|b| name.as_deref().is_some_and(|n| of_site(&b.director, n)));
    }
    out
}

/// A backup is written with "<version> (<site name>)" as its Director (see [`save`]).
/// ponytail: by the site's name, so two sites with one name share their backups; recording the
/// site's id in the backup would end that.
fn of_site(director: &str, name: &str) -> bool {
    director.ends_with(&format!("({name})"))
}

/// Each backup's summary, by path, while its size and modified time stay the same: listing
/// backups (every Backups visit, every `backups` event) opens only new or changed files.
type Seen = std::collections::HashMap<PathBuf, (u64, Option<std::time::SystemTime>, BackupInfo)>;

fn seen() -> &'static std::sync::Mutex<Seen> {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<Seen>> = std::sync::OnceLock::new();
    SEEN.get_or_init(Default::default)
}

pub fn info(path: &Path) -> anyhow::Result<BackupInfo> {
    let f = std::fs::File::open(path)?;
    let md = f.metadata()?;
    let (size, at) = (md.len(), md.modified().ok());
    if let Some((l, a, hit)) = seen().lock().unwrap().get(path) {
        if (*l, *a) == (size, at) {
            return Ok(hit.clone());
        }
    }
    let b = Backup::open(f)?;
    let info = BackupInfo {
        file: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        path: path.display().to_string(),
        project: b.meta.get("Project Name").unwrap_or_default().into(),
        created: b.meta.get("Created").unwrap_or_default().into(),
        source: b.meta.get("Source").unwrap_or_default().into(),
        director: b.meta.get("Director").unwrap_or_default().into(),
        size,
        drivers: b.drivers().len(),
        extras: b.extras(),
    };
    seen().lock().unwrap().insert(path.to_path_buf(), (size, at, info.clone()));
    Ok(info)
}

/// Resolve a backup by file name (in the library) or by absolute path.
pub fn resolve(app: &App, which: &str) -> anyhow::Result<PathBuf> {
    let p = PathBuf::from(which);
    if crate::scope::current().is_some() {
        // A page pinned to one site reaches that site's backups in the library, nothing else.
        if list(app).iter().any(|b| b.file == which) {
            return Ok(app.paths.backups().join(which));
        }
        anyhow::bail!("no backup of this site named “{which}” (list_backups shows them)")
    }
    if p.is_absolute() && p.exists() {
        return Ok(p);
    }
    let in_lib = app.paths.backups().join(which);
    if in_lib.exists() {
        return Ok(in_lib);
    }
    anyhow::bail!("no backup named “{which}” (list_backups shows the library)")
}

pub fn read_project(path: &Path) -> anyhow::Result<(String, Project)> {
    let b = Backup::open(std::fs::File::open(path)?)?;
    let p = Project::parse(&b.project_xml)?;
    Ok((b.project_xml, p))
}

/// Restore points: the project only (they are taken before every approved change, so
/// they stay fast; driver files don't change when a project does).
pub fn save_snapshot(app: &App, saved: &Site, version: &str, snap: &Snapshot, label: &str) -> anyhow::Result<PathBuf> {
    save(app, saved, version, snap, label, BTreeMap::new(), BTreeMap::new())
}

pub fn save(
    app: &App,
    saved: &Site,
    version: &str,
    snap: &Snapshot,
    label: &str,
    drivers: BTreeMap<String, Vec<u8>>,
    extras: BTreeMap<String, Vec<u8>>,
) -> anyhow::Result<PathBuf> {
    let now = chrono::Local::now();
    let safe = |s: &str| s.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect::<String>();
    let file = format!(
        "{} {} {}.c4p",
        safe(&snap.project.name),
        now.format("%Y-%m-%d %H%M%S"),
        safe(label)
    );
    let path = app.paths.backups().join(file);
    let created = now.format("%-m/%-d/%Y %-I:%M:%S %p").to_string();
    let mut f = std::fs::File::create(&path)?;
    c4p::write(
        &mut f,
        &NewBackup {
            project_name: &snap.project.name,
            director_version: &format!("{version} ({})", saved.name),
            created: &created,
            project_xml: &snap.xml,
            drivers,
            extras,
        },
    )?;
    app.emit("backups", list(app));
    Ok(path)
}
