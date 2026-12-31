//! What the UI asks of the backend, without a window: status, certificates, Directors,
//! approvals, the assistant, takeover, settings, logs, and [`action`], the one entry point for
//! every project read and change (the same code the MCP tools use, with the UI as the source).
//! The desktop app's Tauri commands and the server's browser API both call these, so each
//! command is written once.
//!
//! Each command's arguments are a struct named after it, with the UI's camelCase names, as the
//! UI sends them.
//!
//! What it is not: anything that needs the window (zoom, print, dialogs, the app's own
//! updates). Those stay in the app.

use std::path::PathBuf;
use std::sync::Arc;

use c4_site::{AccessMode, Site};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions;
use crate::agent::{self, ConversationInfo, ProviderStatus};
use crate::approvals::{Approval, UI_SOURCE};
use crate::certs;
use crate::config::{Appearance, Config, Provider};
use crate::driver_dev;
use crate::state::{Activity, App, AppError};

pub type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
pub struct IdentityStatus {
    loaded: bool,
    /// False while the stored certificate is still being unlocked (macOS may be asking).
    unlocked: bool,
    label: Option<String>,
    fingerprint: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct AppStatus {
    version: String,
    config: Config,
    identity: IdentityStatus,
    mcp: crate::mcp_status::McpStatus,
    connected: Vec<String>,
    stdio_command: String,
}

/// `version` is the build's own: the app's bundle version, or the server's.
pub async fn app_status(app: &Arc<App>, version: String) -> R<AppStatus> {
    let id = app.identity.read().unwrap().clone();
    let identity = IdentityStatus {
        loaded: id.is_some(),
        unlocked: app.identity_unlocked(),
        label: id.as_ref().map(|i| i.label.clone()),
        fingerprint: id
            .as_ref()
            .and_then(|i| i.identity().ok())
            .map(|i| i.fingerprint()),
        error: app.identity_error.read().unwrap().clone(),
    };
    let pinned = crate::scope::current();
    let mut connected = app.connected().await;
    let mut config = app.config();
    if let Some(p) = &pinned {
        connected.retain(|id| id == p);
        config = crate::scope::config_for(config, p);
    }
    Ok(AppStatus {
        version,
        config,
        identity,
        mcp: crate::mcp_status::status(),
        connected,
        stdio_command: crate::proc::self_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    })
}

#[derive(Deserialize)]
pub struct ImportPem {
    pub cert: String,
    pub key: Option<String>,
}

pub async fn import_identity_pem(app: &Arc<App>, a: ImportPem) -> R<()> {
    let key = a.key.unwrap_or_else(|| a.cert.clone());
    let id = certs::from_pem_files(&PathBuf::from(&a.cert), &PathBuf::from(&key)).map_err(err)?;
    app.set_identity(id).map_err(err)
}

#[derive(Deserialize)]
pub struct ImportFiles {
    pub paths: Vec<String>,
    pub password: Option<String>,
}

/// Any picked or dropped certificate files (see `certs::from_files`). A .p12 without a
/// password fails with a message starting `NEEDS_PASSWORD:` so the UI can ask for it.
pub async fn import_identity_files(app: &Arc<App>, a: ImportFiles) -> R<()> {
    let paths: Vec<PathBuf> = a.paths.into_iter().map(PathBuf::from).collect();
    let id = certs::from_files(&paths, a.password.as_deref()).map_err(err)?;
    app.set_identity(id).map_err(err)
}

/// Client certificates found where Composer Pro keeps one, so the owner can reuse their dealer
/// identity. Local and read-only (metadata, not keys); deliberately not an MCP/agent tool.
pub async fn discover_certs() -> R<Vec<certs::FoundCert>> {
    Ok(certs::discover())
}

#[derive(Deserialize)]
pub struct ImportP12 {
    pub path: String,
    pub password: String,
}

pub async fn import_identity_p12(app: &Arc<App>, a: ImportP12) -> R<()> {
    let id = certs::from_p12(&PathBuf::from(a.path), &a.password).map_err(err)?;
    app.set_identity(id).map_err(err)
}

#[derive(Deserialize)]
pub struct AddDirector {
    pub name: String,
    pub host: String,
    pub mode: Option<AccessMode>,
}

pub async fn add_director(app: &Arc<App>, a: AddDirector) -> R<Site> {
    let d = Site {
        id: uuid::Uuid::new_v4().to_string(),
        name: if a.name.trim().is_empty() {
            a.host.clone()
        } else {
            a.name.trim().into()
        },
        host: a.host.trim().into(),
        fingerprint: None,
        mode: a.mode.unwrap_or(AccessMode::Approve),
        web_api: true,
        web_api_addr: None,
        sysman_fingerprint: None,
        web_api_fingerprint: None,
        proxy: None,
        address: None,
        mac: None,
        neighbours: vec![],
    };
    let out = d.clone();
    app.update_config(|c| {
        if c.active_director.is_none() {
            c.active_director = Some(d.id.clone());
        }
        c.directors.push(d);
    })
    .map_err(err)?;
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDirector {
    pub id: String,
    pub name: Option<String>,
    pub host: Option<String>,
    pub mode: Option<AccessMode>,
    pub web_api: Option<bool>,
    pub web_api_addr: Option<String>,
    /// `socks5://…`; empty for direct.
    pub proxy: Option<String>,
    /// The controller's own address; empty to take it from the host.
    pub address: Option<String>,
    /// The controller's MAC; empty to look it up.
    pub mac: Option<String>,
}

/// An empty setting is an unset one.
fn set(v: String) -> Option<String> {
    Some(v.trim().to_string()).filter(|s| !s.is_empty())
}

pub async fn update_director(app: &Arc<App>, a: UpdateDirector) -> R<()> {
    let UpdateDirector {
        id,
        name,
        host,
        mode,
        web_api,
        web_api_addr,
        proxy,
        address,
        mac,
    } = a;
    if let Some(p) = &proxy {
        c4_net::Route::parse(Some(p.as_str())).map_err(err)?;
    }
    if let Some(m) = mac.as_deref().map(str::trim).filter(|m| !m.is_empty())
        && c4_takeover::authderive::normalize_mac(m).is_none()
    {
        return Err(format!(
            "\"{m}\" isn't a MAC address: write it as 00:0f:ff:12:34:56"
        ));
    }
    let reconnect = host.is_some() || proxy.is_some() || address.is_some();
    app.update_config(|c| {
        if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
            if let Some(n) = name {
                d.name = n;
            }
            if let Some(h) = host {
                d.sysman_fingerprint = None;
                d.host = h;
                d.fingerprint = None;
            }
            if let Some(m) = mode {
                d.mode = m;
            }
            if let Some(w) = web_api {
                d.web_api = w;
            }
            if let Some(a) = web_api_addr {
                d.web_api_addr = Some(a).filter(|s| !s.trim().is_empty());
                d.web_api_fingerprint = None;
            }
            if let Some(p) = proxy {
                d.sysman_fingerprint = None;
                d.proxy = set(p);
            }
            if let Some(a) = address {
                d.sysman_fingerprint = None;
                d.address = set(a);
            }
            if let Some(m) = mac {
                d.mac = set(m).map(|m| c4_takeover::authderive::normalize_mac(&m).unwrap_or(m));
            }
        }
    })
    .map_err(err)?;
    if reconnect {
        app.disconnect(&id).await;
    }
    Ok(())
}

/// Arguments of the commands that take one string id.
#[derive(Deserialize)]
pub struct Id {
    pub id: String,
}

/// Arguments of the commands that take one numeric id (log follows, terminals).
#[derive(Deserialize)]
pub struct Num {
    pub id: u64,
}

pub async fn remove_director(app: &Arc<App>, a: Id) -> R<()> {
    let id = a.id;
    app.disconnect(&id).await;
    app.update_config(|c| {
        c.directors.retain(|d| d.id != id);
        if c.active_director.as_deref() == Some(&id) {
            c.active_director = c.directors.first().map(|d| d.id.clone());
        }
    })
    .map(|_| ())
    .map_err(err)
}

pub async fn set_active_director(app: &Arc<App>, a: Id) -> R<()> {
    app.update_config(|c| c.active_director = Some(a.id))
        .map(|_| ())
        .map_err(err)
}

/// Forget the pinned controller certificate (after a controller is replaced or reset).
pub async fn forget_fingerprint(app: &Arc<App>, a: Id) -> R<()> {
    let id = a.id;
    app.disconnect(&id).await;
    app.update_config(|c| {
        if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
            d.fingerprint = None;
            d.sysman_fingerprint = None;
        }
    })
    .map(|_| ())
    .map_err(err)
}

