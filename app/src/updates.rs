//! Self-update: finds a newer build on the release channel this build came from, and on the
//! person's click downloads it, checks its signature and restarts into it.
//!
//! Two channels, picked by the running version alone so nothing needs configuring:
//! CI stamps builds of `main` `X.Y.Z+<run number>` and they follow the rolling `dev` release;
//! tagged builds (`X.Y.Z`, no build number) follow the latest published release. Semver ignores
//! build metadata, so dev builds are compared by that number here.
//!
//! What makes an update trustworthy is the minisign signature checked against the key in
//! `tauri.conf.json` (which also covers the version, so an old build can't be passed off as
//! new), not the HTTPS endpoint. Nothing installs without a click.

use std::cmp::Ordering;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use semver::{BuildMetadata, Version};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};

const REPO: &str = "https://github.com/The1TrueJoe/openComposer";
/// The window checks at launch; this is the fallback if it didn't (then every few hours).
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// Release notes, one `## X.Y.Z — date` section per release (plus `## Unreleased`), built in so
/// "What's new" works offline and covers every version skipped past.
const CHANGELOG: &str = include_str!("../../CHANGELOG.md");
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Dev,
    Stable,
}

pub fn channel(v: &Version) -> Channel {
    if v.build.is_empty() { Channel::Stable } else { Channel::Dev }
}

fn endpoint(c: Channel) -> String {
    match c {
        Channel::Dev => format!("{REPO}/releases/download/dev/latest.json"),
        // `latest` skips drafts and pre-releases: a tag is offered once it's published by hand.
        Channel::Stable => format!("{REPO}/releases/latest/download/latest.json"),
    }
}

/// Whether `remote` should replace `current`: a higher version, or the same version with a
/// higher build number (dev builds of one version differ only there).
pub fn is_newer(current: &Version, remote: &Version) -> bool {
    let bare = |v: &Version| Version { build: BuildMetadata::EMPTY, ..v.clone() };
    let build = |v: &Version| v.build.as_str().parse::<u64>().unwrap_or(0);
    match bare(remote).cmp(&bare(current)) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => build(remote) > build(current),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Available {
    pub version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

/// One release's section of CHANGELOG.md.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseNotes {
    /// `X.Y.Z`, or `Unreleased` for changes on main since the last release.
    pub version: String,
    pub date: Option<String>,
    /// Markdown.
    pub notes: String,
}

/// Every section of the changelog, newest first, empty ones left out.
pub fn changelog(text: &str) -> Vec<ReleaseNotes> {
    let mut out: Vec<ReleaseNotes> = vec![];
    let mut cur: Option<(String, Option<String>, Vec<&str>)> = None;
    let flush = |cur: Option<(String, Option<String>, Vec<&str>)>, out: &mut Vec<ReleaseNotes>| {
        if let Some((version, date, lines)) = cur {
            let notes = lines.join("\n").trim().to_string();
            if !notes.is_empty() {
                out.push(ReleaseNotes { version, date, notes });
            }
        }
    };
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            flush(cur.take(), &mut out);
            let (version, date) = match h.split_once(" — ").or_else(|| h.split_once(" - ")) {
                Some((v, d)) => (v.trim(), Some(d.trim().to_string())),
                None => (h.trim(), None),
            };
            cur = Some((version.trim_start_matches('v').to_string(), date, vec![]));
        } else if let Some((_, _, lines)) = cur.as_mut() {
            lines.push(line);
        }
    }
    flush(cur, &mut out);
    out
}

/// The notes to show after moving from `from` to `to`: each release after `from` up to `to`,
/// newest first, and for a dev build (`+build`) the unreleased changes on top.
pub fn notes_between(all: &[ReleaseNotes], from: &Version, to: &Version) -> Vec<ReleaseNotes> {
    let bare = |v: &Version| Version { build: BuildMetadata::EMPTY, pre: semver::Prerelease::EMPTY, ..v.clone() };
    let (from, dev, to) = (bare(from), !to.build.is_empty(), bare(to));
    let mut out: Vec<ReleaseNotes> = all
        .iter()
        .filter(|r| Version::parse(&r.version).is_ok_and(|v| v > from && v <= to))
        .cloned()
        .collect();
    out.sort_by(|a, b| Version::parse(&b.version).unwrap().cmp(&Version::parse(&a.version).unwrap()));
    if dev {
        if let Some(u) = all.iter().find(|r| r.version.eq_ignore_ascii_case("unreleased")) {
            out.insert(0, u.clone());
        }
    }
    out
}

