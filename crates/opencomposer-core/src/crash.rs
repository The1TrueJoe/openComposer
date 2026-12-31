//! Crash records: a panic in the backend, or an error the window caught, written to `crashes/`
//! in the data dir with the same anonymizer "Report a bug" uses, so the next launch can offer to
//! report it. Nothing is sent from here; the person reads the record and files it themselves.
//!
//! Not a crash reporter service: no minidumps, no upload, no stack walking of native frames.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::bugreport;
use crate::config::Paths;

/// Log lines kept with a record: enough to see what led up to it.
const LOG_LINES: usize = 200;
/// Records kept on disk, newest first; older ones are deleted when a new one is written.
const KEEP: usize = 10;
/// The marker file for "don't ask again".
const NEVER_ASK: &str = "never-ask";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CrashSource {
    /// A Rust panic.
    Backend,
    /// An error the window's error boundary caught.
    Ui,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrashRecord {
    /// The file stem, `crash-<unix ms>`.
    pub id: String,
    pub at: DateTime<Utc>,
    pub source: CrashSource,
    /// Already anonymized.
    pub message: String,
    /// `crates/x/src/y.rs:12:5` for a panic; the first frame of the stack for a window error.
    pub location: Option<String>,
    pub thread: Option<String>,
    pub version: String,
    pub os: String,
    /// The same crash seen again before it was offered.
    #[serde(default = "one")]
    pub count: u32,
    /// The whole record as the person will read and attach it, anonymized.
    pub text: String,
    /// Shown to the person once; never offered again.
    #[serde(default)]
    pub offered: bool,
}

fn one() -> u32 {
    1
}

struct Ctx {
    dir: PathBuf,
    config: PathBuf,
    logs: PathBuf,
    started: DateTime<Utc>,
}

static CTX: OnceLock<Ctx> = OnceLock::new();
static VERSION: OnceLock<String> = OnceLock::new();
static OS: OnceLock<String> = OnceLock::new();
static HOST: OnceLock<Option<String>> = OnceLock::new();

fn version() -> String {
    VERSION.get().cloned().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

fn os() -> String {
    OS.get_or_init(bugreport::os_description).clone()
}

fn host() -> Option<String> {
    HOST.get_or_init(bugreport::hostname).clone()
}

/// The folder records live in.
pub fn dir(paths: &Paths) -> PathBuf {
    paths.data.join("crashes")
}

/// Record every panic from here on. Chains to the hook already set, so the log line and the
/// default stderr message still happen. The OS name and host name are looked up now, on a thread
/// of their own, so the hook doesn't start processes while something is going wrong.
pub fn install(paths: &Paths) {
    let ctx = Ctx {
        dir: dir(paths),
        config: paths.config(),
        logs: paths.logs(),
        started: Utc::now(),
    };
    if CTX.set(ctx).is_err() {
        return;
    }
    std::thread::spawn(|| {
        os();
        host();
    });
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic with a non-text payload".into());
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        if let Some(ctx) = CTX.get() {
            let _ = write(ctx, CrashSource::Backend, &message, location, Some(thread), None);
        }
    }));
}

/// The app's bundle version, which CI stamps on dev builds; panics before this use the crate's.
pub fn set_version(v: &str) {
    let _ = VERSION.set(v.to_string());
}

/// An error the window caught: its message, the JavaScript stack and React's component stack.
pub fn record_ui(message: &str, stack: Option<&str>, component_stack: Option<&str>) -> Option<CrashRecord> {
    let ctx = CTX.get()?;
    let location = stack.and_then(first_frame);
    let mut detail = String::new();
    if let Some(s) = stack.filter(|s| !s.trim().is_empty()) {
        detail.push_str("\n## Stack\n");
        detail.push_str(s.trim_end());
        detail.push('\n');
    }
    if let Some(s) = component_stack.filter(|s| !s.trim().is_empty()) {
        detail.push_str("\n## Components\n");
        detail.push_str(s.trim_matches('\n'));
        detail.push('\n');
    }
    write(ctx, CrashSource::Ui, message, location, None, Some(detail.as_str())).ok()
}

/// The first line of a JavaScript stack that names a place (`at f (file:1:2)` or `f@file:1:2`).
fn first_frame(stack: &str) -> Option<String> {
    stack
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("at ") || l.contains('@'))
        .map(|l| l.trim_start_matches("at ").to_string())
}

/// The part of the config the anonymizer needs (not `Config`, whose default makes a new token).
#[derive(Default, Deserialize)]
struct Saved {
    #[serde(default)]
    directors: Vec<c4_site::Site>,
}

