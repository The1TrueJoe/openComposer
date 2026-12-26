//! openComposer: a desktop app (Tauri) over the `c4-director` client and `c4-ops`, with an
//! MCP server and an in-app agent. One process; the only children are the user's own
//! agent CLIs, bound to it (see `proc`).

pub mod actions;
pub mod agent;
pub mod agent_views;
pub mod approvals;
pub mod backups;
pub mod bridge;
pub mod bugreport;
pub mod cameras;
pub mod certs;
#[cfg(feature = "desktop")]
pub mod commands;
pub mod config;
pub mod driver_updates;
pub mod keypad_leds;
pub mod library;
pub mod light_leds;
pub mod mcp;
pub mod migration;
pub mod navigators;
pub mod oauth;
pub mod os_update;
pub mod proc;
pub mod relay;
pub mod remotes;
pub mod reports;
pub mod state;
pub mod system;
pub mod takeover;
#[cfg(feature = "desktop")]
pub mod updates;
pub mod views;
pub mod webui;
pub mod zigbee_status;

/// How openComposer identifies itself to a controller's HTTP services (the web API broker and
/// driver web tabs): the honest product name and version. It deliberately does not impersonate
/// Composer.
pub const USER_AGENT: &str = concat!("openComposer/", env!("CARGO_PKG_VERSION"));

#[cfg(feature = "desktop")]
use tauri::{Emitter, Manager};
#[cfg(feature = "desktop")]
use tauri_plugin_notification::NotificationExt;
use tracing_subscriber::prelude::*;

/// Send logs to stderr (for a terminal launch) and to a rolling daily file under the data
/// dir, so a packaged build still keeps a log the UI can hand back for support. Returns the
/// writer guard, which must stay alive for the file to keep flushing.
pub fn init_logging(paths: &config::Paths) -> tracing_appender::non_blocking::WorkerGuard {
    let filter = tracing_subscriber::EnvFilter::try_from_env("OPENCOMPOSER_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let (file_writer, guard) =
        tracing_appender::non_blocking(tracing_appender::rolling::daily(paths.logs(), "openComposer.log"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
        .init();
    guard
}

#[cfg(feature = "desktop")]
pub fn run() {
    let paths = config::Paths::resolve().expect("app data directory");
    let _log_guard = init_logging(&paths);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "openComposer starting");
    let app = state::App::new(paths);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|handle, _args, _cwd| {
            // A second launch just brings the existing window forward: one app owns the MCP port.
            if let Some(w) = handle.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // The saved appearance, in the page before it paints (index.html reads it).
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("appearance").js_init_script(commands::appearance_init_script(&app.config().appearance)).build())
        .manage(app.clone())
        .setup(move |tauri_app| {
            let handle = tauri_app.handle().clone();
            app.set_emitter(Box::new(move |event, payload| {
                if event == "attention" {
                    let focused = handle.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
                    if !focused {
                        let title = payload["title"].as_str().unwrap_or("A change needs your approval").to_string();
                        let _ = handle.notification().builder().title("openComposer: approval needed").body(title).show();
                    }
                }
                let _ = handle.emit(event, payload);
            }));
            tauri::async_runtime::spawn(mcp::restart(app.clone()));
            app.unlock_identity();
            tauri_app.manage(updates::Updates::new(tauri_app.handle()));
            updates::spawn_auto_check(tauri_app.handle().clone(), app.clone());
            tauri::async_runtime::spawn(driver_updates::run(app.clone(), false));
            updates::note_version(tauri_app.handle(), &app);
            // Text size and a chosen light or dark mode, before the window is first shown in use.
            if let Some(win) = tauri_app.get_webview_window("main") {
                commands::apply_appearance(&win, &app.config().appearance);
            }
            // Windows' WebView2 doesn't reliably report the OS dark mode to the page's
            // `prefers-color-scheme`, which the "System" mode follows, so it stays light with
            // Windows in dark mode. `apply_appearance` pins the webview to the OS theme; this keeps
            // it in sync when the OS theme changes, unless a mode was chosen. Windows-only:
            // macOS/Linux webviews already follow the OS.
            if cfg!(target_os = "windows") {
                if let Some(win) = tauri_app.get_webview_window("main") {
                    let follow = win.clone();
                    let app = app.clone();
                    win.on_window_event(move |event| {
                        if let tauri::WindowEvent::ThemeChanged(theme) = event {
                            if app.config().appearance.mode == config::ThemeMode::System {
                                let _ = follow.set_theme(Some(*theme));
                            }
                        }
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::import_identity_pem,
            commands::import_identity_p12,
            commands::import_identity_files,
            commands::discover_certs,
            commands::add_director,
            commands::update_director,
            commands::remove_director,
            commands::set_active_director,
            commands::forget_fingerprint,
            commands::connect_director,
            commands::disconnect_director,
            commands::discover_controllers,
            commands::action,
            commands::controller_log_start,
            commands::controller_log_stop,
            commands::set_ui_context,
            commands::mcp_auth_pending,
            commands::mcp_auth_decide,
            commands::mcp_grants,
            commands::mcp_revoke,
            commands::approvals,
            commands::decide_approval,
            commands::activity,
            commands::update_mcp,
            commands::update_agent,
            commands::agent_providers,
            commands::agent_list,
            commands::agent_new,
            commands::agent_send,
            commands::agent_configure,
            commands::agent_stop,
            commands::agent_delete,
            commands::takeover_status,
            commands::mac_for_host,
            commands::adopt_gary_ca,
            commands::take_over_controller,
            commands::revert_takeover,
            commands::update_status,
            commands::check_for_update,
            commands::install_update,
            commands::set_auto_update,
            commands::set_report_branding,
            commands::print_window,
            commands::set_driver_auto_update,
            commands::skip_update,
            commands::whats_new,
            commands::dismiss_whats_new,
            commands::set_appearance,
            commands::open_url,
            commands::get_logs,
            commands::open_logs_dir,
            commands::bug_report,
            commands::save_bug_report,
            commands::export_identity,
        ])
        .build(tauri::generate_context!())
        .expect("error while building openComposer")
        .run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                let app = handle.state::<std::sync::Arc<state::App>>().inner().clone();
                tauri::async_runtime::block_on(app.agents.stop_all());
            }
        });
}