/// The notes an update carries, without what isn't news: the install instructions GitHub
/// release pages end with, and the "Built from <sha>." older manifests carried.
pub fn clean_notes(body: &str) -> Option<String> {
    let mut text = body.replace("\r\n", "\n");
    if let Some(i) = text.find("\n---\n").filter(|&i| text[i..].contains("Unsigned builds")) {
        text.truncate(i);
    }
    if let Some(i) = text.find("Unsigned builds.") {
        text.truncate(i);
    }
    let text = text.trim();
    let built_from = text.strip_prefix("Built from ").is_some_and(|r| {
        let r = r.trim_end_matches('.');
        r.len() >= 7 && r.chars().all(|c| c.is_ascii_hexdigit())
    });
    (!text.is_empty() && !built_from).then(|| text.to_string())
}

/// Shown once after an update landed: which versions, and what changed in between.
#[derive(Clone, Debug, Serialize)]
pub struct WhatsNew {
    pub from: String,
    pub to: String,
    pub releases: Vec<ReleaseNotes>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub channel: Channel,
    /// False for development builds (`tauri dev`, `cargo run`): those update by rebuilding.
    pub supported: bool,
    pub checking: bool,
    pub installing: bool,
    pub available: Option<Available>,
    pub checked_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

/// Tauri-managed: the last check's result, and the update it found, ready to install.
pub struct Updates {
    status: Mutex<UpdateStatus>,
    found: tokio::sync::Mutex<Option<Update>>,
    whats_new: Mutex<Option<WhatsNew>>,
}

impl Updates {
    pub fn new(handle: &AppHandle) -> Self {
        let current = handle.package_info().version.clone();
        Self {
            status: Mutex::new(UpdateStatus {
                current: current.to_string(),
                channel: channel(&current),
                supported: !cfg!(debug_assertions),
                checking: false,
                installing: false,
                available: None,
                checked_at: None,
                error: None,
            }),
            found: tokio::sync::Mutex::new(None),
            whats_new: Mutex::new(None),
        }
    }

    /// What changed since the last launch's version, until the window dismisses it.
    pub fn whats_new(&self) -> Option<WhatsNew> {
        self.whats_new.lock().unwrap().clone()
    }

    pub fn dismiss_whats_new(&self) {
        *self.whats_new.lock().unwrap() = None;
    }

    pub fn status(&self) -> UpdateStatus {
        self.status.lock().unwrap().clone()
    }

