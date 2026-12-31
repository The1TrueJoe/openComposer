//! The Tauri commands the UI invokes. Each is a thin call into
//! [`opencomposer_core::commands`], which the server's browser API shares; what is here on its own
//! needs the window, the bundle's version, the app's updater or its MCP server.

use std::sync::Arc;

use c4_site::{AccessMode, Site};
use serde_json::{Value, json};
use tauri::State;

use opencomposer_core::agent::{ConversationInfo, ProviderStatus};
use opencomposer_core::approvals::Approval;
use opencomposer_core::certs;
use opencomposer_core::commands::{self as c, R};
use opencomposer_core::config::{Appearance, Provider, ThemeMode};
use opencomposer_core::state::{Activity, App};

type S<'a> = State<'a, Arc<App>>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn app_status(app: S<'_>, handle: tauri::AppHandle) -> R<c::AppStatus> {
    // The bundle's version: CI stamps dev builds with their build number.
    c::app_status(app.inner(), handle.package_info().version.to_string()).await
}

#[tauri::command]
pub async fn import_identity_pem(app: S<'_>, cert: String, key: Option<String>) -> R<()> {
    c::import_identity_pem(app.inner(), c::ImportPem { cert, key }).await
}

#[tauri::command]
pub async fn import_identity_files(app: S<'_>, paths: Vec<String>, password: Option<String>) -> R<()> {
    c::import_identity_files(app.inner(), c::ImportFiles { paths, password }).await
}

#[tauri::command]
pub async fn discover_certs() -> R<Vec<certs::FoundCert>> {
    c::discover_certs().await
}

#[tauri::command]
pub async fn import_identity_p12(app: S<'_>, path: String, password: String) -> R<()> {
    c::import_identity_p12(app.inner(), c::ImportP12 { path, password }).await
}

#[tauri::command]
pub async fn add_director(app: S<'_>, name: String, host: String, mode: Option<AccessMode>) -> R<Site> {
    c::add_director(app.inner(), c::AddDirector { name, host, mode }).await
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
    proxy: Option<String>,
    address: Option<String>,
    mac: Option<String>,
) -> R<()> {
    c::update_director(app.inner(), c::UpdateDirector { id, name, host, mode, web_api, web_api_addr, proxy, address, mac }).await
}

