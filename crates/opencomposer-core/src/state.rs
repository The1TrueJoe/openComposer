//! Shared application state: settings, the client identity, live Director sessions,
//! approvals and the activity log. Tauri commands, the MCP server and the agent all
//! hold an `Arc<App>`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use c4_ops::snapshot::Snapshot;
use c4_project::catalog::Catalog;
use c4_director::Director;
use c4_project::Names;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::approvals::Approvals;
use crate::certs::{self, StoredIdentity};
use crate::config::{Config, Paths};
use c4_site::Site;

type Emitter = Box<dyn Fn(&str, serde_json::Value) + Send + Sync>;
type SharedEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

const LIVE_EVENTS_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// How often a session in use re-reads its project in the background, to notice changes made
/// elsewhere (Composer, a touchscreen, another openComposer). Polled because Director sends no
/// event when the project changes; variables, driver output and agent messages are pushed.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// A session nobody has read from for this long isn't watched: no Uploads while idle.
const WATCH_IDLE: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How often Director's pushes go to the window, at most (`variables` and `pushed` events).
const VARIABLES_EVERY: std::time::Duration = std::time::Duration::from_millis(250);
/// Changes in one `variables` event; past this the event says `lagged` and the window re-reads.
const VARIABLES_MAX: usize = 2000;

pub struct App {
    pub paths: Paths,
    pub config: RwLock<Config>,
    pub identity: RwLock<Option<StoredIdentity>>,
    pub identity_error: RwLock<Option<String>>,
    /// Becomes true once the stored identity has been read (or found absent).
    unlocked: tokio::sync::watch::Sender<bool>,
    sessions: tokio::sync::Mutex<HashMap<String, Arc<Session>>>,
    pub(crate) restarts: crate::maintenance::Restarts,
    pub approvals: Approvals,
    pub agents: crate::agent::Agents,
    /// What the window is showing (view, selected item, tab), reported by the UI so an
    /// assistant can answer "this" questions and steer the window.
    pub ui: RwLock<serde_json::Value>,
    activity: Mutex<VecDeque<Activity>>,
    activity_seq: AtomicU64,
    pub http: reqwest::Client,
    emitter: OnceLock<SharedEmitter>,
    /// Health and change events for programs that subscribe (`events.rs`).
    pub events: Arc<crate::events::Events>,
    /// The sample house's pretend Director (`demo.rs`); a fresh one each time the demo is left.
    pub(crate) demo: Mutex<c4_demo::Demo>,
}