fn write(
    ctx: &Ctx,
    source: CrashSource,
    message: &str,
    location: Option<String>,
    thread: Option<String>,
    detail: Option<&str>,
) -> std::io::Result<CrashRecord> {
    // Read without `Config::load`: that keeps a copy of a config that doesn't parse, which is
    // not something to do from inside a panic. A missing or unreadable config only means the
    // names it holds aren't known; the patterns still apply.
    let saved: Saved = std::fs::read(&ctx.config)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut r = bugreport::redactor(&saved.directors, host());
    let version = version();
    let os = os();
    let message = r.apply(message.trim());
    let location = location.map(|l| r.apply(&l));
    let now = Utc::now();

    std::fs::create_dir_all(&ctx.dir)?;
    // The same crash again before anyone saw the first: one record, counted.
    if let Some(mut same) = list(&ctx.dir)
        .into_iter()
        .find(|c| !c.offered && c.source == source && c.message == message && c.location == location)
    {
        same.count += 1;
        same.at = now;
        save(&ctx.dir, &same)?;
        return Ok(same);
    }

    let what = match source {
        CrashSource::Backend => "openComposer stopped on an error in its backend (a panic).",
        CrashSource::Ui => "openComposer's window hit an error it couldn't recover from.",
    };
    let mut text = format!(
        "openComposer {version}\n{os}\n\n## Crash\n{what}\nWhen: {}\nMessage: {message}\n",
        now.format("%Y-%m-%d %H:%M:%S UTC")
    );
    if let Some(l) = &location {
        text.push_str(&format!("Where: {l}\n"));
    }
    if let Some(t) = &thread {
        text.push_str(&format!("Thread: {t}\n"));
    }
    if let Some(d) = detail {
        text.push_str(d);
    }
    text.push_str("\n## App log (last lines)\n");
    text.push_str(&bugreport::log_tail_in(&ctx.logs, LOG_LINES));
    text.push('\n');
    let text = r.apply(&text);

    let ms = now.timestamp_millis();
    let mut id = format!("crash-{ms}");
    // Two in the same millisecond (two threads panicking together) each get their own file.
    let mut n = 1;
    while ctx.dir.join(format!("{id}.json")).exists() {
        id = format!("crash-{ms}-{n}");
        n += 1;
    }
    let record = CrashRecord { id, at: now, source, message, location, thread, version, os, count: 1, text, offered: false };
    save(&ctx.dir, &record)?;
    prune(&ctx.dir);
    Ok(record)
}

fn save(dir: &Path, c: &CrashRecord) -> std::io::Result<()> {
    let path = dir.join(format!("{}.json", c.id));
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(c).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, &path)
}

/// Every record in `dir`, newest first. Files that don't parse are skipped, not deleted.
fn list(dir: &Path) -> Vec<CrashRecord> {
    let mut v: Vec<CrashRecord> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.at.cmp(&a.at));
    v
}

fn prune(dir: &Path) {
    for old in list(dir).into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(dir.join(format!("{}.json", old.id)));
    }
}

/// Records to offer now: not offered yet and written before this launch, newest first. Empty
/// once the person said not to ask again.
pub fn pending(paths: &Paths) -> Vec<CrashRecord> {
    let dir = dir(paths);
    if dir.join(NEVER_ASK).exists() {
        return vec![];
    }
    let started = CTX.get().map(|c| c.started).unwrap_or_else(Utc::now);
    list(&dir).into_iter().filter(|c| !c.offered && c.at < started).collect()
}

/// Mark records as offered, so each is put to the person once.
pub fn mark_offered(paths: &Paths, ids: &[String]) -> std::io::Result<()> {
    let dir = dir(paths);
    for mut c in list(&dir).into_iter().filter(|c| ids.contains(&c.id)) {
        c.offered = true;
        save(&dir, &c)?;
    }
    Ok(())
}

/// Whether the next launch asks about crashes.
pub fn asks(paths: &Paths) -> bool {
    !dir(paths).join(NEVER_ASK).exists()
}

pub fn set_asks(paths: &Paths, ask: bool) -> std::io::Result<()> {
    let dir = dir(paths);
    std::fs::create_dir_all(&dir)?;
    let marker = dir.join(NEVER_ASK);
    if ask {
        match std::fs::remove_file(marker) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        std::fs::write(marker, b"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(root: &Path) -> Ctx {
        std::fs::create_dir_all(root.join("logs")).unwrap();
        std::fs::write(
            root.join("logs").join("openComposer.log.2026-12-31"),
            "INFO connected to 192.168.1.20:5021\nWARN token=abc123secret refused\n",
        )
        .unwrap();
        Ctx {
            dir: root.join("crashes"),
            config: root.join("config.json"),
            logs: root.join("logs"),
            started: Utc::now(),
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oc-crash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_record_is_anonymized() {
        let root = tmp("anon");
        let c = ctx(&root);
        let r = write(&c, CrashSource::Backend, "lost 10.0.0.7 for joe@example.com", Some("src/a.rs:1:2".into()), Some("main".into()), None)
            .unwrap();
        assert_eq!(r.message, "lost <ip-1> for <email-1>");
        assert!(r.text.contains("<ip-2>:5021") && r.text.contains("token=<removed>"), "{}", r.text);
        assert!(!r.text.contains("192.168.1.20") && !r.text.contains("abc123secret"), "{}", r.text);
        assert!(r.text.contains("Where: src/a.rs:1:2") && r.text.contains("Thread: main"), "{}", r.text);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_same_crash_is_counted_not_repeated() {
        let root = tmp("same");
        let c = ctx(&root);
        let a = write(&c, CrashSource::Ui, "x is undefined", Some("f (app.js:1:2)".into()), None, None).unwrap();
        let b = write(&c, CrashSource::Ui, "x is undefined", Some("f (app.js:1:2)".into()), None, None).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(b.count, 2);
        assert_eq!(list(&c.dir).len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn old_records_are_pruned() {
        let root = tmp("prune");
        let c = ctx(&root);
        for i in 0..(KEEP + 3) {
            write(&c, CrashSource::Backend, &format!("panic {i}"), None, None, None).unwrap();
        }
        assert_eq!(list(&c.dir).len(), KEEP);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn javascript_frames() {
        assert_eq!(first_frame("TypeError: x\n    at Tree (index.js:3:9)\n    at div"), Some("Tree (index.js:3:9)".into()));
        assert_eq!(first_frame("Tree@index.js:3:9\n"), Some("Tree@index.js:3:9".into()));
        assert_eq!(first_frame("no frames"), None);
    }
}
