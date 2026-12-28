//! The window's UI in a browser: the commands the desktop app's window invokes, over HTTP, and
//! the events it listens to, over a WebSocket. Both run [`opencomposer_core::commands`], so a
//! command behaves the same in the app and here.
//!
//!   POST /api/invoke/<command>   JSON arguments in, the command's JSON result out (status 422
//!                                with the error's sentence when it fails)
//!   GET  /api/events             WebSocket of {"event", "payload"} messages
//!   /                            the built UI, when OC_UI_DIR names it
//!
//! The API takes the MCP token, as a bearer header or `?token=` (a browser's WebSocket can't
//! send a header).

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use opencomposer_core::commands as c;
use opencomposer_core::state::App;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower_http::services::ServeDir;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
struct Ui {
    app: Arc<App>,
    events: broadcast::Sender<String>,
    dir: Option<PathBuf>,
}

/// Send the app's events to browsers from now on. With a window watching, a connected site
/// keeps its project fresh, as it does in the app.
pub fn router(app: Arc<App>, dir: Option<PathBuf>) -> Router {
    let (events, _) = broadcast::channel(1024);
    let tx = events.clone();
    app.set_emitter(Box::new(move |event, payload| {
        let _ = tx.send(json!({ "event": event, "payload": payload }).to_string());
    }));
    let ui = Ui {
        app: app.clone(),
        events,
        dir: dir.clone(),
    };
    let api = Router::new()
        .route("/api/invoke/{cmd}", post(invoke))
        .route("/api/events", get(events_ws))
        .layer(DefaultBodyLimit::max(32 << 20))
        .layer(axum::middleware::from_fn_with_state(
            app,
            opencomposer_mcp::require_token,
        ));
    let mut r = api.with_state(ui.clone());
    if let Some(dir) = dir {
        r = r.merge(
            Router::new()
                .route("/", get(index))
                .route("/index.html", get(index))
                .fallback_service(ServeDir::new(dir))
                .with_state(ui),
        );
    }
    r
}

/// index.html, told to use this server rather than the app's IPC or the fixtures.
async fn index(State(ui): State<Ui>) -> Response {
    let Some(dir) = ui.dir else {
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

async fn invoke(State(ui): State<Ui>, Path(cmd): Path<String>, body: Bytes) -> Response {
    let args = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(format!("bad arguments: {e}")),
                )
                    .into_response();
            }
        }
    };
    match run(&ui.app, &cmd, args).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, axum::Json(e)).into_response(),
    }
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
    ws.on_upgrade(move |socket| forward(socket, rx))
}

async fn forward(mut socket: WebSocket, mut rx: broadcast::Receiver<String>) {
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(text) => {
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
}