#[tauri::command]
pub async fn remove_director(app: S<'_>, id: String) -> R<()> {
    c::remove_director(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn set_active_director(app: S<'_>, id: String) -> R<()> {
    c::set_active_director(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn forget_fingerprint(app: S<'_>, id: String) -> R<()> {
    c::forget_fingerprint(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn connect_director(app: S<'_>, id: String) -> R<Value> {
    c::connect_director(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn disconnect_director(app: S<'_>, id: String) -> R<()> {
    c::disconnect_director(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn open_demo(app: S<'_>) -> R<Site> {
    c::open_demo(app.inner()).await
}

#[tauri::command]
pub async fn leave_demo(app: S<'_>) -> R<()> {
    c::leave_demo(app.inner()).await
}

#[tauri::command]
pub async fn finish_setup(app: S<'_>, done: bool) -> R<()> {
    c::finish_setup(app.inner(), c::SetupDone { done }).await
}

#[tauri::command]
pub async fn discover_controllers() -> R<Value> {
    c::discover_controllers().await
}

#[tauri::command]
pub async fn action(app: S<'_>, name: String, args: Option<Value>) -> R<Value> {
    c::action(app.inner(), c::Action { name, args }).await
}

#[tauri::command]
pub async fn controller_log_start(app: S<'_>, director: Option<String>, file: String) -> R<u64> {
    c::controller_log_start(app.inner(), c::LogStart { director, file }).await
}

#[tauri::command]
pub async fn controller_log_stop(id: u64) -> R<()> {
    c::controller_log_stop(c::Num { id }).await
}

#[tauri::command]
pub async fn terminal_open(app: S<'_>, director: Option<String>, cols: u32, rows: u32, confirmed: bool) -> R<Value> {
    c::terminal_open(app.inner(), c::TerminalOpen { director, cols, rows, confirmed }).await
}

#[tauri::command]
pub async fn terminal_input(id: u64, data: String) -> R<()> {
    c::terminal_input(c::TerminalInput { id, data }).await
}

#[tauri::command]
pub async fn terminal_resize(id: u64, cols: u32, rows: u32) -> R<()> {
    c::terminal_resize(c::TerminalResize { id, cols, rows }).await
}

#[tauri::command]
pub async fn terminal_close(id: u64) -> R<()> {
    c::terminal_close(c::Num { id }).await
}

#[tauri::command]
pub async fn set_ui_context(app: S<'_>, context: Value) -> R<()> {
    c::set_ui_context(app.inner(), c::UiContext { context }).await
}

#[tauri::command]
pub async fn approvals(app: S<'_>) -> R<Vec<Approval>> {
    c::approvals(app.inner()).await
}

#[tauri::command]
pub async fn decide_approval(app: S<'_>, id: String, approve: bool, note: Option<String>) -> R<bool> {
    c::decide_approval(app.inner(), c::Decide { id, approve, note }).await
}

#[tauri::command]
pub async fn activity(app: S<'_>) -> R<Vec<Activity>> {
    c::activity(app.inner()).await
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
    c::update_agent(app.inner(), c::UpdateAgent { provider, claude_path, codex_path, model }).await
}

#[tauri::command]
pub async fn agent_providers(app: S<'_>) -> R<Vec<ProviderStatus>> {
    c::agent_providers(app.inner()).await
}

#[tauri::command]
pub async fn agent_list(app: S<'_>) -> R<Vec<ConversationInfo>> {
    c::agent_list(app.inner()).await
}

#[tauri::command]
pub async fn agent_new(app: S<'_>, provider: Option<Provider>, model: Option<String>, effort: Option<String>) -> R<ConversationInfo> {
    c::agent_new(app.inner(), c::AgentNew { provider, model, effort }).await
}

#[tauri::command]
pub async fn agent_configure(app: S<'_>, id: String, model: Option<String>, effort: Option<String>) -> R<ConversationInfo> {
    c::agent_configure(app.inner(), c::AgentConfigure { id, model, effort }).await
}

#[tauri::command]
pub async fn agent_send(app: S<'_>, id: String, text: String, attachments: Option<Vec<String>>) -> R<()> {
    c::agent_send(app.inner(), c::AgentSend { id, text, attachments }).await
}

#[tauri::command]
pub async fn agent_stop(app: S<'_>, id: String) -> R<()> {
    c::agent_stop(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn agent_delete(app: S<'_>, id: String) -> R<()> {
    c::agent_delete(app.inner(), c::Id { id }).await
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

#[tauri::command]
pub async fn mcp_grants(app: S<'_>) -> R<Vec<c::GrantView>> {
    c::mcp_grants(app.inner()).await
}

#[tauri::command]
pub async fn mcp_revoke(app: S<'_>, id: String) -> R<()> {
    c::mcp_revoke(app.inner(), c::Id { id }).await
}

#[tauri::command]
pub async fn mac_for_host(app: S<'_>, host: String) -> R<Option<String>> {
    c::mac_for_host(app.inner(), c::Host { host }).await
}

#[tauri::command]
pub async fn takeover_status(app: S<'_>) -> R<Value> {
    c::takeover_status(app.inner()).await
}

#[tauri::command]
pub async fn adopt_gary_ca(app: S<'_>, folder: String) -> R<opencomposer_core::takeover::AdoptReport> {
    c::adopt_gary_ca(app.inner(), c::Folder { folder }).await
}

#[tauri::command]
pub async fn take_over_controller(app: S<'_>, params: opencomposer_core::takeover::Params, confirm: bool) -> R<opencomposer_core::takeover::Report> {
    c::take_over_controller(app.inner(), c::TakeOver { params, confirm }).await
}

#[tauri::command]
pub async fn revert_takeover(app: S<'_>, params: opencomposer_core::takeover::RevertParams, confirm: bool) -> R<opencomposer_core::takeover::Report> {
    c::revert_takeover(app.inner(), c::Revert { params, confirm }).await
}

#[tauri::command]
pub async fn set_driver_auto_update(app: S<'_>, enabled: bool, every_hours: Option<u32>) -> R<()> {
    c::set_driver_auto_update(app.inner(), c::DriverAutoUpdate { enabled, every_hours }).await
}

// ---- appearance ----------------------------------------------------------------------------

/// Settings › Appearance. The UI has already shown the change; this keeps it and applies what
/// only the window can: the text size (webview zoom) and the title bar's light or dark.
#[tauri::command]
pub async fn set_appearance(app: S<'_>, window: tauri::WebviewWindow, appearance: Appearance) -> R<()> {
    let appearance = appearance.normalized();
    apply_appearance(&window, &appearance);
    c::set_appearance(app.inner(), c::SetAppearance { appearance }).await.map(|_| ())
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

#[tauri::command]
pub async fn set_service_status(app: S<'_>, enabled: bool) -> R<()> {
    c::set_service_status(app.inner(), c::Enabled { enabled }).await
}

#[tauri::command]
pub async fn set_install_on_quit(app: S<'_>, enabled: bool) -> R<()> {
    c::set_install_on_quit(app.inner(), c::Enabled { enabled }).await
}

#[tauri::command]
pub async fn set_report_branding(app: S<'_>, dealer: String, contact: String, logo_path: Option<String>, clear_logo: bool) -> R<()> {
    c::set_report_branding(app.inner(), c::ReportBranding { dealer, contact, logo_path, clear_logo }).await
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

#[tauri::command]
pub async fn bug_report(app: S<'_>, handle: tauri::AppHandle, include_log: bool) -> R<opencomposer_core::bugreport::BugReport> {
    let version = handle.package_info().version.to_string();
    c::bug_report(app.inner(), &version, c::BugReportArgs { include_log }).await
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

/// Crashes from earlier runs not yet put to the person, newest first.
#[tauri::command]
pub async fn crash_reports(app: S<'_>) -> R<Vec<opencomposer_core::crash::CrashRecord>> {
    Ok(opencomposer_core::crash::pending(&app.paths))
}

/// They were shown; `never` also stops the question at later launches.
#[tauri::command]
pub async fn crash_dismiss(app: S<'_>, ids: Vec<String>, never: bool) -> R<()> {
    opencomposer_core::crash::mark_offered(&app.paths, &ids).map_err(err)?;
    if never {
        opencomposer_core::crash::set_asks(&app.paths, false).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn crash_asks(app: S<'_>) -> R<bool> {
    Ok(opencomposer_core::crash::asks(&app.paths))
}

#[tauri::command]
pub async fn set_crash_asks(app: S<'_>, ask: bool) -> R<()> {
    opencomposer_core::crash::set_asks(&app.paths, ask).map_err(err)
}

/// An error the window's error boundary caught, recorded like a panic.
#[tauri::command]
pub async fn record_ui_crash(message: String, stack: Option<String>, component_stack: Option<String>) -> R<Option<opencomposer_core::crash::CrashRecord>> {
    Ok(opencomposer_core::crash::record_ui(&message, stack.as_deref(), component_stack.as_deref()))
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

#[tauri::command]
pub async fn get_logs(app: S<'_>) -> R<String> {
    c::get_logs(app.inner()).await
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

