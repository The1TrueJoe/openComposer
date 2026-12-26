//! Commands the UI invokes. Project reads and changes go through [`actions`] — the
//! same code the MCP tools use — with the UI as the source.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::State;

use opencomposer_core::actions;
use opencomposer_core::driver_dev;
use opencomposer_core::agent::{self, ConversationInfo, ProviderStatus};
use opencomposer_core::approvals::Approval;
use opencomposer_core::certs;
use opencomposer_core::config::{AccessMode, Appearance, Config, Provider, SavedDirector, ThemeMode};
use opencomposer_core::state::{Activity, App, AppError};

type S<'a> = State<'a, Arc<App>>;
type R<T> = Result<T, String>;

use opencomposer_core::approvals::UI_SOURCE;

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
    mcp: opencomposer_core::mcp_status::McpStatus,
    connected: Vec<String>,
    stdio_command: String,
}

#[tauri::command]
pub async fn app_status(app: S<'_>, handle: tauri::AppHandle) -> R<AppStatus> {
    let id = app.identity.read().unwrap().clone();
    let identity = IdentityStatus {
        loaded: id.is_some(),
        unlocked: app.identity_unlocked(),
        label: id.as_ref().map(|i| i.label.clone()),
        fingerprint: id.as_ref().and_then(|i| i.identity().ok()).map(|i| i.fingerprint()),
        error: app.identity_error.read().unwrap().clone(),
    };
    Ok(AppStatus {
        // The bundle's version: CI stamps dev builds with their build number.
        version: handle.package_info().version.to_string(),
        config: app.config(),
        identity,
        mcp: opencomposer_core::mcp_status::status(),
        connected: app.connected().await,
        stdio_command: opencomposer_core::proc::self_exe().map(|p| p.display().to_string()).unwrap_or_default(),
    })
}

#[tauri::command]
pub async fn import_identity_pem(app: S<'_>, cert: String, key: Option<String>) -> R<()> {
    let key = key.unwrap_or_else(|| cert.clone());
    let id = certs::from_pem_files(&PathBuf::from(&cert), &PathBuf::from(&key)).map_err(err)?;
    app.set_identity(id).map_err(err)
}

/// Any picked or dropped certificate files (see `certs::from_files`). A .p12 without a
/// password fails with a message starting `NEEDS_PASSWORD:` so the UI can ask for it.
#[tauri::command]
pub async fn import_identity_files(app: S<'_>, paths: Vec<String>, password: Option<String>) -> R<()> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let id = certs::from_files(&paths, password.as_deref()).map_err(err)?;
    app.set_identity(id).map_err(err)
}

/// Client certificates found where Composer Pro keeps one, so the owner can reuse their dealer
/// identity. Local and read-only (metadata, not keys); deliberately not an MCP/agent tool.
#[tauri::command]
pub async fn discover_certs() -> R<Vec<certs::FoundCert>> {
    Ok(certs::discover())
}

#[tauri::command]
pub async fn import_identity_p12(app: S<'_>, path: String, password: String) -> R<()> {
    let id = certs::from_p12(&PathBuf::from(path), &password).map_err(err)?;
    app.set_identity(id).map_err(err)
}