pub async fn connect_director(app: &Arc<App>, a: Id) -> R<Value> {
    actions::director_info(
        app,
        actions::DirectorArg {
            director: Some(a.id),
        },
    )
    .await
    .map_err(err)
}

pub async fn disconnect_director(app: &Arc<App>, a: Id) -> R<()> {
    app.disconnect(&a.id).await;
    Ok(())
}

#[derive(Deserialize)]
pub struct SetupDone {
    pub done: bool,
}

/// The first-run setup was finished or skipped (`done`), or is to run again.
pub async fn finish_setup(app: &Arc<App>, a: SetupDone) -> R<()> {
    app.update_config(|c| c.setup_done = a.done).map(|_| ()).map_err(err)
}

/// Find controllers on the LAN by SDDP. Controllers answer `*` or their exact type, not a
/// prefix wildcard, so search for everything and keep the controllers.
pub async fn discover_controllers() -> R<Value> {
    let found: Vec<_> = c4_director::discovery::discover("*", std::time::Duration::from_secs(3))
        .await
        .map_err(err)?
        .into_iter()
        .filter(|a| a.is_controller())
        .collect();
    // Every controller answers SDDP, but only the primary runs a Director; secondaries
    // report "disabled" on the unauthenticated status endpoint (and don't listen on 5021).
    let http = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .map_err(err)?;
    let mut out = Vec::new();
    let statuses = futures_status(&http, found.iter().map(|a| a.address.clone()).collect()).await;
    for (a, director) in found.into_iter().zip(statuses) {
        // Secondary controllers report "disabled" and run no Director, so there is nothing
        // to connect to: don't list them. A controller that didn't answer the status probe
        // (None) is kept: it may be a primary that was briefly slow, and hiding a real one is
        // worse than showing an unknown.
        if director.as_deref() == Some("disabled") {
            continue;
        }
        let mut v = serde_json::to_value(a).map_err(err)?;
        v["director"] = json!(director);
        out.push(v);
    }
    // Controllers running a Director first.
    out.sort_by_key(|v| v["director"] != "connected");
    Ok(json!(out))
}

/// `director` from each controller's `GET /api/v1/status`, concurrently; `None` if it
/// didn't answer.
async fn futures_status(http: &reqwest::Client, addrs: Vec<String>) -> Vec<Option<String>> {
    let mut set = tokio::task::JoinSet::new();
    for (i, addr) in addrs.iter().enumerate() {
        let (http, addr) = (http.clone(), addr.clone());
        set.spawn(async move {
            let v: Option<Value> = async {
                http.get(format!("https://{addr}/api/v1/status"))
                    .send()
                    .await
                    .ok()?
                    .json()
                    .await
                    .ok()
            }
            .await;
            (i, v.and_then(|v| v["director"].as_str().map(String::from)))
        });
    }
    let mut out = vec![None; addrs.len()];
    while let Some(Ok((i, d))) = set.join_next().await {
        out[i] = d;
    }
    out
}

fn args<T: serde::de::DeserializeOwned + Default>(v: Value) -> R<T> {
    if v.is_null() {
        Ok(T::default())
    } else {
        serde_json::from_value(v).map_err(err)
    }
}

fn req<T: serde::de::DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| format!("bad arguments: {e}"))
}

