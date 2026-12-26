//! Self-update: finds a newer build on the release channel this build came from, downloads it
//! in the background and checks its signature, then installs it when the person clicks Restart
//! to update, or on the way out when they quit.
//!
//! Two channels, picked by the running version alone so nothing needs configuring:
//! CI stamps builds of `main` `X.Y.Z+<run number>` and they follow the rolling `dev` release;
//! tagged builds (`X.Y.Z`, no build number) follow the latest published release. Semver ignores
//! build metadata, so dev builds are compared by that number here.
//!
//! What makes an update trustworthy is the minisign signature checked against the key in
//! `tauri.conf.json` (which also covers the version, so an old build can't be passed off as
//! new), not the HTTPS endpoint. Nothing installs without a click or a normal quit, and the app
//! never restarts on its own: a restart drops pending approvals and running agent turns.
//!
//! Background downloads follow `updates.auto_check`: with it off nothing is fetched until a
//! click. A skipped version is never downloaded. The bookkeeping (which version, how far, the
//! verified bytes) is `Pending`, kept free of the network so its transitions are unit-tested.

use std::cmp::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use opencomposer_core::state::App;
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
    /// The last check's or click's error. A background download's goes in `download` instead,
    /// shown quietly in Settings.
    pub error: Option<String>,
    /// The download of `available`, when one was started.
    pub download: Option<Download>,
}

/// A download of an update, as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Download {
    /// Fetching `version`; `total` is unknown until the server sends a length.
    Downloading { version: String, downloaded: u64, total: Option<u64> },
    /// `version` is downloaded and its signature checked: installing needs no network.
    Ready { version: String },
    /// The download of `version` failed; clicking update downloads it again.
    Failed { version: String, error: String },
}

impl Download {
    pub fn version(&self) -> &str {
        match self {
            Self::Downloading { version, .. } | Self::Ready { version } | Self::Failed { version, .. } => version,
        }
    }
}

/// The download's bookkeeping without the network: which version, how far, and the verified
/// bytes with the update they install (`U`: the plugin's `Update`, a stand-in in tests). Every
/// download gets a new generation, so one that was replaced or cancelled can't land.
pub struct Pending<U> {
    generation: u64,
    state: Option<Download>,
    ready: Option<(U, Vec<u8>)>,
}

impl<U> Default for Pending<U> {
    fn default() -> Self {
        Self { generation: 0, state: None, ready: None }
    }
}

impl<U> Pending<U> {
    pub fn state(&self) -> Option<&Download> {
        self.state.as_ref()
    }

