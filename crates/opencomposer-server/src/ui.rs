//! The window's UI in a browser: the commands the desktop app's window invokes, over HTTP, and
//! the events it listens to, over a WebSocket. Both run [`opencomposer_core::commands`], so a
//! command behaves the same in the app and here.
//!
//!   POST /api/invoke/<command>   JSON arguments in, the command's JSON result out (status 422
//!                                with the error's sentence when it fails)
//!   POST /api/batch              [{"cmd", "args"}…] in; they run at once, and each answer is a
//!                                line of the reply (NDJSON {"i", "ok", "value" | "error"}) as
//!                                soon as it is ready, so a page's first load is one round trip
//!   GET  /api/events             WebSocket of {"event", "payload"} messages
//!   /                            the built UI, when OC_UI_DIR names it
//!   GET  /cam/<token>/…          a camera live view the page opened (camera_live.rs)
//!
//! Each site also has a page of its own, `/sites/<id>/`, with the same API under it
//! (`/sites/<id>/api/…`). Everything there is pinned to that site ([`opencomposer_core::scope`]):
//! it shows and reaches that site alone, its events are that site's, and what belongs to the
//! whole server is refused. Every URL the UI uses is relative, so the page also works in a
//! frame and behind a proxy that serves it under a path of its own.
//!
//! The API takes the MCP token, as a bearer header or `?token=` (a browser's WebSocket can't
//! send a header). A proxy in front may add the header itself, and then the page never asks.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use opencomposer_core::commands as c;
use opencomposer_core::scope;
use opencomposer_core::state::App;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::services::ServeDir;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
struct Ui {
    app: Arc<App>,
    events: broadcast::Sender<String>,
    dir: Option<PathBuf>,
    /// Terminals and log tails opened from a site's page: (site, kind, id). Their output goes
    /// to that site's page alone, and only it may type into them or close them.
    owned: Arc<Mutex<HashSet<(String, &'static str, u64)>>>,
}

/// Send the app's events to browsers from now on. With a window watching, a connected site
/// keeps its project fresh, as it does in the app.
pub fn router(app: Arc<App>, dir: Option<PathBuf>) -> Router {
    let (events, _) = broadcast::channel(1024);
    let tx = events.clone();
    app.set_emitter(Box::new(move |event, payload| {
        let _ = tx.send(json!({ "event": event, "payload": payload }).to_string());
    }));
    tokio::spawn(opencomposer_core::driver_dev::forward_build_logs(app.clone()));
    let ui = Ui {
        app: app.clone(),
        events,
        dir: dir.clone(),
        owned: Default::default(),
    };
    let api = Router::new()
        .route("/api/invoke/{cmd}", post(invoke))
        .route("/api/batch", post(batch))
        .route("/api/events", get(events_ws))
        .route("/sites/{site}/api/invoke/{cmd}", post(site_invoke))
        .route("/sites/{site}/api/batch", post(site_batch))
        .route("/sites/{site}/api/events", get(site_events_ws))
        .layer(DefaultBodyLimit::max(32 << 20))
        .layer(axum::middleware::from_fn_with_state(
            app,
            opencomposer_mcp::require_token,
        ));
    // Camera live views: the token in the path is the gate (an <img> sends no bearer token).
    let mut r = api
        .with_state(ui.clone())
        .merge(opencomposer_core::camera_live::router())
        .merge(opencomposer_core::camera_live::site_router());
    if let Some(dir) = dir {
        r = r.merge(
            Router::new()
                .route("/", get(index))
                .route("/index.html", get(index))
                .route("/sites/{site}", get(site_slash))
                .route("/sites/{site}/", get(site_index))
                .route("/sites/{site}/index.html", get(site_index))
                .route("/sites/{site}/{*path}", get(site_file))
                .fallback_service(ServeDir::new(dir))
                .with_state(ui),
        );
    }
    // Compressed for a browser across a real network; answers that stream line by line are
    // left alone, or the encoder would hold their lines back.
    r.layer(axum::middleware::from_fn(cache_assets)).layer(
        CompressionLayer::new()
            .quality(CompressionLevel::Precise(4))
            .compress_when(DefaultPredicate::new().and(NotForContentType::const_new(NDJSON))),
    )
}

const NDJSON: &str = "application/x-ndjson";

/// Vite names the files under assets/ by their content, so a browser may keep them for good:
/// a reload asks the server for index.html alone.
async fn cache_assets(req: Request, next: Next) -> Response {
    let immutable = req.uri().path().contains("/assets/");
    let mut r = next.run(req).await;
    if immutable && r.status().is_success() {
        r.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    }
    r
}

/// index.html, told to use this server rather than the app's IPC or the fixtures.
async fn index(State(ui): State<Ui>) -> Response {
    page(&ui).await
}

fn known(ui: &Ui, site: &str) -> bool {
    ui.app
        .config
        .read()
        .unwrap()
        .directors
        .iter()
        .any(|d| d.id == site)
}

fn no_site(site: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        axum::Json(format!("no site “{site}” on this server")),
    )
        .into_response()
}