#[derive(Deserialize)]
pub struct Action {
    pub name: String,
    pub args: Option<Value>,
}

/// One entry point for every project action, mirroring the MCP tools.
pub async fn action(app: &Arc<App>, a: Action) -> R<Value> {
    // Boxed: the match holds every action's future (about 225 KB in 0.4.0), and a Tauri
    // command's future is built on the main thread, which has 1 MB on Windows (#120).
    Box::pin(run_action(app, a)).await
}

type Apart<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>;

/// Build an action's future on the heap in a frame of its own. A debug build's `run_action`
/// reserves stack for every arm's future side by side, and the big ones pushed a Windows test
/// thread over (#120), so the heavy arms keep only this pointer.
#[inline(never)]
fn apart<'a, F: std::future::Future<Output = Result<Value, AppError>> + Send + 'a>(f: impl FnOnce() -> F) -> Apart<'a> {
    Box::pin(f())
}

async fn run_action(app: &Arc<App>, a: Action) -> R<Value> {
    let Action { name, args: a } = a;
    let a = a.unwrap_or(Value::Null);
    let t = std::time::Instant::now();
    let r: Result<Value, AppError> = match name.as_str() {
        "director_info" => actions::director_info(app, self::args(a)?).await,
        "project_overview" => actions::overview(app, self::args(a)?).await,
        "project_tree" => actions::tree(app, self::args(a)?).await,
        "find_items" => actions::find_items(app, req(a)?).await,
        "get_item" => actions::get_item(app, req(a)?).await,
        "list_connections" => actions::connections(app, self::args(a)?).await,
        "get_programming" => actions::programming(app, self::args(a)?).await,
        "get_variables" => actions::variables(app, self::args(a)?).await,
        "network_status" => actions::network(app, self::args(a)?).await,
        "discover_sddp" => actions::discover_sddp(self::args(a)?).await,
        "detect_sidecar" => actions::detect_sidecar().await,
        "check_reach" => actions::check_reach(app, self::args(a)?).await,
        "relay_status" => actions::relay_status(app),
        "relay_init" => actions::relay_init(app, req(a)?),
        "relay_enrol" => actions::relay_enrol(app, self::args(a)?, UI_SOURCE).await,
        "relay_unenrol" => actions::relay_unenrol(app, self::args(a)?, UI_SOURCE).await,
        "zigbee" => actions::zigbee(app, req(a)?).await,
        "zigbee_overview" => actions::zigbee_overview(app, self::args(a)?).await,
        "search_drivers" => actions::search_drivers(app, self::args(a)?).await,
        "service_status" => crate::service_status::status(app, self::args(a)?).await,
        "registry_driver" => actions::registry_driver(app, self::args(a)?).await,
        "list_backups" => Ok(actions::list_backups(app)),
        "backup_project" => actions::backup_now(app, self::args(a)?, UI_SOURCE).await,
        "zwave" => actions::zwave(app, self::args(a)?).await,
        "zwave_control" => actions::zwave_control(app, req(a)?, UI_SOURCE).await,
        "zwave_bind" => actions::zwave_bind(app, req(a)?, UI_SOURCE).await,
        "diagnostics_ignore" => actions::diagnostics_ignore(app, req(a)?, UI_SOURCE).await,
        "reset_zigbee_counters" => {
            actions::reset_zigbee_counters(app, self::args(a)?, UI_SOURCE).await
        }
        "compare_projects" => actions::compare(app, req(a)?).await,
        "director_read" => actions::director_read(app, req(a)?).await,
        "propose_changes" => actions::propose(app, req(a)?, UI_SOURCE).await,
        "load_backup" => actions::load_backup(app, req(a)?, UI_SOURCE).await,
        "undo_change" => actions::undo_change(app, req(a)?, UI_SOURCE).await,
        "export_scenes" => actions::export_scenes(app, self::args(a)?).await,
        "import_scenes" => actions::import_scenes(app, req(a)?, UI_SOURCE).await,
        // Boxed: these futures are large, and the match holds the largest arm inline.
        "plan_from_proposal" => Box::pin(crate::proposal::plan_from_proposal(app, req(a)?)).await,
        "match_plan" => Box::pin(crate::proposal::match_plan(app, req(a)?)).await,
        "load_plan" => Box::pin(crate::proposal::load_plan(app, req(a)?, UI_SOURCE)).await,
        "export_plan" => crate::proposal::export_plan(req(a)?),
        "plan_driver_swap" => actions::plan_driver_swap(app, req(a)?).await,
        "apply_driver_swap" => actions::apply_driver_swap(app, req(a)?, UI_SOURCE).await,
        "clear_project" => actions::clear_project(app, self::args(a)?, UI_SOURCE).await,
        "plan_migration" => crate::migration::plan_migration(app, req(a)?).await,
        "apply_migration" => crate::migration::apply_migration(app, req(a)?, UI_SOURCE).await,
        "driver_status" => actions::driver_status(app, req(a)?).await,
        "install_driver" => actions::install_driver(app, req(a)?, UI_SOURCE).await,
        "update_driver" => actions::update_driver(app, req(a)?, UI_SOURCE).await,
        "check_driver_updates" => {
            let a = self::args(a)?;
            apart(move || actions::check_driver_updates(app, a)).await
        }
        "update_drivers" => {
            let a = self::args(a)?;
            apart(move || actions::update_drivers(app, a, UI_SOURCE)).await
        }
        "lua_output" => actions::lua_output(app, req(a)?).await,
        "keypad_buttons" => actions::keypad_buttons(app, req(a)?).await,
        "watch_variables" => actions::watch_variables(app, req(a)?).await,
        "event_feed" => {
            let a = self::args(a)?;
            apart(move || crate::event_feed::event_feed(app, a)).await
        }
        "capture_events" => {
            let a = self::args(a)?;
            apart(move || crate::event_feed::capture_events(app, a)).await
        }
        "controller_drivers" => actions::controller_drivers(app, self::args(a)?).await,
        "download_logs" => actions::download_logs(app, self::args(a)?).await,
        "os_updates" => actions::os_updates(app, self::args(a)?).await,
        "start_os_update" => actions::start_os_update(app, req(a)?, UI_SOURCE).await,
        "os_update_check" => actions::os_update_check(app, req(a)?).await,
        "cancel_os_update" => actions::cancel_os_update(app, self::args(a)?, UI_SOURCE).await,
        "os_update_status" => crate::os_update::os_update_status(app, req(a)?).await,
        "log_sources" => actions::device_log_sources(app, self::args(a)?).await,
        "media_channels" => actions::media_channels(app, req(a)?).await,
        "media_scan_settings" => actions::media_scan_settings(app, self::args(a)?).await,
        "log_level" => actions::log_level(app, self::args(a)?, UI_SOURCE).await,
        "project_report" => crate::reports::project_report(app, req(a)?).await,
        "controller_system" => crate::system::controller_system(app, self::args(a)?).await,
        "controller_action" => crate::system::controller_action(app, req(a)?, UI_SOURCE).await,
        "controller_net_test" => crate::system::controller_net_test(app, self::args(a)?).await,
        "list_controller_files" => crate::files::list_controller_files(app, self::args(a)?).await,
        "read_controller_file" => crate::files::read_controller_file(app, req(a)?).await,
        "download_controller_file" => crate::files::download_controller_file(app, req(a)?).await,
        "change_controller_file" => {
            crate::files::change_controller_file(app, req(a)?, UI_SOURCE).await
        }
        "controller_shell" => crate::shell::controller_shell(app, req(a)?, UI_SOURCE).await,
        "controller_shell_session" => {
            crate::shell::controller_shell_session(app, req(a)?, UI_SOURCE).await
        }
        "mqtt_watch" => crate::mqtt::watch(app, self::args(a)?).await,
        "mqtt_snapshot" => crate::mqtt::snapshot(app, self::args(a)?).await,
        "mqtt_subscribe" => crate::mqtt::subscribe(app, self::args(a)?).await,
        "mqtt_publish" => crate::mqtt::publish(app, req(a)?, UI_SOURCE).await,
        // UI only, like the takeover: no assistant tool changes a controller's trust.
        "takeover_health" => crate::takeover::health(app, self::args(a)?).await,
        "trust_broker" => crate::takeover::trust_broker(app, self::args(a)?, UI_SOURCE).await,
        "network_scan" => crate::netscan::scan(app, self::args(a)?).await,
        "network_scan_stop" => Ok(crate::netscan::stop()),
        "speed_test" => crate::speedtest::speed_test(app, self::args(a)?).await,
        "speed_test_history" => crate::speedtest::history(app, self::args(a)?),
        "speed_test_settings" => crate::speedtest::settings(app, req(a)?),
        "wifi_channels" => crate::wifi::wifi_channels(app, self::args(a)?).await,
        // Boxed where it's made: an SSH connect makes a large future (#120).
        "lan_terminal_open" => crate::lan_terminal::open_boxed(app, req(a)?).await,
        "lan_terminal_input" => crate::lan_terminal::input(req(a)?),
        "lan_terminal_resize" => crate::lan_terminal::resize(req(a)?),
        "lan_terminal_close" => crate::lan_terminal::close(req(a)?),
        "lan_logins" => crate::lan_terminal::logins(app),
        "forget_lan_login" => crate::lan_terminal::forget_login(app, req(a)?),
        "forget_host_key" => crate::lan_terminal::forget_host_key(app, req(a)?),
        "doctor" => crate::doctor::doctor(app, self::args(a)?).await,
        "doctor_export" => crate::doctor::export(app, req(a)?).await,
        "library_drivers" => Ok(actions::library_drivers(app)),
        "import_driver" => actions::import_driver(app, req(a)?),
        "browse_drivers" => {
            let a = self::args(a)?;
            apart(move || crate::driver_library::browse(app, a)).await
        }
        "download_drivers" => {
            let a = self::args(a)?;
            apart(move || crate::driver_library::download(app, a)).await
        }
        "driver_downloads" => {
            let a = self::args(a)?;
            apart(move || crate::driver_library::status(app, a)).await
        }
        "add_driver" => actions::add_driver(app, req(a)?, UI_SOURCE).await,
        "driver_icons" => actions::driver_icons(app, self::args(a)?).await,
        "send_command" => actions::send_command(app, req(a)?, UI_SOURCE).await,
        "device_state" => actions::device_state(app, req(a)?).await,
        "driver_tabs" => actions::driver_tabs(app, req(a)?).await,
        "driver_docs" => actions::driver_docs(app, req(a)?).await,
        "refresh_project" => actions::refresh_project(app, self::args(a)?).await,
        "agent_view" => actions::agent_view(app, req(a)?).await,
        "agent_catalog" => actions::agent_catalog(app, self::args(a)?).await,
        "room_navigator" => actions::room_navigator(app, req(a)?).await,
        "room_wallpaper" => actions::room_wallpaper(app, req(a)?).await,
        "room_live_menus" => actions::room_live_menus(app, req(a)?).await,
        "room_touch_screen" => crate::touch_screen::room_touch_screen(app, req(a)?).await,
        "list_source_content" => crate::sources::list_source_content(app, req(a)?).await,
        "source_artwork" => crate::sources::source_artwork(app, req(a)?).await,
        "play_source_content" => crate::sources::play_source_content(app, req(a)?, UI_SOURCE).await,
        "room_remote_info" => crate::remotes::room_remote_info(app, req(a)?).await,
        "copy_room_navigator" => {
            crate::navigators::copy_room_navigator(app, req(a)?, UI_SOURCE).await
        }
        "refresh_navigators" => {
            crate::navigators::refresh_navigators(app, self::args(a)?, UI_SOURCE).await
        }
        "favorites" => crate::navigators::favorites(app, self::args(a)?).await,
        "update_favorites" => {
            crate::navigators::update_favorites(app, self::args(a)?, UI_SOURCE).await
        }
        "reset_favorites" => {
            crate::navigators::reset_favorites(app, self::args(a)?, UI_SOURCE).await
        }
        "clear_user_favorites" => {
            crate::navigators::clear_user_favorites(app, req(a)?, UI_SOURCE).await
        }
        "custom_buttons" => crate::navigators::custom_buttons(app, self::args(a)?).await,
        "wallpapers" => actions::wallpapers(app, req(a)?).await,
        "wallpaper_image" => actions::wallpaper_image(app, req(a)?).await,
        "set_room_wallpaper" => actions::set_room_wallpaper(app, req(a)?, UI_SOURCE).await,
        "project_settings" => {
            let a = self::args(a)?;
            apart(move || crate::project_settings::project_settings(app, a)).await
        }
        "find_postcode" => crate::project_settings::find_postcode_action(req(a)?).await,
        "lighting_defaults" => {
            let a = self::args(a)?;
            apart(move || crate::lighting_defaults::lighting_defaults(app, a)).await
        }
        "set_lighting_defaults" => {
            let a = req(a)?;
            apart(move || crate::lighting_defaults::set_lighting_defaults(app, a)).await
        }
        "apply_lighting_defaults" => {
            let a = self::args(a)?;
            apart(move || crate::lighting_defaults::apply_lighting_defaults(app, a, UI_SOURCE)).await
        }
        "set_project_settings" => {
            let a = req(a)?;
            apart(move || crate::project_settings::set_project_settings(app, a, UI_SOURCE)).await
        }
        "add_wallpaper" => actions::add_wallpaper(app, req(a)?, UI_SOURCE).await,
        "remove_wallpaper" => actions::remove_wallpaper(app, req(a)?, UI_SOURCE).await,
        "history" => actions::history(app, req(a)?).await,
        "camera" => crate::cameras::camera(app, req(a)?).await,
        "camera_url" => crate::cameras::camera_url(app, req(a)?).await,
        "camera_snapshot" => {
            let a = req(a)?;
            apart(move || crate::cameras::camera_snapshot(app, a)).await
        }
        "cameras" => {
            let a = self::args(a)?;
            apart(move || crate::camera_live::cameras(app, a)).await
        }
        "camera_live" => {
            let a = req(a)?;
            apart(move || crate::camera_live::camera_live(app, a)).await
        }
        "camera_check" => {
            let a = req(a)?;
            apart(move || crate::camera_live::camera_check(app, a)).await
        }
        "camera_login" => {
            let a = req(a)?;
            apart(move || crate::camera_live::camera_login(app, a)).await
        }
        "camera_forget_login" => {
            let a = req(a)?;
            apart(move || crate::camera_live::camera_forget_login(app, a)).await
        }
        "camera_live_stop" => Ok(crate::camera_live::camera_live_stop(req(a)?)),
        "set_keypad_leds" => crate::keypad_leds::set_keypad_leds(app, req(a)?, UI_SOURCE).await,
        "set_light_leds" => crate::light_leds::set_light_leds(app, req(a)?, UI_SOURCE).await,
        "set_camera" => crate::cameras::set_camera(app, req(a)?, UI_SOURCE).await,
        "driver_projects" => driver_dev::driver_projects(app, self::args(a)?).await,
        "driver_dev_tools" => Ok(driver_dev::driver_dev_tools()),
        "new_driver_project" => driver_dev::new_driver_project(app, req(a)?).await,
        "add_driver_project" => driver_dev::add_driver_project(app, req(a)?),
        "remove_driver_project" => driver_dev::remove_driver_project(app, req(a)?),
        "build_driver" => driver_dev::build_driver(app, req(a)?).await,
        "driver_build_log" => driver_dev::driver_build_log(app, req(a)?),
        "push_driver" => driver_dev::push_driver(app, req(a)?, UI_SOURCE).await,
        "watch_driver" => driver_dev::watch_driver(app, req(a)?, UI_SOURCE).await,
        "driver_event_tap" => driver_dev::driver_event_tap(app, req(a)?, UI_SOURCE).await,
        "driver_bench" => driver_dev::driver_bench(app, req(a)?).await,
        "driver_tests" => driver_dev::driver_tests(app, req(a)?),
        "add_driver_test_step" => driver_dev::add_driver_test_step(app, req(a)?),
        "save_driver_tests" => driver_dev::save_driver_tests(app, req(a)?),
        "run_driver_tests" => driver_dev::run_driver_tests(app, req(a)?, UI_SOURCE).await,
        "work_on_registry_driver" => driver_dev::work_on_registry_driver(app, req(a)?).await,
        "prepare_driver_pull_request" => {
            driver_dev::prepare_driver_pull_request(app, req(a)?).await
        }
        "open_driver_pull_request" => driver_dev::open_driver_pull_request(app, req(a)?).await,
        other => return Err(format!("unknown action {other}")),
    };
    if matches!(
        name.as_str(),
        "propose_changes"
            | "load_backup"
            | "undo_change"
            | "import_scenes"
            | "export_scenes"
            | "apply_driver_swap"
            | "load_plan"
            | "export_plan"
            | "clear_project"
            | "apply_migration"
            | "backup_project"
            | "download_logs"
            | "install_driver"
            | "update_driver"
            | "update_drivers"
            | "start_os_update"
            | "cancel_os_update"
            | "zwave_control"
            | "zwave_bind"
            | "diagnostics_ignore"
            | "reset_zigbee_counters"
            | "log_level"
            | "controller_action"
            | "change_controller_file"
            | "download_controller_file"
            | "mqtt_publish"
            | "trust_broker"
            | "add_driver"
            | "import_driver"
            | "download_drivers"
            | "send_command"
            | "set_keypad_leds"
            | "set_light_leds"
            | "copy_room_navigator"
            | "refresh_navigators"
            | "update_favorites"
            | "reset_favorites"
            | "clear_user_favorites"
            | "new_driver_project"
            | "build_driver"
            | "push_driver"
            | "watch_driver"
            | "driver_event_tap"
            | "run_driver_tests"
            | "work_on_registry_driver"
            | "prepare_driver_pull_request"
            | "open_driver_pull_request"
    ) {
        app.log(
            UI_SOURCE,
            &name,
            String::new(),
            r.is_ok(),
            t.elapsed().as_millis() as u64,
        );
    }
    r.map_err(err)
}