    pub fn version(&self) -> Option<&str> {
        self.state.as_ref().map(Download::version)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// A check found `found`; returns the generation of a download to start, if one should.
    /// A different version replaces whatever is pending. Nothing starts for a skipped version,
    /// with automatic checks off, or when this version is already downloading or ready; a
    /// failed one is tried again.
    pub fn on_check(&mut self, found: Option<&str>, skipped: bool, auto: bool) -> Option<u64> {
        // Nothing newer right now (the dev release is recreated at every build, so its
        // latest.json can be missing for a while): keep what is pending.
        let found = found?;
        if skipped || self.version() != Some(found) {
            self.clear();
        }
        if skipped || !auto {
            return None;
        }
        match self.state {
            Some(Download::Downloading { .. } | Download::Ready { .. }) => None,
            None | Some(Download::Failed { .. }) => Some(self.begin(found)),
        }
    }

    /// Start downloading `version`, replacing anything pending.
    pub fn begin(&mut self, version: &str) -> u64 {
        self.generation += 1;
        self.ready = None;
        self.state = Some(Download::Downloading { version: version.into(), downloaded: 0, total: None });
        self.generation
    }

    /// Bytes so far; false if that download was replaced.
    pub fn progress(&mut self, generation: u64, downloaded: u64, total: Option<u64>) -> bool {
        match &mut self.state {
            Some(Download::Downloading { downloaded: d, total: t, .. }) if generation == self.generation => {
                *d = downloaded;
                *t = total;
                true
            }
            _ => false,
        }
    }

    /// A download ended: ready with its verified bytes, or failed. False if it was replaced.
    pub fn finish(&mut self, generation: u64, result: Result<(U, Vec<u8>), String>) -> bool {
        let version = match &self.state {
            Some(Download::Downloading { version, .. }) if generation == self.generation => version.clone(),
            _ => return false,
        };
        self.state = Some(match result {
            Ok(r) => {
                self.ready = Some(r);
                Download::Ready { version }
            }
            Err(error) => Download::Failed { version, error },
        });
        true
    }

    /// The person skipped `version`: drop its download. True if there was one.
    pub fn skip(&mut self, version: &str) -> bool {
        self.version() == Some(version) && self.clear()
    }

    /// Automatic checks were turned off: stop a download in progress. Ready bytes stay, since
    /// installing them needs no network.
    pub fn cancel_download(&mut self) -> bool {
        matches!(self.state, Some(Download::Downloading { .. })) && self.clear()
    }

    /// Drop whatever is pending; true if there was something.
    pub fn clear(&mut self) -> bool {
        self.generation += 1;
        self.ready = None;
        self.state.take().is_some()
    }

    /// The verified bytes to install. Nothing is left pending, so quitting after a click can't
    /// install them a second time.
    pub fn take_ready(&mut self) -> Option<(U, Vec<u8>)> {
        let r = self.ready.take()?;
        self.state = None;
        Some(r)
    }

    /// Installing failed: the bytes are still good, so keep them for another try, unless
    /// something else started meanwhile.
    pub fn put_back(&mut self, version: String, r: (U, Vec<u8>)) {
        if self.state.is_none() {
            self.state = Some(Download::Ready { version });
            self.ready = Some(r);
        }
    }
}

#[derive(Clone, Serialize)]
struct Progress {
    version: String,
    downloaded: u64,
    total: Option<u64>,
}

/// Tauri-managed: the last check's result, the update it found, and its download.
pub struct Updates {
    status: Mutex<UpdateStatus>,
    found: tokio::sync::Mutex<Option<Update>>,
    /// Locked before `status` when both are held.
    pending: Mutex<Pending<Update>>,
    job: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Woken when a download ends or is dropped, for a click waiting on it.
    settled: tokio::sync::Notify,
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
                download: None,
            }),
            found: tokio::sync::Mutex::new(None),
            pending: Mutex::new(Pending::default()),
            job: Mutex::new(None),
            settled: tokio::sync::Notify::new(),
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

    /// Change the pending download and copy its state into the status.
    fn pending<T>(&self, f: impl FnOnce(&mut Pending<Update>) -> T) -> (T, UpdateStatus) {
        let mut p = self.pending.lock().unwrap();
        let out = f(&mut p);
        let download = p.state().cloned();
        let s = self.set(|s| s.download = download);
        (out, s)
    }

    /// Stop the running download task, if any; its result would be ignored anyway.
    fn stop_job(&self) {
        if let Some(job) = self.job.lock().unwrap().take() {
            job.abort();
        }
        self.settled.notify_waiters();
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
    // A download in progress or ready outlives a check that finds nothing for now.
    let keep = matches!(result, Ok(None)) && me.pending.lock().unwrap().state().is_some();
    let s = me.set(|s| {
        s.checking = false;
        s.checked_at = Some(Utc::now());
        match &result {
            Ok(_) if keep => {}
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
        if !keep {
            *found = u;
            follow(handle, found.as_ref());
        }
    }
    drop(found);
    let s = me.status();
    announce(handle, &s);
    s
}

/// Start, keep or drop the background download for the update a check found.
fn follow(handle: &AppHandle, found: Option<&Update>) {
    let me = state(handle);
    let cfg = handle.state::<Arc<App>>().config().updates;
    let version = found.map(|u| u.version.as_str());
    let skipped = version.is_some() && cfg.skipped.as_deref() == version;
    let auto = cfg.auto_check && me.status().supported;
    let ((start, changed), s) = me.pending(|p| {
        let before = p.generation();
        let start = p.on_check(version, skipped, auto);
        (start, p.generation() != before)
    });
    if changed {
        me.stop_job();
    }
    if let (Some(generation), Some(update)) = (start, found) {
        spawn_download(handle, update.clone(), generation);
    }
    if changed {
        announce(handle, &s);
    }
}

/// Download and verify `update` as download `generation`, keeping the bytes in `Pending`.
/// Progress goes to the window as `update-progress` events.
fn spawn_download(handle: &AppHandle, update: Update, generation: u64) {
    let h = handle.clone();
    let task = tauri::async_runtime::spawn(async move {
        let version = update.version.clone();
        tracing::info!(%version, "downloading the update");
        let (mut downloaded, mut sent) = (0u64, 0u64);
        let (hp, v) = (h.clone(), version.clone());
        let result = update
            .download(
                move |chunk, total| {
                    downloaded += chunk as u64;
                    // A few hundred events for a 30 MB download, not thousands.
                    if downloaded - sent >= 128 * 1024 || Some(downloaded) == total {
                        sent = downloaded;
                        let (live, _) = state(&hp).pending(|p| p.progress(generation, downloaded, total));
                        if live {
                            let _ = hp.emit("update-progress", Progress { version: v.clone(), downloaded, total });
                        }
                    }
                },
                || {},
            )
            .await;
        let result = match result {
            Ok(bytes) => {
                tracing::info!(%version, bytes = bytes.len(), "update downloaded and verified");
                Ok((update, bytes))
            }
            Err(e) => {
                let msg = install_error(e);
                tracing::info!(%version, "update download failed: {msg}");
                Err(msg)
            }
        };
        let me = state(&h);
        let (landed, s) = me.pending(|p| p.finish(generation, result));
        if landed {
            announce(&h, &s);
        }
        me.settled.notify_waiters();
    });
    if let Some(old) = state(handle).job.lock().unwrap().replace(task) {
        old.abort();
    }
}

/// The person skipped `version`: stop or drop its download.
pub fn skip(handle: &AppHandle, version: &str) {
    let me = state(handle);
    let (dropped, s) = me.pending(|p| p.skip(version));
    if dropped {
        me.stop_job();
        announce(handle, &s);
    }
}

/// Automatic checks switched: on downloads what the last check found, off stops a background
/// download in progress (not one a click is waiting for).
pub async fn set_auto(handle: &AppHandle, on: bool) {
    let me = state(handle);
    if on {
        let found = me.found.lock().await;
        follow(handle, found.as_ref());
    } else if !me.status().installing {
        let (dropped, s) = me.pending(|p| p.cancel_download());
        if dropped {
            me.stop_job();
            announce(handle, &s);
        }
    }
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

/// Install the update the last check found and restart into it: from the bytes downloaded in
/// the background when they are ready, otherwise downloading now with progress. On Windows the
/// installer takes over and closes the app itself.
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

    let (update, bytes) = match verified(handle, &update).await {
        Ok(r) => r,
        Err(msg) => return Err(fail(handle, msg)),
    };
    let version = update.version.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let r = update.install(&bytes).map_err(install_error);
        (r, update, bytes)
    })
    .await;
    match result {
        Ok((Ok(()), _, _)) => {
            tracing::info!("installed openComposer {version}; restarting");
            handle.restart()
        }
        Ok((Err(msg), update, bytes)) => {
            me.pending(|p| p.put_back(version, (update, bytes)));
            Err(fail(handle, msg))
        }
        Err(e) => Err(fail(handle, format!("The update couldn't be installed: {e}"))),
    }
}

