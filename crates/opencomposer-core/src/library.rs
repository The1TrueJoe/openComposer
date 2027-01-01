//! The driver library: driver files openComposer can install on a controller.
//!
//! Files come from here: ones you import, ones downloaded while taking backups or installing,
//! ones the bulk download (`driver_library`) fetches from the online sources, and (read in
//! place, never modified) Composer Pro's own driver folders when it is installed on this
//! computer. A controller's installed drivers (and other connected Directors') are the
//! other sources; `actions::add_driver` checks them all.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use c4_drivers::LocalDriver;
use serde::Serialize;

use crate::state::App;

#[derive(Clone, Debug, Serialize)]
pub struct LibraryDriver {
    #[serde(flatten)]
    pub meta: LocalDriver,
    pub path: String,
    /// `library` (openComposer's own folder) or `composer` (Composer Pro's folders).
    pub source: &'static str,
}

impl LibraryDriver {
    pub(crate) fn source_label(&self) -> &'static str {
        if self.source == "composer" { "Composer's driver folder" } else { "the driver library" }
    }
}

fn is_driver(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("c4z") || e.eq_ignore_ascii_case("c4i"))
}

pub fn dir(app: &App) -> PathBuf {
    let d = app.paths.data.join("drivers");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Composer Pro's driver folders, when it is installed here (Windows only).
fn composer_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        if let Some(docs) = directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf)) {
            out.push(docs.join("Control4").join("Drivers"));
            out.push(docs.join("Control4").join("Agents"));
        }
        let shared = PathBuf::from(r"C:\Program Files (x86)\Control4\Shared");
        if let Ok(versions) = std::fs::read_dir(&shared) {
            out.extend(versions.flatten().flat_map(|v| [v.path().join("Drivers"), v.path().join("Agents")]));
        }
    }
    out.into_iter().filter(|d| d.is_dir()).collect()
}

/// What each driver file held, by path, while its size and modified time stay the same: a big
/// library (Composer's own folders hold thousands) is unzipped once, not on every list.
type Seen = HashMap<PathBuf, (u64, Option<SystemTime>, Option<LocalDriver>)>;

fn seen() -> &'static Mutex<Seen> {
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

fn read_once(p: &Path, name: &str, md: &std::fs::Metadata) -> Option<LocalDriver> {
    let (len, at) = (md.len(), md.modified().ok());
    if let Some((l, a, meta)) = seen().lock().unwrap().get(p) {
        if (*l, *a) == (len, at) {
            return meta.clone();
        }
    }
    let meta = std::fs::read(p).ok().and_then(|b| LocalDriver::read(name, &b));
    seen().lock().unwrap().insert(p.to_path_buf(), (len, at, meta.clone()));
    meta
}

fn scan(root: &Path, source: &'static str, out: &mut BTreeMap<String, LibraryDriver>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if is_driver(&p) {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                // Director compares filenames without case. Our folder is scanned first.
                let key = name.to_ascii_lowercase();
                if out.contains_key(&key) {
                    continue;
                }
                let Ok(md) = e.metadata() else { continue };
                if let Some(meta) = read_once(&p, &name, &md) {
                    out.insert(key, LibraryDriver { meta, path: p.display().to_string(), source });
                }
            }
        }
    }
}

pub(crate) fn index(app: &App) -> BTreeMap<String, LibraryDriver> {
    let mut out = BTreeMap::new();
    scan(&dir(app), "library", &mut out);
    for d in composer_dirs() {
        scan(&d, "composer", &mut out);
    }
    out
}

pub fn list(app: &App) -> Vec<LibraryDriver> {
    index(app).into_values().collect()
}

pub fn find(app: &App, filename: &str) -> Option<(Vec<u8>, LibraryDriver)> {
    let hit = index(app).remove(&filename.to_ascii_lowercase())?;
    Some((std::fs::read(&hit.path).ok()?, hit))
}

/// Copy a driver file into the library. Refuses files that aren't readable drivers.
pub fn import(app: &App, path: &Path) -> anyhow::Result<LibraryDriver> {
    let name = path.file_name().ok_or_else(|| anyhow::anyhow!("no file name"))?.to_string_lossy().into_owned();
    if !is_driver(path) {
        anyhow::bail!("{name} isn't a driver file (.c4z or .c4i)");
    }
    let bytes = std::fs::read(path)?;
    import_into(&dir(app), &name, &bytes)
}

// Reuse the spelling of our existing file on case-sensitive filesystems.
// Only consider our import folder, never a read-only Composer folder.
fn import_into(root: &Path, name: &str, bytes: &[u8]) -> anyhow::Result<LibraryDriver> {
    let mut existing = None;
    for entry in std::fs::read_dir(root)? {
        let file = entry?.file_name().to_string_lossy().into_owned();
        if file.eq_ignore_ascii_case(name) && existing.replace(file).is_some() {
            anyhow::bail!("There are several copies of {name} with different capitalization. Keep one in the library and import again.");
        }
    }
    store_in(root, existing.as_deref().unwrap_or(name), bytes)
}

/// Keep a driver file (downloaded from a controller, or taken from a backup).
pub fn store(app: &App, filename: &str, bytes: &[u8]) -> anyhow::Result<LibraryDriver> {
    store_in(&dir(app), filename, bytes)
}

fn store_in(root: &Path, filename: &str, bytes: &[u8]) -> anyhow::Result<LibraryDriver> {
    let meta = LocalDriver::read(filename, bytes).ok_or_else(|| anyhow::anyhow!("{filename} doesn't contain a readable driver definition"))?;
    let dest = root.join(filename);
    // Written beside and renamed over, so a download cut short never leaves half a driver file
    // that a later scan would read (`.part` isn't a driver extension, so it's never listed).
    let part = root.join(format!("{filename}.part"));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &dest)?;
    seen().lock().unwrap().remove(&dest);
    Ok(LibraryDriver { meta, path: dest.display().to_string(), source: "library" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_files_take_precedence_across_filename_case() {
        let root = std::env::temp_dir().join(format!("oc-library-{}", uuid::Uuid::new_v4().simple()));
        let mut files = BTreeMap::new();
        for (source, file) in [("library", "reports.c4i"), ("composer", "Reports.c4i"), ("composer", "one.c4i")] {
            let folder = root.join(source);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), "<devicedata><name>Reports</name></devicedata>").unwrap();
            scan(&folder, source, &mut files);
        }
        assert_eq!(files.len(), 2);
        assert_eq!(files["reports.c4i"].source_label(), "the driver library");
        assert_eq!(files["one.c4i"].source_label(), "Composer's driver folder");
        let folder = root.join("library");
        let latest = import_into(&folder, "Reports.c4i", b"<devicedata><name>New</name><agent>true</agent></devicedata>").unwrap();
        assert_eq!(latest.meta.filename, "reports.c4i");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        files.clear();
        scan(&folder, "library", &mut files);
        assert!(files["reports.c4i"].meta.is_agent);
        assert_eq!(std::fs::read_to_string(root.join("composer/Reports.c4i")).unwrap(), "<devicedata><name>Reports</name></devicedata>");
        std::fs::remove_dir_all(root).unwrap();
    }
}