#[derive(Deserialize)]
pub struct LogStart {
    pub director: Option<String>,
    pub file: String,
}

/// Follow a controller log file live; lines arrive as `controller-log` events. UI only: logs can
/// hold driver secrets, so no assistant tool reads them.
pub async fn controller_log_start(app: &Arc<App>, a: LogStart) -> R<u64> {
    crate::system::start_tail(app, a.director, a.file)
        .await
        .map_err(err)
}

pub async fn controller_log_stop(a: Num) -> R<()> {
    crate::system::stop_tail(a.id);
    Ok(())
}

#[derive(Deserialize)]
pub struct TerminalOpen {
    pub director: Option<String>,
    pub cols: u32,
    pub rows: u32,
    pub confirmed: bool,
}

/// Open a root shell on the controller for the window's terminal; output arrives as
/// `terminal-output` events. UI only: no assistant tool opens one. On an Approve Director the
/// first call in a run fails with `CONFIRM_ROOT_SHELL:` until `confirmed` is true.
pub async fn terminal_open(app: &Arc<App>, a: TerminalOpen) -> R<Value> {
    crate::terminal::open(app, a.director, a.cols, a.rows, a.confirmed)
        .await
        .map_err(err)
}

#[derive(Deserialize)]
pub struct TerminalInput {
    pub id: u64,
    pub data: String,
}