/// The verified bytes for `update`: the background download's, or the one running for it
/// waited for, or a download started now.
async fn verified(handle: &AppHandle, update: &Update) -> Result<(Update, Vec<u8>), String> {
    enum Step {
        Take(Update, Vec<u8>),
        Wait(u64),
        Start(u64),
        Fail(String),
    }
    let me = state(handle);
    let mut waiting: Option<u64> = None;
    loop {
        // Made before looking, so a download that ends in between still wakes it.
        let settled = me.settled.notified();
        let (step, s) = me.pending(|p| {
            let same = p.version() == Some(update.version.as_str());
            match p.state().cloned() {
                Some(Download::Ready { .. }) if same => match p.take_ready() {
                    Some((u, b)) => Step::Take(u, b),
                    None => Step::Start(p.begin(&update.version)),
                },
                Some(Download::Downloading { .. }) if same => Step::Wait(p.generation()),
                Some(Download::Failed { error, .. }) if same && waiting == Some(p.generation()) => Step::Fail(error),
                _ if waiting.is_some() => Step::Fail("The update changed while it was downloading. Check for updates and try again.".into()),
                _ => Step::Start(p.begin(&update.version)),
            }
        });
        match step {
            Step::Take(u, b) => return Ok((u, b)),
            Step::Fail(msg) => return Err(msg),
            Step::Wait(generation) => waiting = Some(generation),
            Step::Start(generation) => {
                waiting = Some(generation);
                announce(handle, &s);
                spawn_download(handle, update.clone(), generation);
            }
        }
        settled.await;
    }
}