#[tauri::command]
pub async fn add_director(app: S<'_>, name: String, host: String, mode: Option<AccessMode>) -> R<SavedDirector> {
    let d = SavedDirector {
        id: uuid::Uuid::new_v4().to_string(),
        name: if name.trim().is_empty() { host.clone() } else { name.trim().into() },
        host: host.trim().into(),
        fingerprint: None,
        mode: mode.unwrap_or(AccessMode::Approve),
        web_api: true,
        web_api_addr: None,
        web_api_fingerprint: None,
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

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn update_director(
    app: S<'_>,
    id: String,
    name: Option<String>,
    host: Option<String>,
    mode: Option<AccessMode>,
    web_api: Option<bool>,
    web_api_addr: Option<String>,
) -> R<()> {
    let host_changed = host.is_some();
    app.update_config(|c| {
        if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
            if let Some(n) = name {
                d.name = n;
            }
            if let Some(h) = host {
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
        }
    })
    .map_err(err)?;
    if host_changed {
        app.disconnect(&id).await;
    }
    Ok(())
}

#[tauri::command]
pub async fn remove_director(app: S<'_>, id: String) -> R<()> {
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

#[tauri::command]
pub async fn set_active_director(app: S<'_>, id: String) -> R<()> {
    app.update_config(|c| c.active_director = Some(id)).map(|_| ()).map_err(err)
}

/// Forget the pinned controller certificate (after a controller is replaced or reset).
#[tauri::command]
pub async fn forget_fingerprint(app: S<'_>, id: String) -> R<()> {
    app.disconnect(&id).await;
    app.update_config(|c| {
        if let Some(d) = c.directors.iter_mut().find(|d| d.id == id) {
            d.fingerprint = None;
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[tauri::command]
pub async fn connect_director(app: S<'_>, id: String) -> R<Value> {
    actions::director_info(&app, actions::DirectorArg { director: Some(id) }).await.map_err(err)
}

#[tauri::command]
pub async fn disconnect_director(app: S<'_>, id: String) -> R<()> {
    app.disconnect(&id).await;
    Ok(())
}

/// Find controllers on the LAN by SDDP. Controllers answer `*` or their exact type, not a
/// prefix wildcard, so search for everything and keep the controllers.
#[tauri::command]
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
        // to connect to — don't list them. A controller that didn't answer the status probe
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
            let v: Option<Value> = async { http.get(format!("https://{addr}/api/v1/status")).send().await.ok()?.json().await.ok() }.await;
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
    if v.is_null() { Ok(T::default()) } else { serde_json::from_value(v).map_err(err) }
}

fn req<T: serde::de::DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| format!("bad arguments: {e}"))
}

/// One entry point for every project action, mirroring the MCP tools.
#[tauri::command]
pub async fn action(app: S<'_>, name: String, args: Option<Value>) -> R<Value> {
    let a = args.unwrap_or(Value::Null);
    let app: &Arc<App> = &app;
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
        "registry_driver" => actions::registry_driver(app, self::args(a)?).await,
        "list_backups" => Ok(actions::list_backups(app)),
        "backup_project" => actions::backup_now(app, self::args(a)?, UI_SOURCE).await,
        "zwave" => actions::zwave(app, self::args(a)?).await,
        "zwave_control" => actions::zwave_control(app, req(a)?, UI_SOURCE).await,
        "zwave_bind" => actions::zwave_bind(app, req(a)?, UI_SOURCE).await,
        "diagnostics_ignore" => actions::diagnostics_ignore(app, req(a)?, UI_SOURCE).await,
        "reset_zigbee_counters" => actions::reset_zigbee_counters(app, self::args(a)?, UI_SOURCE).await,
        "compare_projects" => actions::compare(app, req(a)?).await,
        "director_read" => actions::director_read(app, req(a)?).await,
        "propose_changes" => actions::propose(app, req(a)?, UI_SOURCE).await,
        "load_backup" => actions::load_backup(app, req(a)?, UI_SOURCE).await,
        "undo_change" => actions::undo_change(app, req(a)?, UI_SOURCE).await,
        "export_scenes" => actions::export_scenes(app, self::args(a)?).await,
        "import_scenes" => actions::import_scenes(app, req(a)?, UI_SOURCE).await,
        "plan_driver_swap" => actions::plan_driver_swap(app, req(a)?).await,
        "apply_driver_swap" => actions::apply_driver_swap(app, req(a)?, UI_SOURCE).await,
        "clear_project" => actions::clear_project(app, self::args(a)?, UI_SOURCE).await,
        "plan_migration" => opencomposer_core::migration::plan_migration(app, req(a)?).await,
        "apply_migration" => opencomposer_core::migration::apply_migration(app, req(a)?, UI_SOURCE).await,
        "driver_status" => actions::driver_status(app, req(a)?).await,
        "install_driver" => actions::install_driver(app, req(a)?, UI_SOURCE).await,
        "update_driver" => actions::update_driver(app, req(a)?, UI_SOURCE).await,
        "check_driver_updates" => actions::check_driver_updates(app, self::args(a)?).await,
        "update_drivers" => actions::update_drivers(app, self::args(a)?, UI_SOURCE).await,
        "lua_output" => actions::lua_output(app, req(a)?).await,
        "keypad_buttons" => actions::keypad_buttons(app, req(a)?).await,
        "watch_variables" => actions::watch_variables(app, req(a)?).await,
        "controller_drivers" => actions::controller_drivers(app, self::args(a)?).await,
        "download_logs" => actions::download_logs(app, self::args(a)?).await,
        "os_updates" => actions::os_updates(app, self::args(a)?).await,
        "start_os_update" => actions::start_os_update(app, req(a)?, UI_SOURCE).await,
        "os_update_check" => actions::os_update_check(app, req(a)?).await,
        "cancel_os_update" => actions::cancel_os_update(app, self::args(a)?, UI_SOURCE).await,
        "os_update_status" => opencomposer_core::os_update::os_update_status(app, req(a)?).await,
        "log_sources" => actions::device_log_sources(app, self::args(a)?).await,
        "media_channels" => actions::media_channels(app, req(a)?).await,
        "media_scan_settings" => actions::media_scan_settings(app, self::args(a)?).await,
        "log_level" => actions::log_level(app, self::args(a)?, UI_SOURCE).await,
        "project_report" => opencomposer_core::reports::project_report(app, req(a)?).await,
        "controller_system" => opencomposer_core::system::controller_system(app, self::args(a)?).await,
        "controller_action" => opencomposer_core::system::controller_action(app, req(a)?, UI_SOURCE).await,
        "controller_net_test" => opencomposer_core::system::controller_net_test(app, self::args(a)?).await,
        "list_controller_files" => opencomposer_core::files::list_controller_files(app, self::args(a)?).await,
        "read_controller_file" => opencomposer_core::files::read_controller_file(app, req(a)?).await,
        "download_controller_file" => opencomposer_core::files::download_controller_file(app, req(a)?).await,
        "change_controller_file" => opencomposer_core::files::change_controller_file(app, req(a)?, UI_SOURCE).await,
        "controller_shell" => opencomposer_core::shell::controller_shell(app, req(a)?, UI_SOURCE).await,
        "controller_shell_session" => opencomposer_core::shell::controller_shell_session(app, req(a)?, UI_SOURCE).await,
        "mqtt_watch" => opencomposer_core::mqtt::watch(app, self::args(a)?).await,
        "mqtt_snapshot" => opencomposer_core::mqtt::snapshot(app, self::args(a)?).await,
        "mqtt_subscribe" => opencomposer_core::mqtt::subscribe(app, self::args(a)?).await,
        "mqtt_publish" => opencomposer_core::mqtt::publish(app, req(a)?, UI_SOURCE).await,
        // UI only, like the takeover: no assistant tool changes a controller's trust.
        "takeover_health" => opencomposer_core::takeover::health(app, self::args(a)?).await,
        "trust_broker" => opencomposer_core::takeover::trust_broker(app, self::args(a)?, UI_SOURCE).await,
        "network_scan" => opencomposer_core::netscan::scan(app, self::args(a)?).await,
        "network_scan_stop" => Ok(opencomposer_core::netscan::stop()),
        "doctor" => opencomposer_core::doctor::doctor(app, self::args(a)?).await,
        "doctor_export" => opencomposer_core::doctor::export(app, req(a)?).await,
        "library_drivers" => Ok(actions::library_drivers(app)),
        "import_driver" => actions::import_driver(app, req(a)?),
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
        "list_source_content" => opencomposer_core::sources::list_source_content(app, req(a)?).await,
        "source_artwork" => opencomposer_core::sources::source_artwork(app, req(a)?).await,
        "play_source_content" => opencomposer_core::sources::play_source_content(app, req(a)?, UI_SOURCE).await,
        "room_remote_info" => opencomposer_core::remotes::room_remote_info(app, req(a)?).await,
        "copy_room_navigator" => opencomposer_core::navigators::copy_room_navigator(app, req(a)?, UI_SOURCE).await,
        "refresh_navigators" => opencomposer_core::navigators::refresh_navigators(app, self::args(a)?, UI_SOURCE).await,
        "favorites" => opencomposer_core::navigators::favorites(app, self::args(a)?).await,
        "update_favorites" => opencomposer_core::navigators::update_favorites(app, self::args(a)?, UI_SOURCE).await,
        "reset_favorites" => opencomposer_core::navigators::reset_favorites(app, self::args(a)?, UI_SOURCE).await,
        "clear_user_favorites" => opencomposer_core::navigators::clear_user_favorites(app, req(a)?, UI_SOURCE).await,
        "custom_buttons" => opencomposer_core::navigators::custom_buttons(app, self::args(a)?).await,
        "wallpapers" => actions::wallpapers(app, req(a)?).await,
        "wallpaper_image" => actions::wallpaper_image(app, req(a)?).await,
        "set_room_wallpaper" => actions::set_room_wallpaper(app, req(a)?, UI_SOURCE).await,
        "add_wallpaper" => actions::add_wallpaper(app, req(a)?, UI_SOURCE).await,
        "remove_wallpaper" => actions::remove_wallpaper(app, req(a)?, UI_SOURCE).await,
        "history" => actions::history(app, req(a)?).await,
        "camera" => opencomposer_core::cameras::camera(app, req(a)?).await,
        "camera_url" => opencomposer_core::cameras::camera_url(app, req(a)?).await,
        "camera_snapshot" => opencomposer_core::cameras::camera_snapshot(app, req(a)?).await,
        "set_keypad_leds" => opencomposer_core::keypad_leds::set_keypad_leds(app, req(a)?, UI_SOURCE).await,
        "set_light_leds" => opencomposer_core::light_leds::set_light_leds(app, req(a)?, UI_SOURCE).await,
        "set_camera" => opencomposer_core::cameras::set_camera(app, req(a)?, UI_SOURCE).await,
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
        "prepare_driver_pull_request" => driver_dev::prepare_driver_pull_request(app, req(a)?).await,
        "open_driver_pull_request" => driver_dev::open_driver_pull_request(app, req(a)?).await,
        other => return Err(format!("unknown action {other}")),
    };
    if matches!(name.as_str(), "propose_changes" | "load_backup" | "undo_change" | "import_scenes" | "export_scenes" | "apply_driver_swap" | "clear_project" | "apply_migration" | "backup_project" | "download_logs" | "install_driver" | "update_driver" | "update_drivers" | "start_os_update" | "cancel_os_update" | "zwave_control" | "zwave_bind" | "diagnostics_ignore" | "reset_zigbee_counters" | "log_level" | "controller_action" | "change_controller_file" | "download_controller_file" | "mqtt_publish" | "trust_broker" | "add_driver" | "import_driver" | "send_command" | "set_keypad_leds" | "set_light_leds" | "copy_room_navigator" | "refresh_navigators" | "update_favorites" | "reset_favorites" | "clear_user_favorites" | "new_driver_project" | "build_driver" | "push_driver" | "watch_driver" | "driver_event_tap" | "run_driver_tests" | "work_on_registry_driver" | "prepare_driver_pull_request" | "open_driver_pull_request") {
        app.log(UI_SOURCE, &name, String::new(), r.is_ok(), t.elapsed().as_millis() as u64);
    }
    r.map_err(err)
}

/// Follow a controller log file live; lines arrive as `controller-log` events. UI only: logs can
/// hold driver secrets, so no assistant tool reads them.
#[tauri::command]
pub async fn controller_log_start(app: S<'_>, director: Option<String>, file: String) -> R<u64> {
    opencomposer_core::system::start_tail(&app, director, file).await.map_err(err)
}

#[tauri::command]
pub async fn controller_log_stop(id: u64) -> R<()> {
    opencomposer_core::system::stop_tail(id);
    Ok(())
}

/// Open a root shell on the controller for the window's terminal; output arrives as
/// `terminal-output` events. UI only: no assistant tool opens one. On an Approve Director the
/// first call in a run fails with `CONFIRM_ROOT_SHELL:` until `confirmed` is true.
#[tauri::command]
pub async fn terminal_open(app: S<'_>, director: Option<String>, cols: u32, rows: u32, confirmed: bool) -> R<Value> {
    opencomposer_core::terminal::open(&app, director, cols, rows, confirmed).await.map_err(err)
}

#[tauri::command]
pub async fn terminal_input(id: u64, data: String) -> R<()> {
    opencomposer_core::terminal::input(id, data).map_err(err)
}

#[tauri::command]
pub async fn terminal_resize(id: u64, cols: u32, rows: u32) -> R<()> {
    opencomposer_core::terminal::resize(id, cols, rows).map_err(err)
}

#[tauri::command]
pub async fn terminal_close(id: u64) -> R<()> {
    opencomposer_core::terminal::close(id);
    Ok(())
}

/// The UI reports what it shows, so assistants can resolve "this" and "here".
#[tauri::command]
pub async fn set_ui_context(app: S<'_>, context: Value) -> R<()> {
    *app.ui.write().unwrap() = context;
    Ok(())
}

#[tauri::command]
pub async fn approvals(app: S<'_>) -> R<Vec<Approval>> {
    Ok(app.approvals.list())
}

#[tauri::command]
pub async fn decide_approval(app: S<'_>, id: String, approve: bool, note: Option<String>) -> R<bool> {
    Ok(app.approvals.decide(&id, approve, note.filter(|n| !n.trim().is_empty())))
}

#[tauri::command]
pub async fn activity(app: S<'_>) -> R<Vec<Activity>> {
    Ok(app.activity())
}

#[tauri::command]
pub async fn update_mcp(app: S<'_>, port: Option<u16>, lan: Option<bool>, new_token: Option<bool>) -> R<opencomposer_core::mcp_status::McpStatus> {
    app.update_config(|c| {
        if let Some(p) = port {
            c.mcp.port = p;
        }
        if let Some(l) = lan {
            c.mcp.lan = l;
        }
        if new_token == Some(true) {
            c.mcp.token = opencomposer_core::config::new_token();
        }
    })
    .map_err(err)?;
    opencomposer_mcp::restart(app.inner().clone()).await;
    Ok(opencomposer_core::mcp_status::status())
}

#[tauri::command]
pub async fn update_agent(app: S<'_>, provider: Option<Provider>, claude_path: Option<String>, codex_path: Option<String>, model: Option<String>) -> R<()> {
    app.update_config(|c| {
        if let Some(p) = provider {
            c.agent.provider = p;
        }
        if let Some(p) = claude_path {
            c.agent.claude_path = Some(p).filter(|s| !s.is_empty());
        }
        if let Some(p) = codex_path {
            c.agent.codex_path = Some(p).filter(|s| !s.is_empty());
        }
        if let Some(m) = model {
            c.agent.model = Some(m).filter(|s| !s.is_empty());
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[tauri::command]
pub async fn agent_providers(app: S<'_>) -> R<Vec<ProviderStatus>> {
    Ok(agent::providers(&app).await)
}

#[tauri::command]
pub async fn agent_list(app: S<'_>) -> R<Vec<ConversationInfo>> {
    Ok(app.agents.list())
}

#[tauri::command]
pub async fn agent_new(app: S<'_>, provider: Option<Provider>, model: Option<String>, effort: Option<String>) -> R<ConversationInfo> {
    Ok(app.agents.start(provider.unwrap_or(app.config().agent.provider), model, effort))
}

#[tauri::command]
pub async fn agent_configure(app: S<'_>, id: String, model: Option<String>, effort: Option<String>) -> R<ConversationInfo> {
    app.agents.configure(&id, model, effort).await.map_err(err)
}

#[tauri::command]
pub async fn agent_send(app: S<'_>, id: String, text: String, attachments: Option<Vec<String>>) -> R<()> {
    app.agents.send(&app, &id, text, attachments.unwrap_or_default()).await.map_err(err)
}

#[tauri::command]
pub async fn agent_stop(app: S<'_>, id: String) -> R<()> {
    app.agents.stop(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn agent_delete(app: S<'_>, id: String) -> R<()> {
    app.agents.remove(&id).await;
    Ok(())
}

/// MCP clients waiting for sign-in approval.
#[tauri::command]
pub async fn mcp_auth_pending() -> R<Vec<opencomposer_mcp::oauth::AuthRequest>> {
    Ok(opencomposer_mcp::oauth::pending())
}

#[tauri::command]
pub async fn mcp_auth_decide(app: S<'_>, id: String, approve: bool) -> R<bool> {
    let ok = opencomposer_mcp::oauth::decide(&id, approve);
    app.emit("mcp-auth-decided", json!({ "id": id, "approve": approve }));
    Ok(ok)
}

#[derive(Serialize)]
pub struct GrantView {
    id: String,
    client_name: String,
    created: chrono::DateTime<chrono::Utc>,
    last_used: Option<chrono::DateTime<chrono::Utc>>,
}

/// MCP clients signed in through the browser.
#[tauri::command]
pub async fn mcp_grants(app: S<'_>) -> R<Vec<GrantView>> {
    Ok(app
        .config()
        .mcp
        .grants
        .into_iter()
        .map(|g| GrantView { id: g.id, client_name: g.client_name, created: g.created, last_used: g.last_used })
        .collect())
}

#[tauri::command]
pub async fn mcp_revoke(app: S<'_>, id: String) -> R<()> {
    app.update_config(|c| c.mcp.grants.retain(|g| g.id != id)).map(|_| ()).map_err(err)
}

// --- Controller takeover (SSH + cert swap) ---------------------------------------------
// Deliberately not exposed to the agent or MCP: a takeover writes to a controller and
// reboots it, so it runs only from an explicit, confirmed user action in the app.

/// The controller's MAC from the ARP cache (Control4 OUI only), so the takeover form can
/// offer the MAC-derived root password without the owner reading it off a label.
#[tauri::command]
pub async fn mac_for_host(host: String) -> R<Option<String>> {
    Ok(tokio::task::spawn_blocking(move || c4_takeover::authderive::mac_for_host(&host))
        .await
        .unwrap_or(None))
}

/// Whether openComposer has a takeover CA yet, and where it came from.
#[tauri::command]
pub async fn takeover_status(app: S<'_>) -> R<Value> {
    let ca = opencomposer_core::takeover::stored_ca(&app).map_err(err)?;
    Ok(json!({
        "has_ca": ca.is_some(),
        "ca_label": ca.as_ref().map(|c| c.label.clone()),
        "ca_cn": ca.and_then(|c| c4_takeover::ca::common_name_of(&c.cert_pem)),
    }))
}

/// Adopt an existing "Gary tool" `Certs` folder's CA (`public.pem` + `private.key`), so
/// certs openComposer issues chain to a CA the controller already trusts.
#[tauri::command]
pub async fn adopt_gary_ca(app: S<'_>, folder: String) -> R<opencomposer_core::takeover::AdoptReport> {
    opencomposer_core::takeover::adopt_gary_ca(&app, &PathBuf::from(folder)).map_err(err)
}

/// Take over a controller: install the CA into its trust chains and import a client cert.
/// `confirm` must be true — this writes to the controller and may reboot it.
#[tauri::command]
pub async fn take_over_controller(
    app: S<'_>,
    params: opencomposer_core::takeover::Params,
    confirm: bool,
) -> R<opencomposer_core::takeover::Report> {
    if !confirm {
        return Err("the takeover changes the controller and reboots it — confirm it first".into());
    }
    opencomposer_core::takeover::run(app.inner(), params).await.map_err(err)
}

/// Undo a takeover: remove the CA from the controller's trust chains (and the MQTT signing
/// cert), turn password SSH back off on OS 4.2+, and reboot if anything changed. `confirm`
/// must be true.
#[tauri::command]
pub async fn revert_takeover(
    app: S<'_>,
    params: opencomposer_core::takeover::RevertParams,
    confirm: bool,
) -> R<opencomposer_core::takeover::Report> {
    if !confirm {
        return Err("reverting changes the controller and reboots it — confirm it first".into());
    }
    opencomposer_core::takeover::revert(app.inner(), params).await.map_err(err)
}

/// Scheduled driver updates (see `driver_updates`): on or off, and how often.
#[tauri::command]
pub async fn set_driver_auto_update(app: S<'_>, enabled: bool, every_hours: Option<u32>) -> R<()> {
    app.update_config(|c| {
        c.driver_updates.auto = enabled;
        if let Some(h) = every_hours {
            c.driver_updates.every_hours = h.clamp(1, 24 * 30);
        }
    })
    .map(|_| ())
    .map_err(err)
}

// ---- appearance ----------------------------------------------------------------------------

/// Settings › Appearance. The UI has already shown the change; this keeps it and applies what
/// only the window can: the text size (webview zoom) and the title bar's light or dark.
#[tauri::command]
pub async fn set_appearance(app: S<'_>, window: tauri::WebviewWindow, appearance: Appearance) -> R<()> {
    let appearance = appearance.normalized();
    apply_appearance(&window, &appearance);
    app.update_config(|c| c.appearance = appearance).map(|_| ()).map_err(err)
}

/// Zoom for the text size, and the window's theme for the mode. "System" leaves the window to the
/// OS, except on Windows, where the webview is pinned to the OS theme (see `run`).
pub fn apply_appearance(window: &tauri::WebviewWindow, a: &Appearance) {
    let _ = window.set_zoom(a.zoom());
    let _ = match a.mode {
        ThemeMode::Light => window.set_theme(Some(tauri::Theme::Light)),
        ThemeMode::Dark => window.set_theme(Some(tauri::Theme::Dark)),
        ThemeMode::System => {
            let _ = window.set_theme(None);
            match window.theme() {
                Ok(os) if cfg!(target_os = "windows") => window.set_theme(Some(os)),
                _ => Ok(()),
            }
        }
    };
}

/// Run in the page before its own scripts, so `index.html` can set the mode before the first
/// paint. A stale copy after a reload is corrected as soon as the app starts.
pub fn appearance_init_script(a: &Appearance) -> String {
    let json = serde_json::to_string(a).unwrap_or_else(|_| "null".into());
    format!("window.__OC_APPEARANCE__ = {json};")
}

// ---- self-update (see `updates`) ------------------------------------------------------------

#[tauri::command]
pub async fn update_status(updates: State<'_, crate::updates::Updates>) -> R<crate::updates::UpdateStatus> {
    Ok(updates.status())
}

#[tauri::command]
pub async fn check_for_update(handle: tauri::AppHandle) -> R<crate::updates::UpdateStatus> {
    Ok(crate::updates::check(&handle).await)
}

/// Restarts the app on success, so the UI only ever sees an error come back.
#[tauri::command]
pub async fn install_update(handle: tauri::AppHandle) -> R<()> {
    crate::updates::install(&handle).await
}

/// Automatic checks, and with them background downloads: off stops one in progress.
#[tauri::command]
pub async fn set_auto_update(handle: tauri::AppHandle, app: S<'_>, enabled: bool) -> R<()> {
    app.update_config(|c| c.updates.auto_check = enabled).map_err(err)?;
    crate::updates::set_auto(&handle, enabled).await;
    Ok(())
}

/// Install an update downloaded in the background when the app quits normally.
#[tauri::command]
pub async fn set_install_on_quit(app: S<'_>, enabled: bool) -> R<()> {
    app.update_config(|c| c.updates.install_on_quit = enabled).map(|_| ()).map_err(err)
}

/// The header on reports: dealer name, a contact line and a logo. `logo_path` replaces the logo
/// with that image file; `clear_logo` removes it.
#[tauri::command]
pub async fn set_report_branding(app: S<'_>, dealer: String, contact: String, logo_path: Option<String>, clear_logo: bool) -> R<()> {
    let logo = match logo_path {
        Some(path) => Some(logo_data_url(&path)?),
        None => None,
    };
    app.update_config(|c| {
        c.reports.dealer = dealer.trim().into();
        c.reports.contact = contact.trim().into();
        if clear_logo {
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
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return Err("Use a PNG, JPEG, SVG, WebP or GIF image for the logo.".into()),
    };
    let size = std::fs::metadata(path).map_err(|e| format!("couldn't read {path}: {e}"))?.len();
    if size > MAX {
        return Err(format!("That image is {} KB; use one under {} KB.", size / 1024, MAX / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("couldn't read {path}: {e}"))?;
    use base64::Engine;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Print the window (the Reports page lays itself out for paper). The system print dialog
/// offers Save as PDF; WebKit on macOS ignores `window.print()`, so it goes through Tauri.
#[tauri::command]
pub async fn print_window(window: tauri::WebviewWindow) -> R<()> {
    window.print().map_err(err)
}

/// Don't offer this version at launch again or download it (`None` offers everything again).
/// Settings still lists it, so it can be installed later.
#[tauri::command]
pub async fn skip_update(handle: tauri::AppHandle, app: S<'_>, version: Option<String>) -> R<()> {
    app.update_config(|c| c.updates.skipped = version.clone()).map_err(err)?;
    if let Some(v) = &version {
        crate::updates::skip(&handle, v);
    }
    Ok(())
}

/// What changed since the version that ran last, once after an update.
#[tauri::command]
pub async fn whats_new(updates: State<'_, crate::updates::Updates>) -> R<Option<crate::updates::WhatsNew>> {
    Ok(updates.whats_new())
}

#[tauri::command]
pub async fn dismiss_whats_new(updates: State<'_, crate::updates::Updates>) -> R<()> {
    updates.dismiss_whats_new();
    Ok(())
}

/// Open a web link in the default browser: links in release notes and the assistant's replies
/// would otherwise load inside the app's window. Only http(s) and mailto.
#[tauri::command]
pub async fn open_url(url: String) -> R<()> {
    let u = reqwest::Url::parse(&url).map_err(|_| format!("Not a link: {url}"))?;
    if !matches!(u.scheme(), "http" | "https" | "mailto") {
        return Err(format!("openComposer only opens web links, not {}:", u.scheme()));
    }
    let url = u.as_str();
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).spawn().map_err(err)?;
    Ok(())
}

// ---- diagnostics / logs ---------------------------------------------------------------------

/// Everything "Report a bug" attaches, anonymized, for the person to read first.
#[tauri::command]
pub async fn bug_report(app: S<'_>, handle: tauri::AppHandle, include_log: bool) -> R<opencomposer_core::bugreport::BugReport> {
    let version = handle.package_info().version.to_string();
    Ok(opencomposer_core::bugreport::collect(&app, &version, include_log).await)
}

/// Save the report where the person picks; returns the path, or None if they cancelled.
#[tauri::command]
pub async fn save_bug_report(handle: tauri::AppHandle, text: String) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let name = format!("openComposer-diagnostics-{}.txt", chrono::Local::now().format("%Y-%m-%d-%H%M"));
    let picked = tokio::task::spawn_blocking(move || {
        handle.dialog().file().set_title("Save diagnostics").set_file_name(&name).add_filter("Text", &["txt"]).blocking_save_file()
    })
    .await
    .map_err(err)?;
    let Some(path) = picked else { return Ok(None) };
    let path = path.into_path().map_err(err)?;
    std::fs::write(&path, text).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

/// Write the certificate and key as `client.pem` and `client.key` into a folder the person
/// picks, for the container server. The key file is owner-only.
#[tauri::command]
pub async fn export_identity(app: S<'_>, handle: tauri::AppHandle) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let id = app.identity.read().unwrap().clone().ok_or_else(|| err("no certificate yet: import one or take over a controller first"))?;
    let picked = tokio::task::spawn_blocking(move || handle.dialog().file().set_title("Folder for client.pem and client.key").blocking_pick_folder())
        .await
        .map_err(err)?;
    let Some(dir) = picked else { return Ok(None) };
    let dir = dir.into_path().map_err(err)?;
    let (cert, key) = (dir.join("client.pem"), dir.join("client.key"));
    if cert.exists() || key.exists() {
        return Err(err(format!("{} already has a client.pem or client.key; pick an empty folder", dir.display())));
    }
    let tmp = key.with_extension("tmp");
    std::fs::write(&tmp, &id.key_pem).map_err(err)?;
    opencomposer_core::config::restrict(&tmp);
    std::fs::rename(&tmp, &key).map_err(err)?;
    std::fs::write(&cert, &id.cert_pem).map_err(err)?;
    tracing::info!("certificate exported to {}", dir.display());
    Ok(Some(dir.display().to_string()))
}

/// The tail of the diagnostic log (the newest rolling files), for the UI's "copy logs" so a
/// tester can hand back what happened on a packaged build. Account passwords never reach the
/// log — the takeover path keeps them out.
#[tauri::command]
pub async fn get_logs(app: S<'_>) -> R<String> {
    let dir = app.paths.logs();
    let mut files: Vec<PathBuf> =
        std::fs::read_dir(&dir).map_err(err)?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort(); // rolling files are date-suffixed, so lexical order is chronological
    let mut text = String::new();
    for p in files.iter().rev().take(2).rev() {
        if let Ok(s) = std::fs::read_to_string(p) {
            text.push_str(&s);
        }
    }
    if text.is_empty() {
        return Ok(format!("No log entries yet. Logs are written under {}", dir.display()));
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(4000);
    Ok(lines[start..].join("\n"))
}

/// Open the folder holding the log files in the OS file manager, so the person can attach them.
#[tauri::command]
pub async fn open_logs_dir(app: S<'_>) -> R<()> {
    let dir = app.paths.logs();
    #[cfg(target_os = "macos")]
    let prog = "open";
    #[cfg(target_os = "windows")]
    let prog = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let prog = "xdg-open";
    std::process::Command::new(prog).arg(&dir).spawn().map_err(err)?;
    Ok(())
}