pub async fn terminal_input(a: TerminalInput) -> R<()> {
    crate::terminal::input(a.id, a.data).map_err(err)
}

#[derive(Deserialize)]
pub struct TerminalResize {
    pub id: u64,
    pub cols: u32,
    pub rows: u32,
}

pub async fn terminal_resize(a: TerminalResize) -> R<()> {
    crate::terminal::resize(a.id, a.cols, a.rows).map_err(err)
}

pub async fn terminal_close(a: Num) -> R<()> {
    crate::terminal::close(a.id);
    Ok(())
}

#[derive(Deserialize)]
pub struct UiContext {
    pub context: Value,
}

/// The UI reports what it shows, so assistants can resolve "this" and "here".
pub async fn set_ui_context(app: &Arc<App>, a: UiContext) -> R<()> {
    *app.ui.write().unwrap() = a.context;
    Ok(())
}

pub async fn approvals(app: &Arc<App>) -> R<Vec<Approval>> {
    let mut all = app.approvals.list();
    if let Some(p) = crate::scope::current() {
        all.retain(|a| a.director_id == p);
    }
    Ok(all)
}

#[derive(Deserialize)]
pub struct Decide {
    pub id: String,
    pub approve: bool,
    pub note: Option<String>,
}

pub async fn decide_approval(app: &Arc<App>, a: Decide) -> R<bool> {
    if let Some(p) = crate::scope::current() {
        if app.approvals.get(&a.id).is_none_or(|x| x.director_id != p) {
            return Err(format!("no change {} is waiting on this site", a.id));
        }
    }
    Ok(app
        .approvals
        .decide(&a.id, a.approve, a.note.filter(|n| !n.trim().is_empty())))
}

