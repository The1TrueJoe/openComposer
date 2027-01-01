//! openComposer: a desktop app (Tauri) over opencomposer-core, with an MCP server and an
//! in-app agent. One process; the only children are the user's own agent CLIs, bound to it
//! (see `opencomposer_core::proc`).

pub mod commands;
pub mod menu;
pub mod updates;

use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use opencomposer_core::{config, driver_updates, init_logging, state};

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
        // The window opens where it was and at its last size (not its visibility or decorations).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        // The saved appearance, in the page before it paints (index.html reads it).
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("appearance").js_init_script(commands::appearance_init_script(&app.config().appearance)).build())
        .manage(app.clone())
        .on_menu_event(|handle, event| menu::on_event(handle, event.id().as_ref()))
        .setup(move |tauri_app| {
            let handle = tauri_app.handle().clone();
            // Crash records name the bundle's version, which CI stamps on dev builds.
            opencomposer_core::crash::set_version(&handle.package_info().version.to_string());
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
            tauri::async_runtime::spawn(opencomposer_mcp::restart(app.clone()));
            tauri::async_runtime::spawn(opencomposer_core::driver_dev::forward_build_logs(app.clone()));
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
            commands::finish_setup,
            commands::action,
            commands::controller_log_start,
            commands::controller_log_stop,
            commands::terminal_open,
            commands::terminal_input,
            commands::terminal_resize,
            commands::terminal_close,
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
            commands::set_install_on_quit,
            commands::set_service_status,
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
            commands::crash_reports,
            commands::crash_dismiss,
            commands::crash_asks,
            commands::set_crash_asks,
            commands::record_ui_crash,
            commands::export_identity,
            menu::set_app_menu,
        ])
        .build(tauri::generate_context!())
        .expect("error while building openComposer")
        .run(|handle, event| {
            // Every way out ends here, a quit or the last window closed, and so does the
            // restart after Restart to update (whose bytes are already taken, so nothing
            // installs twice).
            if let tauri::RunEvent::Exit = event {
                let app = handle.state::<std::sync::Arc<state::App>>().inner().clone();
                tauri::async_runtime::block_on(app.agents.stop_all());
                // Last: on Windows it starts the installer and ends this process.
                updates::install_on_quit(handle, app.config().updates.install_on_quit);
            }
        });
}