fn fail(handle: &AppHandle, msg: String) -> String {
    announce(
        handle,
        &state(handle).set(|s| {
            s.installing = false;
            s.error = Some(msg.clone());
        }),
    );
    msg
}

fn install_error(e: UpdaterError) -> String {
    match e {
        UpdaterError::AuthenticationFailed => "Installing the update needs an administrator password; it was cancelled.".to_string(),
        UpdaterError::Minisign(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => "The download didn't match openComposer's signing key, so it wasn't installed.".to_string(),
        e => format!("The update couldn't be installed: {e}"),
    }
}

/// On a normal quit, install an update downloaded in the background so the next launch opens
/// it (`updates.install_on_quit`). Called from `RunEvent::Exit`, once the window is closed.
/// Never relaunches the app: on Windows the installer runs without its restart flag (`/R`) and
/// the plugin ends this process; on macOS and Linux the app is replaced in place.
pub fn install_on_quit(handle: &AppHandle, enabled: bool) {
    let Some(me) = handle.try_state::<Updates>() else { return };
    if !enabled {
        return;
    }
    let Some((update, bytes)) = me.pending.lock().unwrap().take_ready() else { return };
    tracing::info!(version = %update.version, "installing the downloaded update on quit");
    match update.restart_after_install(false).install(&bytes) {
        Ok(()) => tracing::info!("update installed; the next launch opens it"),
        Err(e) => tracing::warn!("couldn't install the update on quit: {}", install_error(e)),
    }
}

/// Background checks while `updates.auto_check` is on; each one that finds a version downloads
/// it (see `follow`). Installing still waits for a click or a quit: a restart drops pending
/// approvals and running agent turns.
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

    /// The update a download installs, as `Pending` sees it: just its version here.
    type P = Pending<&'static str>;

    fn ready(p: &P) -> Option<&str> {
        match p.state() {
            Some(Download::Ready { version }) => Some(version.as_str()),
            _ => None,
        }
    }

    #[test]
    fn a_check_downloads_a_new_version_once() {
        let mut p = P::default();
        let g = p.on_check(Some("0.4.0"), false, true).expect("starts a download");
        assert_eq!(p.version(), Some("0.4.0"));
        // Checks while it downloads, and after it's ready, don't start another.
        assert_eq!(p.on_check(Some("0.4.0"), false, true), None);
        assert!(p.progress(g, 1000, Some(4000)));
        assert_eq!(p.state(), Some(&Download::Downloading { version: "0.4.0".into(), downloaded: 1000, total: Some(4000) }));
        assert!(p.finish(g, Ok(("0.4.0", vec![1, 2, 3]))));
        assert_eq!(ready(&p), Some("0.4.0"));
        assert_eq!(p.on_check(Some("0.4.0"), false, true), None);
        assert_eq!(ready(&p), Some("0.4.0"));
    }

    #[test]
    fn a_newer_version_replaces_the_pending_one() {
        let mut p = P::default();
        let old = p.on_check(Some("0.4.0"), false, true).unwrap();
        let new = p.on_check(Some("0.4.1"), false, true).expect("downloads the newer one");
        assert_ne!(old, new);
        // The replaced download can't report progress or land.
        assert!(!p.progress(old, 10, None));
        assert!(!p.finish(old, Ok(("0.4.0", vec![0]))));
        assert!(p.finish(new, Ok(("0.4.1", vec![1]))));
        assert_eq!(ready(&p), Some("0.4.1"));
        // A newer one again drops the ready bytes too.
        p.on_check(Some("0.4.2"), false, true).unwrap();
        assert_eq!(p.take_ready(), None);
    }

    #[test]
    fn skipped_versions_are_never_downloaded() {
        let mut p = P::default();
        assert_eq!(p.on_check(Some("0.4.0"), true, true), None);
        assert_eq!(p.state(), None);
        // Skipping what is pending drops it, downloading or ready.
        let g = p.on_check(Some("0.4.1"), false, true).unwrap();
        assert!(!p.skip("0.4.0"));
        assert!(p.skip("0.4.1"));
        assert!(!p.finish(g, Ok(("0.4.1", vec![1]))));
        let g = p.on_check(Some("0.4.2"), false, true).unwrap();
        p.finish(g, Ok(("0.4.2", vec![1])));
        assert_eq!(p.on_check(Some("0.4.2"), true, true), None);
        assert_eq!(p.take_ready(), None);
        // A newer version that is skipped replaces an older pending one but isn't fetched.
        let g = p.on_check(Some("0.4.3"), false, true).unwrap();
        p.finish(g, Ok(("0.4.3", vec![1])));
        assert_eq!(p.on_check(Some("0.4.4"), true, true), None);
        assert_eq!(p.state(), None);
    }

    #[test]
    fn nothing_new_is_fetched_with_automatic_checks_off() {
        let mut p = P::default();
        assert_eq!(p.on_check(Some("0.4.0"), false, false), None);
        assert_eq!(p.state(), None);
        // Ready bytes stay when it's turned off: installing them needs no network.
        let g = p.on_check(Some("0.4.0"), false, true).unwrap();
        p.finish(g, Ok(("0.4.0", vec![1])));
        assert_eq!(p.on_check(Some("0.4.0"), false, false), None);
        assert!(!p.cancel_download());
        assert_eq!(ready(&p), Some("0.4.0"));
        // A download in progress stops.
        let g = p.on_check(Some("0.4.1"), false, true).unwrap();
        assert!(p.cancel_download());
        assert!(!p.finish(g, Ok(("0.4.1", vec![1]))));
        assert_eq!(p.state(), None);
    }

    #[test]
    fn a_failed_download_is_tried_again() {
        let mut p = P::default();
        let g = p.on_check(Some("0.4.0"), false, true).unwrap();
        assert!(p.finish(g, Err("offline".into())));
        assert_eq!(p.state(), Some(&Download::Failed { version: "0.4.0".into(), error: "offline".into() }));
        assert_eq!(p.take_ready(), None);
        // The next check (or a click, through `begin`) downloads it again.
        let again = p.on_check(Some("0.4.0"), false, true).expect("retries");
        assert!(again > g);
    }

    #[test]
    fn a_check_that_finds_nothing_keeps_the_pending_download() {
        let mut p = P::default();
        let g = p.on_check(Some("0.4.0"), false, true).unwrap();
        assert_eq!(p.on_check(None, false, true), None);
        assert!(p.finish(g, Ok(("0.4.0", vec![1]))));
        assert_eq!(p.on_check(None, false, true), None);
        assert_eq!(ready(&p), Some("0.4.0"));
    }

    #[test]
    fn ready_bytes_install_once() {
        let mut p = P::default();
        let g = p.on_check(Some("0.4.0"), false, true).unwrap();
        p.finish(g, Ok(("0.4.0", vec![7])));
        assert_eq!(p.take_ready(), Some(("0.4.0", vec![7])));
        // Nothing left for the quit hook after a click installed them.
        assert_eq!(p.take_ready(), None);
        assert_eq!(p.state(), None);
        // A failed install keeps them for another try.
        p.put_back("0.4.0".into(), ("0.4.0", vec![7]));
        assert_eq!(ready(&p), Some("0.4.0"));
        assert_eq!(p.take_ready(), Some(("0.4.0", vec![7])));
    }

    #[test]
    fn channel_follows_build_number() {
        assert_eq!(channel(&v("0.1.0+42")), Channel::Dev);
        assert_eq!(channel(&v("0.1.0")), Channel::Stable);
    }
}
