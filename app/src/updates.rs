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
/// First look shortly after launch (the window and MCP come first), then every few hours.
const FIRST_CHECK: Duration = Duration::from_secs(20);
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
        }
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

/// Compare the running version with the one stored at the last launch and, if it changed (and
/// this isn't a first run), tell the UI so it can show a one-time "updated to vX" notice. The
/// current version is then recorded. Dev builds carry a `+build` suffix that moves every CI
/// build, so this also fires between dev builds — exactly the "did the update land" signal.
pub fn note_version(handle: &AppHandle, app: &std::sync::Arc<crate::state::App>) {
    let current = handle.package_info().version.to_string();
    let previous = app.config().last_seen_version;
    // Record the current version now, so the next launch compares against it.
    if previous.as_deref() != Some(current.as_str()) {
        let cur = current.clone();
        let _ = app.update_config(move |c| c.last_seen_version = Some(cur));
    }
    // Changed since last launch (and not a first run): tell the window so it can show a one-time
    // "updated to vX" notice — after a short delay so the UI has mounted and subscribed.
    if let Some(prev) = previous {
        if prev != current {
            tracing::info!(from = %prev, to = %current, "updated since last launch");
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                app.emit("update-installed", serde_json::json!({ "from": prev, "to": current }));
            });
        }
    }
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
                    notes: u.body.clone().filter(|b| !b.trim().is_empty()),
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
        .header("User-Agent", c4::USER_AGENT)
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
pub fn spawn_auto_check(handle: AppHandle, app: std::sync::Arc<crate::state::App>) {
    if !state(&handle).status().supported {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if app.config().updates.auto_check {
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

    #[test]
    fn channel_follows_build_number() {
        assert_eq!(channel(&v("0.1.0+42")), Channel::Dev);
        assert_eq!(channel(&v("0.1.0")), Channel::Stable);
    }
}