/// One connected Director plus the cached views of its project.
pub struct Session {
    pub id: String,
    pub director: Director,
    /// The sample house (`demo.rs`): its project is the copy held here, which approved changes
    /// are predicted onto, never re-read from the pretend Director.
    pub demo: bool,
    /// Only the desktop has a listener for project changes.
    watched: bool,
    /// Headless readers refresh this copy on demand.
    snapshot: tokio::sync::RwLock<Option<(Instant, Arc<Snapshot>)>>,
    catalog: tokio::sync::RwLock<Option<Arc<Catalog>>>,
    /// When something last read the project; the watcher sleeps while this is old.
    last_read: Mutex<Instant>,
    pub(crate) zone_test: tokio::sync::Mutex<()>,
    /// One Upload at a time: a read that finds one running waits for it instead of starting another.
    fetching: tokio::sync::Mutex<()>,
    /// One batch of writes at a time per Director.
    pub write_lock: tokio::sync::Mutex<()>,
    broker: tokio::sync::Mutex<Option<(Instant, Arc<c4_webapi::Broker>)>>,
    /// Driver file → icon as a data URL (or None when it has none we can fetch).
    pub icons: tokio::sync::Mutex<HashMap<String, Option<String>>>,
    pub(crate) events: Arc<crate::events::Events>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    pub seq: u64,
    pub at: DateTime<Utc>,
    pub source: String,
    pub tool: String,
    pub summary: String,
    pub ok: bool,
    pub ms: u64,
    /// The site it was done on, when it came from a page pinned to one site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("no client certificate yet: import a certificate and its key (or a .p12) in Settings")]
    NoIdentity,
    #[error("no Director is set up: add one in Directors")]
    NoDirector,
    #[error("no Director called “{0}” (use list_directors to see the names)")]
    UnknownDirector(String),
    #[error("{0} is read-only in openComposer; switch it to “approve each write” in Directors to allow changes")]
    ReadOnly(String),
    #[error(transparent)]
    Director(#[from] c4_director::DirectorError),
    #[error("{0}")]
    Other(String),
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::Other(e.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

impl App {
    pub fn new(paths: Paths) -> Arc<Self> {
        let config = Config::load(&paths.config());
        // Persist a generated MCP token on first run.
        let _ = config.save(&paths.config());
        // The identity is unlocked later (`unlock_identity`): reading the keychain can wait on
        // a macOS prompt, and the window and MCP server must not wait with it.
        let (identity, identity_error) = (None, None);
        let (unlocked, _) = tokio::sync::watch::channel(false);
        Arc::new(Self {
            paths,
            config: RwLock::new(config),
            identity: RwLock::new(identity),
            identity_error: RwLock::new(identity_error),
            unlocked,
            sessions: Default::default(),
            restarts: Default::default(),
            approvals: Approvals::default(),
            agents: Default::default(),
            ui: RwLock::new(serde_json::Value::Null),
            activity: Mutex::new(VecDeque::new()),
            activity_seq: AtomicU64::new(0),
            http: reqwest::Client::builder()
                .user_agent(crate::USER_AGENT)
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("http client"),
            emitter: OnceLock::new(),
            events: Default::default(),
            demo: Mutex::new(c4_demo::Demo::new()),
        })
    }

    /// Read the stored identity off the startup path. The OS may ask the person for keychain
    /// access first; everything that needs the certificate waits for this (`identity_for_use`).
    pub fn unlock_identity(self: &Arc<Self>) {
        let app = self.clone();
        std::thread::spawn(move || {
            match certs::load(&app.paths.identity()) {
                Ok(i) => *app.identity.write().unwrap() = i,
                Err(e) => *app.identity_error.write().unwrap() = Some(e.to_string()),
            }
            app.unlocked.send_replace(true);
            app.emit("identity", serde_json::json!({ "unlocked": true }));
        });
    }

    pub fn identity_unlocked(&self) -> bool {
        *self.unlocked.borrow()
    }

    /// The client identity, waiting (up to two minutes) for the keychain unlock at startup.
    pub(crate) async fn existing_session(&self, id: &str) -> Option<Arc<Session>> {
        self.sessions.lock().await.get(id).cloned()
    }

    pub(crate) async fn identity_for_use(&self) -> AppResult<c4_soap::soap::Identity> {
        let mut rx = self.unlocked.subscribe();
        if tokio::time::timeout(std::time::Duration::from_secs(120), rx.wait_for(|v| *v)).await.is_err() {
            return Err(AppError::Other("still waiting for keychain access to the certificate: answer the macOS prompt".into()));
        }
        Ok(self.identity.read().unwrap().clone().ok_or(AppError::NoIdentity)?.identity()?)
    }

    pub fn set_emitter(&self, f: Emitter) {
        let _ = self.emitter.set(Arc::from(f));
    }

    /// Push an event to the UI (no-op before the window exists, e.g. in stdio mode).
    pub fn emit(&self, event: &str, payload: impl Serialize) {
        if let Some(f) = self.emitter.get() {
            f(event, serde_json::to_value(payload).unwrap_or_default());
        }
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    pub fn update_config(&self, f: impl FnOnce(&mut Config)) -> anyhow::Result<Config> {
        let mut c = self.config.write().unwrap();
        f(&mut c);
        c.save(&self.paths.config())?;
        let out = c.clone();
        drop(c);
        self.emit("config", &out);
        Ok(out)
    }

    /// Use an identity for this run only, without touching the keychain (tests).
    pub fn use_identity(&self, id: StoredIdentity) {
        *self.identity.write().unwrap() = Some(id);
        self.unlocked.send_replace(true);
    }

    pub fn set_identity(&self, id: StoredIdentity) -> anyhow::Result<()> {
        certs::save(&self.paths.identity(), &id)?;
        *self.identity.write().unwrap() = Some(id);
        *self.identity_error.write().unwrap() = None;
        self.unlocked.send_replace(true);
        Ok(())
    }

    /// Find a saved Director by id, name or host; `None` means the active one.
    pub fn resolve_director(&self, which: Option<&str>) -> AppResult<Site> {
        let c = self.config.read().unwrap();
        let wanted = which.map(str::trim).filter(|w| !w.is_empty());
        // Pinned to one site, that site is the active one and the only one there is.
        let found = match crate::scope::current() {
            Some(p) => {
                let one: Vec<Site> = c.directors.iter().filter(|d| d.id == p).cloned().collect();
                c4_site::find(&one, Some(&p), wanted).cloned()
            }
            None => c4_site::find(&c.directors, c.active_director.as_deref(), wanted).cloned(),
        };
        match (found, wanted) {
            (Some(d), _) => Ok(d),
            (None, Some(w)) => Err(AppError::UnknownDirector(w.into())),
            (None, None) => Err(AppError::NoDirector),
        }
    }

    /// The saved site whose controller is at `host` (the active one first, when two match), for
    /// the paths that only know an address: SSH, the takeover, a MAC lookup.
    pub fn site_at(&self, host: &str) -> Option<Site> {
        let c = self.config.read().unwrap();
        let host = host.trim();
        let at = |s: &&Site| {
            c4_soap::soap::split_addr(&s.host, 0).0.eq_ignore_ascii_case(host)
                || s.controller_host().is_some_and(|c| c.eq_ignore_ascii_case(host))
        };
        if let Some(p) = crate::scope::current() {
            return c.directors.iter().filter(at).find(|s| s.id == p).cloned();
        }
        let active = c.active_director.as_deref();
        c.directors
            .iter()
            .filter(at)
            .find(|s| Some(s.id.as_str()) == active)
            .or_else(|| c.directors.iter().find(at))
            .cloned()
    }

    /// How to reach `host`: its site's route, else directly.
    pub fn route_to(&self, host: &str) -> AppResult<c4_net::Route> {
        match self.site_at(host) {
            Some(s) => route_of(&s),
            None => Ok(c4_net::Route::Direct),
        }
    }

    /// The HTTP client for a site's controller: the shared one, or one through its proxy.
    pub fn http_to(&self, saved: &Site) -> AppResult<reqwest::Client> {
        let route = route_of(saved)?;
        if route.is_direct() {
            return Ok(self.http.clone());
        }
        let b = reqwest::Client::builder().user_agent(crate::USER_AGENT).timeout(std::time::Duration::from_secs(30));
        route.http(b).and_then(|b| b.build()).map_err(|e| AppError::Other(e.to_string()))
    }

    /// A live session, connecting (or reconnecting) as needed.
    pub async fn session(&self, which: Option<&str>) -> AppResult<Arc<Session>> {
        let saved = self.resolve_director(which)?;
        let mut sessions = self.sessions.lock().await;
        if let Some(s) = sessions.get(&saved.id) {
            if !s.director.conn.is_closed() {
                return Ok(s.clone());
            }
            self.events.offline(&saved.id, None);
        }
        let demo = crate::demo::is_demo(&saved);
        let connected = if demo {
            let stream = self.demo.lock().unwrap().open();
            crate::demo::connect(stream, &saved).await
        } else {
            let identity = self.identity_for_use().await?;
            saved.connect(&identity).await
        };
        let director = match connected {
            Ok(d) => d,
            Err(e) => {
                self.events.offline(&saved.id, Some(e.to_string()));
                return Err(e.into());
            }
        };
        let mut pinned = saved.clone();
        // The demo's certificate is made afresh each run: nothing to pin.
        if !demo && pinned.learn_pin(&director) {
            let id = saved.id.clone();
            self.update_config(|c| {
                if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
                    d.fingerprint = pinned.fingerprint.clone();
                }
            })?;
        }
        let emit = self.emitter.get();
        let s = Arc::new(Session {
            watched: emit.is_some(),
            id: saved.id.clone(),
            director,
            demo,
            snapshot: Default::default(),
            catalog: Default::default(),
            last_read: Mutex::new(Instant::now()),
            zone_test: Default::default(),
            fetching: Default::default(),
            write_lock: Default::default(),
            broker: Default::default(),
            icons: Default::default(),
            events: self.events.clone(),
        });
        // Nothing changes the demo house behind our back, and an Upload would undo its edits.
        if let (Some(emit), false) = (emit, demo) {
            tokio::spawn(Session::watch(Arc::downgrade(&s), emit.clone()));
            tokio::spawn(push_variables(saved.id.clone(), s.director.conn.events(), emit.clone()));
        }
        sessions.insert(saved.id.clone(), s.clone());
        drop(sessions);
        let n = self.events.online(&saved.id, &s.director.info);
        tokio::spawn(crate::events::follow(self.events.clone(), saved.id.clone(), n, s.director.conn.events()));
        self.emit("director", serde_json::json!({ "id": saved.id, "connected": true, "info": s.director.info }));
        Ok(s)
    }

    pub async fn connected(&self) -> Vec<String> {
        self.sessions
            .lock()
            .await
            .iter()
            .filter(|(_, s)| !s.director.conn.is_closed())
            .map(|(k, _)| k.clone())
            .collect()
    }

    pub async fn disconnect(&self, id: &str) {
        if let Some(s) = self.sessions.lock().await.remove(id) {
            s.director.conn.close().await;
        }
        self.emit("director", serde_json::json!({ "id": id, "connected": false }));
    }

    /// The controller's web API for this session; tokens are renewed after 12 hours.
    pub async fn broker(&self, s: &Session) -> AppResult<Arc<c4_webapi::Broker>> {
        let saved = self.resolve_director(Some(&s.id))?;
        if s.demo {
            return Err(crate::demo::not_in_demo("the controller's web API (driver files, wallpapers, Zigbee counters)"));
        }
        if !saved.web_api {
            return Err(AppError::Other(format!(
                "the web API is switched off for {} (Directors → web API); driver files need it",
                saved.name
            )));
        }
        let mut slot = s.broker.lock().await;
        if let Some((at, b)) = slot.as_ref() {
            if at.elapsed().as_secs() < 12 * 3600 {
                return Ok(b.clone());
            }
        }
        let identity = self.identity_for_use().await?;
        // A Director reached through a forwarded port has its web API somewhere else; without a
        // web API address of its own, assume the usual port on the same host.
        let b = Arc::new(saved.connect_web_api(&identity, crate::USER_AGENT).await.map_err(|e| AppError::Other(e.to_string()))?);
        let mut pinned = saved.clone();
        if pinned.learn_web_api_pin(&b) {
            let id = saved.id.clone();
            self.update_config(|c| {
                if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
                    d.web_api_fingerprint = pinned.web_api_fingerprint.clone();
                }
            })?;
        }
        *slot = Some((Instant::now(), b.clone()));
        Ok(b)
    }

    /// The controller's loggers (all, or one name's rows), from its system manager.
    pub async fn loggers(&self, s: &Session, name: Option<&str>) -> AppResult<Vec<c4_sysman::Logger>> {
        let (host, identity, pin) = self.sysman_target(s).await?;
        c4_sysman::loggers(&host, &identity, pin.as_deref(), name).await.map_err(|e| AppError::Other(e.to_string()))
    }

    /// Set a logger's level and return its rows as read back. Only approvals call this.
    pub async fn set_log_level(&self, s: &Session, name: &str, level: &str) -> AppResult<Vec<c4_sysman::Logger>> {
        let (host, identity, pin) = self.sysman_target(s).await?;
        c4_sysman::set_level(&host, &identity, pin.as_deref(), name, level).await.map_err(|e| AppError::Other(e.to_string()))
    }

    /// Where the controller's system manager is and how to reach it: the Director's own host,
    /// with the Director's identity, pinned to the certificate the live Director connection
    /// presented (the system manager presents the same one).
    pub async fn sysman_target(&self, s: &Session) -> AppResult<(c4_net::Target, c4_soap::soap::Identity, Option<String>)> {
        let saved = self.resolve_director(Some(&s.id))?;
        if s.demo {
            return Err(crate::demo::not_in_demo("the controller's system manager (the System page, log levels, reboots)"));
        }
        // A forwarded Director's port leads only to Director; the system manager isn't there.
        let Some(host) = saved.controller().map_err(|e| AppError::Other(e.to_string()))? else {
            return Err(AppError::Other(format!(
                "{} is reached through a forwarded port ({}), so its system manager (port {}) can't be; the System page and log levels need the controller's own address: set it in the site's settings",
                saved.name, saved.host, c4_sysman::PORT
            )));
        };
        Ok((host, self.identity_for_use().await?, Some(saved.sysman_pin(&s.director.info.server_fingerprint).to_owned())))
    }

    pub fn ensure_writable(&self, saved: &Site) -> AppResult<()> {
        if saved.mode.allows_writes() { Ok(()) } else { Err(AppError::ReadOnly(saved.name.clone())) }
    }

    pub fn log(&self, source: &str, tool: &str, summary: String, ok: bool, ms: u64) {
        let a = Activity {
            seq: self.activity_seq.fetch_add(1, Ordering::Relaxed),
            at: Utc::now(),
            source: source.into(),
            tool: tool.into(),
            summary,
            ok,
            ms,
            site: crate::scope::current(),
        };
        let mut log = self.activity.lock().unwrap();
        log.push_back(a.clone());
        while log.len() > 500 {
            log.pop_front();
        }
        drop(log);
        // Also to the log, so a headless server's output is the audit trail.
        tracing::info!(target: "opencomposer::activity", source = %a.source, tool = %a.tool, ok = a.ok, ms = a.ms, "{}", a.summary);
        self.emit("activity", &a);
    }

    pub fn activity(&self) -> Vec<Activity> {
        self.activity.lock().unwrap().iter().cloned().collect()
    }
}

/// Director's `OnVariableChanged` events, passed on to the window as `variables`
/// ({director, changes: [{device, variable, value}], lagged}) a few times a second at most, so a
/// control panel shows a device's change when it happens instead of polling for it. `lagged`:
/// some were missed, read again.
async fn push_variables(director: String, mut rx: tokio::sync::broadcast::Receiver<c4_soap::soap::Event>, emit: SharedEmitter) {
    use std::collections::BTreeSet;
    use tokio::sync::broadcast::error::RecvError;
    let mut pending: Vec<serde_json::Value> = Vec::new();
    // Devices that printed (the Lua tab) or sent the window a message (agents, DYNAMIC_LIST
    // choices) since the last tick: the window re-reads what it shows of them.
    let (mut lua, mut ui) = (BTreeSet::<u32>::new(), BTreeSet::<u32>::new());
    let mut lagged = false;
    let mut tick = tokio::time::interval(VARIABLES_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            e = rx.recv() => match e {
                Ok(e) if e.name == "Disconnected" => break,
                Ok(e) if e.name == "OnVariableChanged" => {
                    let Some((device, variable, value)) = c4_director::variable_events::parse_variable_changed(&e.raw) else { continue };
                    if pending.len() < VARIABLES_MAX {
                        pending.push(serde_json::json!({ "device": device, "variable": variable, "value": value }));
                    } else {
                        lagged = true;
                    }
                }
                Ok(e) if e.name == "OnDataToUI" => {
                    if let Some((device, _, _)) = c4_director::lua_output::parse_lua_output(&e.raw) {
                        lua.insert(device);
                    } else if let Some((device, _, _)) = c4_director::ui_events::parse_ui_message(&e.raw) {
                        ui.insert(device);
                    }
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => lagged = true,
                Err(RecvError::Closed) => break,
            },
            _ = tick.tick() => {
                if pending.is_empty() && lua.is_empty() && ui.is_empty() && !lagged {
                    continue;
                }
                let lagged = std::mem::take(&mut lagged);
                if !pending.is_empty() || lagged {
                    let changes = std::mem::take(&mut pending);
                    emit("variables", serde_json::json!({ "director": director, "changes": changes, "lagged": lagged }));
                }
                if !lua.is_empty() || !ui.is_empty() || lagged {
                    let (lua, ui) = (std::mem::take(&mut lua), std::mem::take(&mut ui));
                    emit("pushed", serde_json::json!({ "director": director, "lua": lua, "ui": ui, "lagged": lagged }));
                }
            }
        }
    }
}

impl Session {
    fn reuse_snapshot(watched: bool, refresh: bool, age: std::time::Duration) -> bool {
        !refresh && (watched || age < WATCH_EVERY)
    }

    /// Desktop reads rely on the watcher. Headless reads fetch an expired copy only
    /// when requested. Writes always request a fresh snapshot.
    pub async fn snapshot(&self, refresh: bool) -> AppResult<Arc<Snapshot>> {
        if self.watched {
            *self.last_read.lock().unwrap() = Instant::now();
        }
        if let Some((at, s)) = self.snapshot.read().await.as_ref() {
            // The demo's copy is the project: it is never re-read.
            if self.demo || Self::reuse_snapshot(self.watched, refresh, at.elapsed()) {
                return Ok(s.clone());
            }
        }
        let started = Instant::now();
        let _one = self.fetching.lock().await;
        // Someone else's Upload finished while this one waited: theirs is as fresh as ours.
        if let Some((at, s)) = self.snapshot.read().await.as_ref() {
            if *at >= started {
                return Ok(s.clone());
            }
        }
        let s = Arc::new(Snapshot::read(&self.director).await?);
        self.store_snapshot(s.clone()).await;
        Ok(s)
    }

    async fn store_snapshot(&self, new: Arc<Snapshot>) {
        let mut cached = self.snapshot.write().await;
        if cached.as_ref().is_some_and(|(_, old)| new.project.items.keys().ne(old.project.items.keys())) {
            // New or removed items need their driver definitions on the next read.
            *self.catalog.write().await = None;
        }
        *cached = Some((Instant::now(), new));
    }

    /// Re-reads the project every `WATCH_EVERY` while the session is in use and, when the
    /// Director's copy differs from ours, swaps it in and tells the UI (`project-changed`), so
    /// changes made elsewhere show up without every click waiting on an Upload.
    async fn watch(me: std::sync::Weak<Session>, emit: SharedEmitter) {
        loop {
            tokio::time::sleep(WATCH_EVERY).await;
            let Some(s) = me.upgrade() else { return };
            if s.director.conn.is_closed() {
                return;
            }
            let have = s.snapshot.read().await.as_ref().map(|(_, x)| x.clone());
            let Some(old) = have else { continue };
            if s.last_read.lock().unwrap().elapsed() > WATCH_IDLE {
                continue;
            }
            let started = Instant::now();
            let _one = s.fetching.lock().await;
            if s.snapshot.read().await.as_ref().is_some_and(|(at, _)| *at >= started) {
                continue;
            }
            let Ok(new) = Snapshot::read(&s.director).await else { continue };
            let changed = without_ciphertext(&new.xml) != without_ciphertext(&old.xml);
            s.store_snapshot(Arc::new(new)).await;
            drop(_one);
            if changed {
                tracing::info!("project on {} changed outside openComposer; reloaded", s.id);
                emit("project-changed", serde_json::json!({ "director": s.id, "source": "watch" }));
            }
        }
    }

    /// Driver definitions change only when drivers are added or updated. The exception is
    /// the Scheduler, whose events are its entries: those are taken from the latest snapshot
    /// (`GetItems` keeps a stale copy of them until Director restarts).
    pub async fn catalog(&self, refresh: bool) -> AppResult<Arc<Catalog>> {
        let cached = if refresh { None } else { self.catalog.read().await.clone() };
        let c = match cached {
            Some(c) => c,
            None => Arc::new(self.director.catalog().await?),
        };
        let snap = self.snapshot.read().await.as_ref().map(|(_, s)| s.clone());
        let c = match snap {
            Some(s) if !c4_ops::agents::has_schedule_events(&c, &s.agents) => {
                let mut fresh = (*c).clone();
                c4_ops::agents::set_schedule_events(&mut fresh, &s.agents);
                Arc::new(fresh)
            }
            _ => c,
        };
        *self.catalog.write().await = Some(c.clone());
        Ok(c)
    }

    /// A proxy can echo its parent's GET_EVENTS. Read only devices and agents.
    /// Overlay them for this request so a deleted event never sticks in the cached catalog.
    pub async fn with_live_events(&self, mut cat: Arc<Catalog>, p: &c4_project::Project, devices: impl IntoIterator<Item = u32>) -> Arc<Catalog> {
        use c4_project::ItemKind;
        for id in devices.into_iter().collect::<std::collections::BTreeSet<_>>() {
            let Some(item) = p.items.get(&id) else { continue };
            // One that doesn't answer mustn't hold up the read.
            if item.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("keypad_proxy.c4i")) {
                // Its buttons, and so its events, are added at runtime.
                let read = self.director.agent_read(id, "GET_PROPERTIES", &[]);
                let Ok(Ok(reply)) = tokio::time::timeout(LIVE_EVENTS_WAIT, read).await else { continue };
                let events = c4_ops::keypad::button_events(&c4_ops::keypad::parse_buttons(&reply).unwrap_or_default());
                if !events.is_empty() {
                    Arc::make_mut(&mut cat).add_runtime_events(id, events);
                }
                continue;
            }
            if !matches!(item.kind, ItemKind::Device | ItemKind::Agent) {
                continue;
            }
            let Ok(Ok(events)) = tokio::time::timeout(LIVE_EVENTS_WAIT, self.director.live_events(id)).await else { continue };
            if !events.is_empty() {
                Arc::make_mut(&mut cat).add_runtime_events(id, events);
            }
        }
        cat
    }

    pub async fn names(&self) -> AppResult<Names> {
        Ok(self.catalog(false).await?.names())
    }

    pub async fn invalidate(&self) {
        if !self.demo {
            *self.snapshot.write().await = None;
        }
        *self.catalog.write().await = None;
    }

    /// The demo house after an approved change: the predicted project becomes the project.
    pub(crate) async fn demo_store(&self, after: Snapshot) {
        self.store_snapshot(Arc::new(after)).await;
    }
}

/// The project XML without encrypted property values: Director re-encrypts them (driver
/// passwords) with fresh randomness on every Upload, so two reads of an unchanged project never
/// match byte for byte. Their values sit in `<value encrypted="true">…</value>`, escaped inside
/// an item's `<state>`.
fn without_ciphertext(xml: &str) -> String {
    let mut text = xml.to_string();
    for (open, close) in [(r#"encrypted="true"&gt;"#, "&lt;/value&gt;"), (r#"encrypted="true">"#, "</value>")] {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(a) = rest.find(open) {
            let start = a + open.len();
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            if let Some(z) = rest.find(close) {
                rest = &rest[z..];
            }
        }
        out.push_str(rest);
        text = out;
    }
    text
}

/// A site's route, its proxy refused in words if it can't be read.
pub fn route_of(saved: &Site) -> AppResult<c4_net::Route> {
    saved.route().map_err(|e| AppError::Other(format!("{}: {e}", saved.name)))
}

#[cfg(test)]
mod tests {
    use super::{without_ciphertext, Session, WATCH_EVERY};

    #[test]
    fn headless_reads_expire_without_background_uploads() {
        assert!(Session::reuse_snapshot(false, false, std::time::Duration::ZERO));
        assert!(!Session::reuse_snapshot(false, false, WATCH_EVERY));
        assert!(Session::reuse_snapshot(true, false, WATCH_EVERY));
        for watched in [false, true] {
            assert!(!Session::reuse_snapshot(watched, true, std::time::Duration::ZERO));
        }
    }

    #[test]
    fn ignores_reencrypted_values() {
        let a = r#"<state>&lt;value encrypted="true"&gt;AAA&lt;/value&gt;&lt;x&gt;1</state><value encrypted="true">Q</value>"#;
        let b = r#"<state>&lt;value encrypted="true"&gt;BBBB&lt;/value&gt;&lt;x&gt;1</state><value encrypted="true">R</value>"#;
        assert_eq!(without_ciphertext(a), without_ciphertext(b));
        let c = r#"<state>&lt;value encrypted="true"&gt;AAA&lt;/value&gt;&lt;x&gt;2</state><value encrypted="true">Q</value>"#;
        assert_ne!(without_ciphertext(a), without_ciphertext(c));
    }
}