/// `/sites/<id>` → `/sites/<id>/`, relative so a proxy's own path prefix is kept.
async fn site_slash(State(ui): State<Ui>, Path(site): Path<String>, uri: Uri) -> Response {
    if !known(&ui, &site) {
        return no_site(&site);
    }
    let last = uri.path().rsplit('/').next().unwrap_or_default();
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    Redirect::permanent(&format!("{last}/{query}")).into_response()
}

async fn site_index(State(ui): State<Ui>, Path(site): Path<String>) -> Response {
    if !known(&ui, &site) {
        return no_site(&site);
    }
    page(&ui).await
}

/// The UI's files under a site's page: the same bundle, its relative URLs resolving here.
async fn site_file(
    State(ui): State<Ui>,
    Path((site, path)): Path<(String, String)>,
    req: Request,
) -> Response {
    let Some(dir) = ui.dir.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !known(&ui, &site) {
        return no_site(&site);
    }
    if path.is_empty() || path == "index.html" {
        return page(&ui).await;
    }
    let mut req = req;
    match format!("/{path}").parse::<Uri>() {
        Ok(u) => *req.uri_mut() = u,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    }
    match ServeDir::new(dir).oneshot(req).await {
        Ok(r) => r.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn page(ui: &Ui) -> Response {
    let Some(dir) = ui.dir.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read_to_string(dir.join("index.html")).await {
        Ok(page) => (
            [(header::CACHE_CONTROL, "no-cache")],
            Html(page.replacen(
                "<head>",
                "<head><script>window.__OC_SERVER__ = {};</script>",
                1,
            )),
        )
            .into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            format!("no index.html in {}: {e}", dir.display()),
        )
            .into_response(),
    }
}

fn parse_args(body: &Bytes) -> Result<Value, Response> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(body).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            axum::Json(format!("bad arguments: {e}")),
        )
            .into_response()
    })
}

fn answer(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, axum::Json(e)).into_response(),
    }
}

async fn invoke(State(ui): State<Ui>, Path(cmd): Path<String>, body: Bytes) -> Response {
    match parse_args(&body) {
        Ok(args) => answer(run(&ui.app, &cmd, args).await),
        Err(r) => r,
    }
}

/// Most calls one batch may carry; a page's first load is a handful.
const BATCH_MAX: usize = 64;

fn bad_batch(why: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(format!("bad batch: {why}")),
    )
        .into_response()
}

fn parse_batch(body: &Bytes) -> Result<Vec<(String, Value)>, Response> {
    let v: Value = serde_json::from_slice(body).map_err(|e| bad_batch(&e.to_string()))?;
    let Some(list) = v.as_array() else {
        return Err(bad_batch("send a list of {cmd, args}"));
    };
    if list.len() > BATCH_MAX {
        return Err(bad_batch(&format!("at most {BATCH_MAX} calls")));
    }
    list.iter()
        .map(|c| {
            let cmd = c["cmd"]
                .as_str()
                .ok_or_else(|| bad_batch("a call without cmd"))?;
            let args = if c["args"].is_null() {
                json!({})
            } else {
                c["args"].clone()
            };
            Ok((cmd.to_string(), args))
        })
        .collect()
}