    fn set(&self, f: impl FnOnce(&mut UpdateStatus)) -> UpdateStatus {
        let mut s = self.status.lock().unwrap();
        f(&mut s);
        s.clone()
    }
}

fn state(handle: &AppHandle) -> &Updates {
    handle.state::<Updates>().inner()
}

fn announce(handle: &AppHandle, s: &UpdateStatus) {
    let _ = handle.emit("update", s);
}

/// Compare the running version with the one stored at the last launch and, if it went up (and
/// this isn't a first run), keep the notes in between for the window's one-time "What's new".
/// The current version is then recorded. Dev builds carry a `+build` suffix that moves every CI
/// build, so this also fires between dev builds.
pub fn note_version(handle: &AppHandle, app: &std::sync::Arc<opencomposer_core::state::App>) {
    let current = handle.package_info().version.clone();
    let previous = app.config().last_seen_version;
    if previous.as_deref() != Some(current.to_string().as_str()) {
        let cur = current.to_string();
        let _ = app.update_config(move |c| c.last_seen_version = Some(cur));
    }
    let Some(prev) = previous.and_then(|p| Version::parse(&p).ok()) else { return };
    if !is_newer(&prev, &current) {
        return;
    }
    tracing::info!(from = %prev, to = %current, "updated since last launch");
    let releases = notes_between(&changelog(CHANGELOG), &prev, &current);
    *state(handle).whats_new.lock().unwrap() =
        Some(WhatsNew { from: prev.to_string(), to: current.to_string(), releases });
}

/// Look for a newer build; the result is also sent to the window as an `update` event.
pub async fn check(handle: &AppHandle) -> UpdateStatus {
    let me = state(handle);
    let s = me.set(|s| {
        s.checking = true;
        s.error = None;
    });
    announce(handle, &s);

    let result = find(handle, s.channel).await;
    let mut found = me.found.lock().await;
    let s = me.set(|s| {
        s.checking = false;
        s.checked_at = Some(Utc::now());
        match &result {
            Ok(u) => {
                s.available = u.as_ref().map(|u| Available {
                    version: u.version.clone(),
                    notes: u.body.as_deref().and_then(clean_notes),
                    date: u.raw_json.get("pub_date").and_then(|d| d.as_str()).map(String::from),
                });
            }
            Err(e) => s.error = Some(e.clone()),
        }
    });
    if let Ok(u) = result {
        *found = u;
    }
    drop(found);
    announce(handle, &s);
    s
}

async fn find(handle: &AppHandle, c: Channel) -> Result<Option<Update>, String> {
    let url = endpoint(c).parse().map_err(|e| format!("bad update address: {e}"))?;
    let updater = handle
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .version_comparator(|current, remote| is_newer(&current, &remote.version))
        .header("User-Agent", opencomposer_core::USER_AGENT)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    match updater.check().await {
        Ok(u) => Ok(u),
        // No latest.json: the dev release is between builds (it's recreated at every commit),
        // or nothing is published on this channel yet. Nothing to install either way.
        Err(UpdaterError::ReleaseNotFound) => Ok(None),
        Err(UpdaterError::TargetsNotFound(_)) | Err(UpdaterError::TargetNotFound(_)) => {
            Err("The newest release has no build for this computer yet; try again later.".into())
        }
        Err(e) => Err(format!("Couldn't check for updates: {e}")),
    }
}

/// Download, verify and install the update the last check found, then restart into it.
/// On Windows the installer takes over and closes the app itself.
pub async fn install(handle: &AppHandle) -> Result<(), String> {
    let me = state(handle);
    let found = me.found.lock().await;
    let Some(update) = found.clone() else {
        return Err("No update to install: check for updates first.".into());
    };
    drop(found);
    if me.status().installing {
        return Err("The update is already being installed.".into());
    }
    announce(handle, &me.set(|s| s.installing = true));

    let mut downloaded = 0u64;
    let mut sent = 0u64;
    let h = handle.clone();
    let result = update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                // A few hundred events for a 30 MB download, not thousands.
                if downloaded - sent >= 128 * 1024 || Some(downloaded) == total {
                    sent = downloaded;
                    let _ = h.emit("update-progress", Progress { downloaded, total });
                }
            },
            || {},
        )
        .await;
    match result {
        Ok(()) => {
            tracing::info!("installed openComposer {}; restarting", update.version);
            handle.restart()
        }
        Err(e) => {
            let msg = match e {
                UpdaterError::AuthenticationFailed => "Installing the update needs an administrator password; it was cancelled.".to_string(),
                UpdaterError::Minisign(_)
                | UpdaterError::SignatureUtf8(_)
                | UpdaterError::Base64(_)
                | UpdaterError::SignedVersionMismatch { .. }
                | UpdaterError::MissingSignedVersion => {
                    "The download didn't match openComposer's signing key, so it wasn't installed.".to_string()
                }
                e => format!("The update couldn't be installed: {e}"),
            };
            announce(handle, &me.set(|s| {
                s.installing = false;
                s.error = Some(msg.clone());
            }));
            Err(msg)
        }
    }
}