pub async fn activity(app: &Arc<App>) -> R<Vec<Activity>> {
    let mut all = app.activity();
    if let Some(p) = crate::scope::current() {
        all.retain(|a| a.site.as_deref() == Some(p.as_str()));
    }
    Ok(all)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAgent {
    pub provider: Option<Provider>,
    pub claude_path: Option<String>,
    pub codex_path: Option<String>,
    pub model: Option<String>,
}

pub async fn update_agent(app: &Arc<App>, a: UpdateAgent) -> R<()> {
    app.update_config(|c| {
        if let Some(p) = a.provider {
            c.agent.provider = p;
        }
        if let Some(p) = a.claude_path {
            c.agent.claude_path = Some(p).filter(|s| !s.is_empty());
        }
        if let Some(p) = a.codex_path {
            c.agent.codex_path = Some(p).filter(|s| !s.is_empty());
        }
        if let Some(m) = a.model {
            c.agent.model = Some(m).filter(|s| !s.is_empty());
        }
    })
    .map(|_| ())
    .map_err(err)
}

pub async fn agent_providers(app: &Arc<App>) -> R<Vec<ProviderStatus>> {
    Ok(agent::providers(app).await)
}

pub async fn agent_list(app: &Arc<App>) -> R<Vec<ConversationInfo>> {
    Ok(app.agents.list())
}

#[derive(Deserialize)]
pub struct AgentNew {
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub async fn agent_new(app: &Arc<App>, a: AgentNew) -> R<ConversationInfo> {
    Ok(app.agents.start(
        a.provider.unwrap_or(app.config().agent.provider),
        a.model,
        a.effort,
    ))
}

#[derive(Deserialize)]
pub struct AgentConfigure {
    pub id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub async fn agent_configure(app: &Arc<App>, a: AgentConfigure) -> R<ConversationInfo> {
    app.agents
        .configure(&a.id, a.model, a.effort)
        .await
        .map_err(err)
}

#[derive(Deserialize)]
pub struct AgentSend {
    pub id: String,
    pub text: String,
    pub attachments: Option<Vec<String>>,
}

pub async fn agent_send(app: &Arc<App>, a: AgentSend) -> R<()> {
    app.agents
        .send(app, &a.id, a.text, a.attachments.unwrap_or_default())
        .await
        .map_err(err)
}

pub async fn agent_stop(app: &Arc<App>, a: Id) -> R<()> {
    app.agents.stop(&a.id).await;
    Ok(())
}

pub async fn agent_delete(app: &Arc<App>, a: Id) -> R<()> {
    app.agents.remove(&a.id).await;
    Ok(())
}

#[derive(Serialize)]
pub struct GrantView {
    id: String,
    client_name: String,
    created: chrono::DateTime<chrono::Utc>,
    last_used: Option<chrono::DateTime<chrono::Utc>>,
}

/// MCP clients signed in through the browser.
pub async fn mcp_grants(app: &Arc<App>) -> R<Vec<GrantView>> {
    Ok(app
        .config()
        .mcp
        .grants
        .into_iter()
        .map(|g| GrantView {
            id: g.id,
            client_name: g.client_name,
            created: g.created,
            last_used: g.last_used,
        })
        .collect())
}

pub async fn mcp_revoke(app: &Arc<App>, a: Id) -> R<()> {
    app.update_config(|c| c.mcp.grants.retain(|g| g.id != a.id))
        .map(|_| ())
        .map_err(err)
}

// --- Controller takeover (SSH + cert swap) ---------------------------------------------
// Deliberately not exposed to the agent or MCP: a takeover writes to a controller and
// reboots it, so it runs only from an explicit, confirmed user action in the UI.

#[derive(Deserialize)]
pub struct Host {
    pub host: String,
}

/// The controller's MAC, as its site supplies it or from the neighbour table (Control4 OUI
/// only), so the takeover form can offer the MAC-derived root password without the owner
/// reading it off a label.
pub async fn mac_for_host(app: &Arc<App>, a: Host) -> R<Option<String>> {
    Ok(crate::takeover::mac_for(app, &a.host).await)
}

/// Whether openComposer has a takeover CA yet, and where it came from.
pub async fn takeover_status(app: &Arc<App>) -> R<Value> {
    let ca = crate::takeover::stored_ca(app).map_err(err)?;
    Ok(json!({
        "has_ca": ca.is_some(),
        "ca_label": ca.as_ref().map(|c| c.label.clone()),
        "ca_cn": ca.and_then(|c| c4_takeover::ca::common_name_of(&c.cert_pem)),
    }))
}

#[derive(Deserialize)]
pub struct Folder {
    pub folder: String,
}

/// Adopt an existing "Gary tool" `Certs` folder's CA (`public.pem` + `private.key`), so
/// certs openComposer issues chain to a CA the controller already trusts.
pub async fn adopt_gary_ca(app: &Arc<App>, a: Folder) -> R<crate::takeover::AdoptReport> {
    crate::takeover::adopt_gary_ca(app, &PathBuf::from(a.folder)).map_err(err)
}

#[derive(Deserialize)]
pub struct TakeOver {
    pub params: crate::takeover::Params,
    pub confirm: bool,
}

/// Take over a controller: install the CA into its trust chains and import a client cert.
/// `confirm` must be true: this writes to the controller and may reboot it.
pub async fn take_over_controller(app: &Arc<App>, a: TakeOver) -> R<crate::takeover::Report> {
    if !a.confirm {
        return Err("the takeover changes the controller and reboots it: confirm it first".into());
    }
    crate::takeover::run(app, a.params).await.map_err(err)
}

#[derive(Deserialize)]
pub struct Revert {
    pub params: crate::takeover::RevertParams,
    pub confirm: bool,
}

/// Undo a takeover: remove the CA from the controller's trust chains (and the MQTT signing
/// cert), turn password SSH back off on OS 4.2+, and reboot if anything changed. `confirm`
/// must be true.
pub async fn revert_takeover(app: &Arc<App>, a: Revert) -> R<crate::takeover::Report> {
    if !a.confirm {
        return Err("reverting changes the controller and reboots it: confirm it first".into());
    }
    crate::takeover::revert(app, a.params).await.map_err(err)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverAutoUpdate {
    pub enabled: bool,
    pub every_hours: Option<u32>,
}

/// Scheduled driver updates (see `driver_updates`): on or off, and how often.
pub async fn set_driver_auto_update(app: &Arc<App>, a: DriverAutoUpdate) -> R<()> {
    app.update_config(|c| {
        c.driver_updates.auto = a.enabled;
        if let Some(h) = a.every_hours {
            c.driver_updates.every_hours = h.clamp(1, 24 * 30);
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[derive(Deserialize)]
pub struct Enabled {
    pub enabled: bool,
}

/// Settings: show Snap One service status, or never ask its page.
pub async fn set_service_status(app: &Arc<App>, a: Enabled) -> R<()> {
    app.update_config(|c| c.service_status = a.enabled).map(|_| ()).map_err(err)
}

/// Install an update downloaded in the background when the app quits normally.
pub async fn set_install_on_quit(app: &Arc<App>, a: Enabled) -> R<()> {
    app.update_config(|c| c.updates.install_on_quit = a.enabled)
        .map(|_| ())
        .map_err(err)
}

#[derive(Deserialize)]
pub struct SetAppearance {
    pub appearance: Appearance,
}

/// Keep Settings › Appearance; returns it as kept. The window applies what only it can.
pub async fn set_appearance(app: &Arc<App>, a: SetAppearance) -> R<Appearance> {
    let appearance = a.appearance.normalized();
    app.update_config(|c| c.appearance = appearance.clone())
        .map_err(err)?;
    Ok(appearance)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportBranding {
    pub dealer: String,
    pub contact: String,
    pub logo_path: Option<String>,
    pub clear_logo: bool,
}

/// The header on reports: dealer name, a contact line and a logo. `logo_path` replaces the logo
/// with that image file; `clear_logo` removes it.
pub async fn set_report_branding(app: &Arc<App>, a: ReportBranding) -> R<()> {
    let logo = match a.logo_path {
        Some(path) => Some(logo_data_url(&path)?),
        None => None,
    };
    app.update_config(|c| {
        c.reports.dealer = a.dealer.trim().into();
        c.reports.contact = a.contact.trim().into();
        if a.clear_logo {
            c.reports.logo = None;
        }
        if logo.is_some() {
            c.reports.logo = logo;
        }
    })
    .map(|_| ())
    .map_err(err)
}

/// A logo kept in the config as a `data:` URL, so a report renders and prints with no file.
fn logo_data_url(path: &str) -> R<String> {
    const MAX: u64 = 512 * 1024;
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return Err("Use a PNG, JPEG, SVG, WebP or GIF image for the logo.".into()),
    };
    let size = std::fs::metadata(path)
        .map_err(|e| format!("couldn't read {path}: {e}"))?
        .len();
    if size > MAX {
        return Err(format!(
            "That image is {} KB; use one under {} KB.",
            size / 1024,
            MAX / 1024
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("couldn't read {path}: {e}"))?;
    use base64::Engine;
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugReportArgs {
    pub include_log: bool,
}

/// Everything "Report a bug" attaches, anonymized, for the person to read first.
pub async fn bug_report(
    app: &Arc<App>,
    version: &str,
    a: BugReportArgs,
) -> R<crate::bugreport::BugReport> {
    Ok(crate::bugreport::collect(app, version, a.include_log).await)
}

/// The tail of the diagnostic log (the newest rolling files), for the UI's "copy logs" so a
/// tester can hand back what happened on a packaged build. Account passwords never reach the
/// log: the takeover path keeps them out.
pub async fn get_logs(app: &Arc<App>) -> R<String> {
    let dir = app.paths.logs();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(err)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort(); // rolling files are date-suffixed, so lexical order is chronological
    let mut text = String::new();
    for p in files.iter().rev().take(2).rev() {
        if let Ok(s) = std::fs::read_to_string(p) {
            text.push_str(&s);
        }
    }
    if text.is_empty() {
        return Ok(format!(
            "No log entries yet. Logs are written under {}",
            dir.display()
        ));
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(4000);
    Ok(lines[start..].join("\n"))
}

/// A command's result as JSON, as the UI receives it.
pub fn out<T: Serialize>(r: R<T>) -> R<Value> {
    r.and_then(|v| serde_json::to_value(v).map_err(err))
}

/// Run a command by name with its arguments as the UI sends them. Commands that need the window
/// or the build's version are not here: the caller handles those first.
pub async fn invoke(app: &Arc<App>, cmd: &str, a: Value) -> R<Value> {
    match cmd {
        "import_identity_pem" => out(import_identity_pem(app, req(a)?).await),
        "import_identity_p12" => out(import_identity_p12(app, req(a)?).await),
        "import_identity_files" => out(import_identity_files(app, req(a)?).await),
        "discover_certs" => out(discover_certs().await),
        "add_director" => out(add_director(app, req(a)?).await),
        "update_director" => out(update_director(app, req(a)?).await),
        "remove_director" => out(remove_director(app, req(a)?).await),
        "set_active_director" => out(set_active_director(app, req(a)?).await),
        "forget_fingerprint" => out(forget_fingerprint(app, req(a)?).await),
        "connect_director" => connect_director(app, req(a)?).await,
        "disconnect_director" => out(disconnect_director(app, req(a)?).await),
        "finish_setup" => out(finish_setup(app, req(a)?).await),
        "discover_controllers" => discover_controllers().await,
        "action" => action(app, req(a)?).await,
        "controller_log_start" => out(controller_log_start(app, req(a)?).await),
        "controller_log_stop" => out(controller_log_stop(req(a)?).await),
        "terminal_open" => terminal_open(app, req(a)?).await,
        "terminal_input" => out(terminal_input(req(a)?).await),
        "terminal_resize" => out(terminal_resize(req(a)?).await),
        "terminal_close" => out(terminal_close(req(a)?).await),
        "set_ui_context" => out(set_ui_context(app, req(a)?).await),
        "approvals" => out(approvals(app).await),
        "decide_approval" => out(decide_approval(app, req(a)?).await),
        "activity" => out(activity(app).await),
        "update_agent" => out(update_agent(app, req(a)?).await),
        "agent_providers" => out(agent_providers(app).await),
        "agent_list" => out(agent_list(app).await),
        "agent_new" => out(agent_new(app, req(a)?).await),
        "agent_configure" => out(agent_configure(app, req(a)?).await),
        "agent_send" => out(agent_send(app, req(a)?).await),
        "agent_stop" => out(agent_stop(app, req(a)?).await),
        "agent_delete" => out(agent_delete(app, req(a)?).await),
        "mcp_grants" => out(mcp_grants(app).await),
        "mcp_revoke" => out(mcp_revoke(app, req(a)?).await),
        "mac_for_host" => out(mac_for_host(app, req(a)?).await),
        "takeover_status" => takeover_status(app).await,
        "adopt_gary_ca" => out(adopt_gary_ca(app, req(a)?).await),
        "take_over_controller" => out(take_over_controller(app, req(a)?).await),
        "revert_takeover" => out(revert_takeover(app, req(a)?).await),
        "set_driver_auto_update" => out(set_driver_auto_update(app, req(a)?).await),
        "set_install_on_quit" => out(set_install_on_quit(app, req(a)?).await),
        "set_service_status" => out(set_service_status(app, req(a)?).await),
        "set_appearance" => out(set_appearance(app, req(a)?).await.map(|_| ())),
        "set_report_branding" => out(set_report_branding(app, req(a)?).await),
        "get_logs" => out(get_logs(app).await),
        other => Err(format!("unknown command {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_ui_argument_names() {
        let u: UpdateDirector =
            req(json!({ "id": "a", "webApi": false, "webApiAddr": "h:443" })).unwrap();
        assert_eq!(
            (u.web_api, u.web_api_addr.as_deref()),
            (Some(false), Some("h:443"))
        );
        let d: DriverAutoUpdate = req(json!({ "enabled": true, "everyHours": null })).unwrap();
        assert!(d.enabled && d.every_hours.is_none());
        let b: ReportBranding =
            req(json!({ "dealer": "", "contact": "", "logoPath": null, "clearLogo": true }))
                .unwrap();
        assert!(b.clear_logo);
        let a: Action = req(json!({ "name": "approvals" })).unwrap();
        assert!(a.args.is_none());
    }
}