async fn batch(State(ui): State<Ui>, body: Bytes) -> Response {
    match parse_batch(&body) {
        Ok(calls) => answer_lines(ui, None, calls),
        Err(r) => r,
    }
}

/// A batch from a site's page: each call pinned to that site, as one by one.
async fn site_batch(
    State(ui): State<Ui>,
    Path(site): Path<String>,
    body: Bytes,
) -> Response {
    if !known(&ui, &site) {
        return no_site(&site);
    }
    match parse_batch(&body) {
        Ok(calls) => answer_lines(ui, Some(site), calls),
        Err(r) => r,
    }
}

/// Run the calls at once and send each answer as it comes: a quick call isn't held back by a
/// slow one in the same batch.
fn answer_lines(ui: Ui, site: Option<String>, calls: Vec<(String, Value)>) -> Response {
    let mut set = tokio::task::JoinSet::new();
    for (i, (cmd, args)) in calls.into_iter().enumerate() {
        let ui = ui.clone();
        let site = site.clone();
        set.spawn(async move {
            let r = match &site {
                Some(s) => run_pinned(&ui, s, &cmd, args).await,
                None => run(&ui.app, &cmd, args).await,
            };
            (i, r)
        });
    }
    let lines = futures_util::stream::unfold(set, |mut set| async move {
        let line = match set.join_next().await? {
            Ok((i, Ok(v))) => json!({ "i": i, "ok": true, "value": v }),
            Ok((i, Err(e))) => json!({ "i": i, "ok": false, "error": e }),
            // A call that panicked has no line; the page says it got no answer.
            Err(_) => return Some((Ok::<_, std::convert::Infallible>(Bytes::new()), set)),
        };
        let mut b = serde_json::to_vec(&line).unwrap_or_default();
        b.push(b'\n');
        Some((Ok(Bytes::from(b)), set))
    });
    (
        [
            (header::CONTENT_TYPE, NDJSON),
            (header::CACHE_CONTROL, "no-store"),
        ],
        axum::body::Body::from_stream(lines),
    )
        .into_response()
}

/// A command from a site's page, pinned to that site.
async fn site_invoke(
    State(ui): State<Ui>,
    Path((site, cmd)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    if !known(&ui, &site) {
        return no_site(&site);
    }
    let args = match parse_args(&body) {
        Ok(a) => a,
        Err(r) => return r,
    };
    answer(run_pinned(&ui, &site, &cmd, args).await)
}

/// Terminals and log tails are numbered for the whole server; a site's page owns the ones it
/// opened.
fn owned_kind(cmd: &str) -> Option<&'static str> {
    match cmd {
        "terminal_open" | "terminal_input" | "terminal_resize" | "terminal_close" => {
            Some("terminal")
        }
        "controller_log_start" | "controller_log_stop" => Some("log"),
        _ => None,
    }
}

async fn run_pinned(ui: &Ui, site: &str, cmd: &str, args: Value) -> Result<Value, String> {
    if let Some(v) = scope::empty_answer(cmd) {
        return Ok(v);
    }
    if let Some(why) = scope::refusal(&ui.app, site, cmd, &args) {
        return Err(why);
    }
    let kind = owned_kind(cmd);
    let opens = matches!(cmd, "terminal_open" | "controller_log_start");
    if let (Some(kind), false) = (kind, opens) {
        let id = args["id"].as_u64().unwrap_or(u64::MAX);
        if !ui
            .owned
            .lock()
            .unwrap()
            .contains(&(site.to_string(), kind, id))
        {
            return Err(format!("no {kind} {id} is open on this site"));
        }
    }
    let out = scope::pinned(site, run(&ui.app, cmd, args)).await?;
    if let (Some(kind), true) = (kind, opens) {
        if let Some(id) = out.as_u64().or_else(|| out["id"].as_u64()) {
            ui.owned
                .lock()
                .unwrap()
                .insert((site.to_string(), kind, id));
        }
    }
    Ok(out)
}