/// Background checks while `updates.auto_check` is on. Installing still waits for a click:
/// a restart drops pending approvals and running agent turns.
pub fn spawn_auto_check(handle: AppHandle, app: std::sync::Arc<opencomposer_core::state::App>) {
    if !state(&handle).status().supported {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            // The window's launch check usually got there first.
            let fresh = state(&handle).status().checked_at.is_some_and(|t| Utc::now() - t < chrono::Duration::minutes(10));
            if app.config().updates.auto_check && !fresh {
                let s = check(&handle).await;
                if let Some(e) = s.error {
                    tracing::info!("update check: {e}");
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn dev_builds_compare_by_build_number() {
        assert!(is_newer(&v("0.1.0+41"), &v("0.1.0+42")));
        assert!(is_newer(&v("0.1.0+9"), &v("0.1.0+10")));
        assert!(!is_newer(&v("0.1.0+42"), &v("0.1.0+42")));
        assert!(!is_newer(&v("0.1.0+42"), &v("0.1.0+41")));
    }

    #[test]
    fn version_wins_over_build_number() {
        assert!(is_newer(&v("0.1.0+900"), &v("0.2.0+1")));
        assert!(!is_newer(&v("0.2.0+1"), &v("0.1.0+900")));
        assert!(is_newer(&v("0.1.0"), &v("0.1.1")));
        assert!(!is_newer(&v("0.1.0"), &v("0.1.0")));
    }

    const SAMPLE: &str = "# Changelog\n\nIntro.\n\n## Unreleased\n\n- Coming.\n\n## 0.3.11 — 2026-12-13\n\n### Rooms\n- Navigator.\n\n## 0.3.10 - 2026-12-09\n- Faster.\n\n## 0.3.9\n\n";

    #[test]
    fn changelog_sections_parse_with_or_without_dates() {
        let all = changelog(SAMPLE);
        let names: Vec<_> = all.iter().map(|r| (r.version.as_str(), r.date.as_deref())).collect();
        // 0.3.9 has no notes, so it isn't listed.
        assert_eq!(names, [("Unreleased", None), ("0.3.11", Some("2026-12-13")), ("0.3.10", Some("2026-12-09"))]);
        assert_eq!(all[1].notes, "### Rooms\n- Navigator.");
    }

    #[test]
    fn whats_new_covers_every_release_skipped_past() {
        let all = changelog(SAMPLE);
        let vs = |r: Vec<ReleaseNotes>| r.into_iter().map(|r| r.version).collect::<Vec<_>>();
        assert_eq!(vs(notes_between(&all, &v("0.3.9"), &v("0.3.11"))), ["0.3.11", "0.3.10"]);
        assert_eq!(vs(notes_between(&all, &v("0.3.10"), &v("0.3.11"))), ["0.3.11"]);
        // Dev builds add what's on main since the release.
        assert_eq!(vs(notes_between(&all, &v("0.3.11+40"), &v("0.3.11+41"))), ["Unreleased"]);
        assert_eq!(vs(notes_between(&all, &v("0.3.10+3"), &v("0.3.11+41"))), ["Unreleased", "0.3.11"]);
    }

    #[test]
    fn update_notes_drop_the_install_footer_and_bare_build_lines() {
        let body = "### Rooms\n- Navigator.\n\n---\n\nUnsigned builds. macOS: Open Anyway.";
        assert_eq!(clean_notes(body).as_deref(), Some("### Rooms\n- Navigator."));
        assert_eq!(clean_notes("Unsigned builds. macOS: Open Anyway."), None);
        assert_eq!(clean_notes("Built from 601d7ff1c1ee7c28d436821bc0800cfc194b92ad."), None);
        assert_eq!(clean_notes("Built the navigator."), Some("Built the navigator.".into()));
    }

    /// The release workflow refuses a tag without notes; this catches it before the tag.
    #[test]
    fn this_version_has_release_notes() {
        let all = changelog(CHANGELOG);
        let me = env!("CARGO_PKG_VERSION");
        assert!(all.iter().any(|r| r.version == me), "CHANGELOG.md has no notes for {me}: add a `## {me} — date` section");
    }

    #[test]
    fn channel_follows_build_number() {
        assert_eq!(channel(&v("0.1.0+42")), Channel::Dev);
        assert_eq!(channel(&v("0.1.0")), Channel::Stable);
    }
}