/// What the app's window answers itself, then everything shared.
async fn run(app: &Arc<App>, cmd: &str, a: Value) -> Result<Value, String> {
    match cmd {
        "app_status" => c::out(c::app_status(app, VERSION.into()).await),
        "bug_report" => {
            let a = serde_json::from_value(a).map_err(|e| format!("bad arguments: {e}"))?;
            c::out(c::bug_report(app, VERSION, a).await)
        }
        "mcp_auth_pending" => c::out(Ok(opencomposer_mcp::oauth::pending())),
        "mcp_auth_decide" => {
            let (Some(id), Some(approve)) = (a["id"].as_str(), a["approve"].as_bool()) else {
                return Err("bad arguments: id and approve".into());
            };
            let ok = opencomposer_mcp::oauth::decide(id, approve);
            app.emit("mcp-auth-decided", json!({ "id": id, "approve": approve }));
            Ok(json!(ok))
        }
        // The server is updated by replacing it (a new image), never by itself.
        "update_status" | "check_for_update" => Ok(json!({
            "current": VERSION,
            "channel": "stable",
            "supported": false,
            "checking": false,
            "installing": false,
            "available": null,
            "checked_at": null,
            "error": null,
        })),
        "whats_new" | "dismiss_whats_new" => Ok(Value::Null),
        // Crash records stay in the server's data folder for whoever runs it; a browser isn't asked.
        "crash_reports" => Ok(json!([])),
        "crash_dismiss" | "crash_asks" | "set_crash_asks" | "record_ui_crash" => Ok(Value::Null),
        "update_mcp" | "set_auto_update" | "skip_update" | "install_update" => {
            Err("The server takes this from its environment (OC_MCP_PORT, OC_MCP_TOKEN, its image), not from here.".into())
        }
        "export_identity" | "save_bug_report" | "open_logs_dir" | "open_url" | "print_window" => {
            Err("This needs the desktop app.".into())
        }
        _ => c::invoke(app, cmd, a).await,
    }
}

async fn events_ws(State(ui): State<Ui>, ws: WebSocketUpgrade) -> Response {
    let rx = ui.events.subscribe();
    ws.on_upgrade(move |socket| forward(socket, rx, None))
}

async fn site_events_ws(
    State(ui): State<Ui>,
    Path(site): Path<String>,
    ws: WebSocketUpgrade,
) -> Response {
    if !known(&ui, &site) {
        return no_site(&site);
    }
    let rx = ui.events.subscribe();
    ws.on_upgrade(move |socket| forward(socket, rx, Some((ui, site))))
}

/// The event as a site's page may see it, or `None` when it is another site's or the server's.
/// An event this doesn't know is left out.
async fn for_site(ui: &Ui, site: &str, text: String) -> Option<String> {
    let v: Value = serde_json::from_str(&text).ok()?;
    let event = v["event"].as_str()?;
    let p = &v["payload"];
    let is = |key: &str| p[key].as_str() == Some(site);
    let owns = |kind: &'static str| {
        p["id"].as_u64().is_some_and(|id| {
            ui.owned
                .lock()
                .unwrap()
                .contains(&(site.to_string(), kind, id))
        })
    };
    let payload = match event {
        "config" => {
            let c = serde_json::from_value(p.clone()).ok()?;
            serde_json::to_value(scope::config_for(c, site)).ok()?
        }
        "director" => is("id").then(|| p.clone())?,
        "project-changed" | "driver-updates" | "migration" | "event-feed" | "recovery" | "mqtt"
        | "system-live" => is("director").then(|| p.clone())?,
        "approval" => is("director_id").then(|| p.clone())?,
        "attention" => {
            let a = ui.app.approvals.get(p["id"].as_str()?)?;
            (p["kind"] == "approval" && a.director_id == site).then(|| p.clone())?
        }
        "activity" => is("site").then(|| p.clone())?,
        "backups" => {
            let app = ui.app.clone();
            scope::pinned(site, async move {
                serde_json::to_value(opencomposer_core::backups::list(&app))
            })
            .await
            .ok()?
        }
        "terminal-output" | "terminal-exit" => owns("terminal").then(|| p.clone())?,
        "controller-log" => owns("log").then(|| p.clone())?,
        "identity" => p.clone(),
        _ => return None,
    };
    Some(json!({ "event": event, "payload": payload }).to_string())
}

async fn forward(
    mut socket: WebSocket,
    mut rx: broadcast::Receiver<String>,
    site: Option<(Ui, String)>,
) {
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(text) => {
                    let text = match &site {
                        Some((ui, id)) => match for_site(ui, id, text).await {
                            Some(t) => t,
                            None => continue,
                        },
                        None => text,
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                // A slow browser misses some events rather than holding the others up.
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            },
            m = socket.recv() => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_what_the_window_would() {
        let dir = std::env::temp_dir().join(format!("oc-ui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::new(opencomposer_core::config::Paths { data: dir.clone() });
        let s = run(&app, "update_status", json!({})).await.unwrap();
        assert_eq!(s["current"], VERSION);
        assert_eq!(
            run(&app, "whats_new", json!({})).await.unwrap(),
            Value::Null
        );
        assert!(
            run(&app, "open_url", json!({ "url": "https://example.com" }))
                .await
                .is_err()
        );
        // Shared commands run through core.
        assert_eq!(run(&app, "approvals", json!({})).await.unwrap(), json!([]));
        let d = run(
            &app,
            "add_director",
            json!({ "name": "", "host": "192.0.2.1" }),
        )
        .await
        .unwrap();
        assert_eq!(d["name"], "192.0.2.1");
        let st = run(&app, "app_status", json!({})).await.unwrap();
        assert_eq!(st["version"], VERSION);
        assert_eq!(st["config"]["directors"][0]["host"], "192.0.2.1");
        assert!(
            run(&app, "no_such_command", json!({}))
                .await
                .unwrap_err()
                .contains("unknown command")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_batch_answers_each_call_on_its_own_line() {
        let dir = std::env::temp_dir().join(format!("oc-ui-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::new(opencomposer_core::config::Paths { data: dir.clone() });
        app.update_config(|c| c.mcp.token = "batch-token".into())
            .unwrap();
        let r = router(app, None);
        let call = |body: &str| {
            axum::http::Request::post("/api/batch")
                .header("content-type", "application/json")
                .header("authorization", "Bearer batch-token")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap()
        };
        let res = r
            .clone()
            .oneshot(call(
                r#"[{"cmd":"approvals"},{"cmd":"no_such_command","args":{}},{"cmd":"whats_new","args":null}]"#,
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], NDJSON);
        let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let mut lines: Vec<Value> = std::str::from_utf8(&body)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        lines.sort_by_key(|l| l["i"].as_u64());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], json!({ "i": 0, "ok": true, "value": [] }));
        assert_eq!(lines[1]["ok"], false);
        assert!(lines[1]["error"].as_str().unwrap().contains("unknown command"));
        assert_eq!(lines[2], json!({ "i": 2, "ok": true, "value": null }));
        // Not a list: the whole batch is refused, with a sentence.
        let res = r.oneshot(call(r#"{"cmd":"approvals"}"#)).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn two_sites(test: &str) -> (Ui, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("oc-ui-pin-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::new(opencomposer_core::config::Paths { data: dir.clone() });
        app.update_config(|c| {
            c.directors = ["a", "b"]
                .iter()
                .map(|id| {
                    serde_json::from_value(json!({
                        "id": id, "name": format!("Site {id}"), "host": format!("192.0.2.{}", if *id == "a" { 1 } else { 2 }),
                        "fingerprint": null, "mode": "read_only",
                        "proxy": format!("socks5://u:secret-{id}@proxy.example:1080")
                    }))
                    .unwrap()
                })
                .collect();
            c.active_director = Some("b".into());
            c.mcp.token = "server-token".into();
        })
        .unwrap();
        let (events, _) = broadcast::channel(16);
        let ui = Ui {
            app,
            events,
            dir: None,
            owned: Default::default(),
        };
        (ui, dir)
    }

    #[tokio::test]
    async fn a_site_page_sees_its_own_site_alone() {
        let (ui, dir) = two_sites("status");
        let st = run_pinned(&ui, "a", "app_status", json!({})).await.unwrap();
        let sites = st["config"]["directors"].as_array().unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0]["id"], "a");
        assert_eq!(sites[0]["proxy"], "socks5://u@proxy.example:1080");
        assert_eq!(st["config"]["active_director"], "a");
        assert_eq!(st["config"]["mcp"]["token"], "");
        // Unpinned, the whole server.
        let all = run(&ui.app, "app_status", json!({})).await.unwrap();
        assert_eq!(all["config"]["directors"].as_array().unwrap().len(), 2);

        assert!(
            run_pinned(
                &ui,
                "a",
                "add_director",
                json!({ "name": "", "host": "192.0.2.9" })
            )
            .await
            .is_err()
        );
        assert!(
            run_pinned(&ui, "a", "remove_director", json!({ "id": "b" }))
                .await
                .is_err()
        );
        assert!(
            run_pinned(&ui, "a", "connect_director", json!({ "id": "b" }))
                .await
                .is_err()
        );
        assert_eq!(
            run_pinned(&ui, "a", "agent_list", json!({})).await.unwrap(),
            json!([])
        );
        assert!(
            run_pinned(
                &ui,
                "a",
                "action",
                json!({ "name": "network_scan", "args": {} })
            )
            .await
            .is_err()
        );
        // Another site named outright is unknown here.
        let e = run_pinned(
            &ui,
            "a",
            "action",
            json!({ "name": "director_info", "args": { "director": "b" } }),
        )
        .await
        .unwrap_err();
        assert!(e.contains("“b”"), "{e}");
        // Terminals it didn't open are not its own.
        assert!(
            run_pinned(
                &ui,
                "a",
                "terminal_input",
                json!({ "id": 0, "data": "ls\n" })
            )
            .await
            .is_err()
        );
        // A site's own settings, but not where its controller is.
        run_pinned(
            &ui,
            "a",
            "update_director",
            json!({ "id": "a", "name": "Home" }),
        )
        .await
        .unwrap();
        assert!(
            run_pinned(
                &ui,
                "a",
                "update_director",
                json!({ "id": "a", "host": "192.0.2.7" })
            )
            .await
            .is_err()
        );
        assert!(
            run_pinned(
                &ui,
                "a",
                "update_director",
                json!({ "id": "b", "name": "Mine" })
            )
            .await
            .is_err()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_site_page_hears_its_own_events_alone() {
        let (ui, dir) = two_sites("events");
        let ev =
            |event: &str, payload: Value| json!({ "event": event, "payload": payload }).to_string();
        assert!(
            for_site(
                &ui,
                "a",
                ev("director", json!({ "id": "a", "connected": true }))
            )
            .await
            .is_some()
        );
        assert!(
            for_site(
                &ui,
                "a",
                ev("director", json!({ "id": "b", "connected": true }))
            )
            .await
            .is_none()
        );
        assert!(
            for_site(&ui, "a", ev("project-changed", json!({ "director": "b" })))
                .await
                .is_none()
        );
        assert!(
            for_site(
                &ui,
                "a",
                ev("terminal-output", json!({ "id": 3, "data": "" }))
            )
            .await
            .is_none()
        );
        assert!(for_site(&ui, "a", ev("agent", json!({}))).await.is_none());
        assert!(
            for_site(&ui, "a", ev("something-new", json!({})))
                .await
                .is_none()
        );
        ui.owned.lock().unwrap().insert(("a".into(), "terminal", 3));
        assert!(
            for_site(
                &ui,
                "a",
                ev("terminal-output", json!({ "id": 3, "data": "" }))
            )
            .await
            .is_some()
        );
        let cfg = serde_json::to_value(ui.app.config()).unwrap();
        let shown: Value =
            serde_json::from_str(&for_site(&ui, "b", ev("config", cfg)).await.unwrap()).unwrap();
        assert_eq!(shown["payload"]["directors"].as_array().unwrap().len(), 1);
        assert_eq!(shown["payload"]["mcp"]["token"], "");
        let _ = std::fs::remove_dir_all(dir);
    }
}
