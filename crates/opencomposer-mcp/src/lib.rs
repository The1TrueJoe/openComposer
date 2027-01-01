//! The MCP server: streamable HTTP on the configured port, bearer-token protected.
//!
//! `/mcp` is for external clients (Claude Code, Codex, anything MCP); `/agent/mcp`
//! is the same tool set for the in-app agent, so approval cards can say who asked.
//! Stateless JSON responses (as in junohouse/core) keep it simple for every client.
//! Sign-in through the browser for clients without a token is [`oauth`]. The container server
//! also serves health and change events at `/events` ([`serve_events`]).

pub mod oauth;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::sse::{self, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use rmcp::handler::server::common::{schema_for_empty_input, schema_for_input};
use rmcp::handler::server::router::tool::{ToolRoute, ToolRouter};
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig, ToolAnnotations};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, ServerHandler, tool_handler};
use serde_json::{Value, json};

use opencomposer_core::registry::{self, Args, Def, Fut, Registrar, Run, RunBare, Via};
use opencomposer_core::state::{App, AppResult};
use opencomposer_core::mcp_status::{self, McpStatus};


const INSTRUCTIONS: &str = concat!(
    "openComposer gives you a Control4 system the way Composer Pro sees it. \
Start with project_overview, then get_item for detail (properties, connections, events). \
Connections are bindings between a provider output and a consumer input of the same class. \
To change anything call propose_changes with a list of ops; the user reviews a project diff \
and approves or declines, and the result tells you what happened. Never assume a change \
was applied until the result says status=applied. Discovered network devices map to drivers \
through their SDDP search type (search_drivers with search_type). ",
    opencomposer_core::driver_guidance!(),
    opencomposer_core::diagnostics_guidance!(),
    opencomposer_core::controller_guidance!()
);

#[derive(Clone)]
pub struct OpenComposerMcp {
    app: Arc<App>,
    source: &'static str,
    tool_router: ToolRouter<Self>,
}

fn result(r: AppResult<Value>) -> Result<CallToolResult, McpError> {
    Ok(match r {
        Ok(v) if v.is_object() => CallToolResult::structured(v),
        Ok(v) => CallToolResult::structured(json!({ "result": v })),
        Err(e) => CallToolResult::structured_error(json!({ "error": e.to_string() })),
    })
}

impl OpenComposerMcp {
    pub fn new(app: Arc<App>, source: &'static str) -> Self {
        Self { app, source, tool_router: Self::tool_router() }
    }

    /// Every action in the registry that is a tool, built once.
    fn tool_router() -> ToolRouter<Self> {
        static ROUTER: OnceLock<ToolRouter<OpenComposerMcp>> = OnceLock::new();
        ROUTER
            .get_or_init(|| {
                let mut r = Routes(ToolRouter::new());
                registry::register(&mut r);
                r.0
            })
            .clone()
    }
}

/// Run a tool's call: its outcome noted for the service status, logged with `summary`, and
/// turned into the tool result.
async fn call(app: Arc<App>, source: &'static str, tool: &'static str, summary: String, logs_itself: bool, f: Fut) -> Result<CallToolResult, McpError> {
    if logs_itself {
        return result(f.await);
    }
    let t = Instant::now();
    let r = opencomposer_core::service_status::noted(&app, tool, f.await).await;
    let ms = t.elapsed().as_millis() as u64;
    let detail = match &r {
        Ok(_) => summary,
        Err(e) => format!("{summary}: {e}"),
    };
    app.log(source, tool, detail, r.is_ok(), ms);
    result(r)
}

/// A tool answering with an image: logged like the others, but not noted for the service
/// status, and the picture goes back as image content with its description as text.
async fn image_call(app: Arc<App>, source: &'static str, tool: &'static str, summary: String, f: registry::ImageFut) -> CallToolResult {
    let t = Instant::now();
    let r = f.await;
    let detail = match &r {
        Ok(_) => summary,
        Err(e) => format!("{summary}: {e}"),
    };
    app.log(source, tool, detail, r.is_ok(), t.elapsed().as_millis() as u64);
    match r {
        Ok((img, info)) => {
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.encode(&img.bytes);
            CallToolResult::success(vec![ContentBlock::image(data, img.kind), ContentBlock::text(info.to_string())])
        }
        Err(e) => CallToolResult::structured_error(json!({ "error": e.to_string() })),
    }
}

fn tool_attr(name: &'static str, tool: &registry::Tool<impl Sized>, schema: Arc<rmcp::model::JsonObject>) -> rmcp::model::Tool {
    let (read_only, destructive) = tool.hints.annotations();
    rmcp::model::Tool::new_with_raw(name, Some(tool.description.into()), schema)
        .with_annotations(ToolAnnotations::from_raw(None, Some(read_only), destructive, None, None))
}

/// The registry's tools as MCP routes. Arguments are read as rmcp's `Parameters` reads them,
/// so a bad one gets the same error.
struct Routes(ToolRouter<OpenComposerMcp>);

impl Registrar for Routes {
    fn add<T: Args + schemars::JsonSchema>(&mut self, d: Def<T>, run: Run<T>) {
        let Some(tool) = d.tool else { return };
        let schema = schema_for_input::<T>()
            .unwrap_or_else(|e| panic!("Invalid input schema for `{}`: {}", std::any::type_name::<T>(), e));
        let attr = tool_attr(d.name, &tool, schema);
        let (name, summary, logs_itself) = (d.name, tool.summary, tool.logs_itself);
        if let Some(image) = tool.image {
            self.0.add_route(ToolRoute::<OpenComposerMcp>::new_dyn(attr, move |cx| {
                let (app, source) = (cx.service.app.clone(), cx.service.source);
                let args = serde_json::from_value::<T>(Value::Object(cx.arguments.unwrap_or_default()));
                Box::pin(async move {
                    let a = args.map_err(|e| McpError::invalid_params(format!("failed to deserialize parameters: {e}"), None))?;
                    let s = summary.map(|f| f(&a)).unwrap_or_default();
                    let f = image(app.clone(), a);
                    Ok(CallToolResponse::from(image_call(app, source, name, s, f).await))
                })
            }));
            return;
        }
        self.0.add_route(ToolRoute::<OpenComposerMcp>::new_dyn(attr, move |cx| {
            let (app, source) = (cx.service.app.clone(), cx.service.source);
            let args = serde_json::from_value::<T>(Value::Object(cx.arguments.unwrap_or_default()));
            Box::pin(async move {
                let a = args.map_err(|e| McpError::invalid_params(format!("failed to deserialize parameters: {e}"), None))?;
                let s = summary.map(|f| f(&a)).unwrap_or_default();
                let f = run(app.clone(), a, Via::Mcp(source));
                call(app, source, name, s, logs_itself, f).await.map(CallToolResponse::from)
            })
        }));
    }

    fn add_ui<T: Args>(&mut self, _: Def<T>, _: Run<T>) {}

    fn bare(&mut self, d: Def<()>, run: RunBare) {
        let Some(tool) = d.tool else { return };
        let attr = tool_attr(d.name, &tool, schema_for_empty_input());
        let (name, logs_itself) = (d.name, tool.logs_itself);
        self.0.add_route(ToolRoute::<OpenComposerMcp>::new_dyn(attr, move |cx| {
            let (app, source) = (cx.service.app.clone(), cx.service.source);
            Box::pin(async move {
                let f = run(app.clone(), Via::Mcp(source));
                call(app, source, name, String::new(), logs_itself, f).await.map(CallToolResponse::from)
            })
        }));
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for OpenComposerMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("openComposer", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// The MCP token, or one issued through sign-in, as a bearer header or `?token=`. The server's
/// browser API uses it too.
pub async fn require_token(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let expected = app.config.read().unwrap().mcp.token.clone();
    let header = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    let query = req.uri().query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_string)
    });
    let given = header.or(query).unwrap_or_default();
    // The fixed token (stdio bridge, in-app agent, header-configured clients) or one issued
    // through sign-in.
    if constant_time_eq(given.as_bytes(), expected.as_bytes()) || (!given.is_empty() && crate::oauth::valid(&app, &given)) {
        return next.run(req).await;
    }
    // Tell MCP clients where to sign in (they then open the browser to /authorize).
    let challenge = crate::oauth::challenge(req.headers());
    (StatusCode::UNAUTHORIZED, [(axum::http::header::WWW_AUTHENTICATE, challenge)]).into_response()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

static RUNNING: OnceLock<Mutex<Option<tokio::task::AbortHandle>>> = OnceLock::new();

/// Off unless [`serve_events`] was called: the container server turns it on, the window doesn't.
static EVENTS: AtomicBool = AtomicBool::new(false);

/// More routes for this port, behind the same token (the container server's site list).
static EXTRA: OnceLock<Mutex<Option<axum::Router>>> = OnceLock::new();

/// Also serve `routes` on this port, behind the same token as `/mcp`. Call before [`restart`].
pub fn also_serve(routes: axum::Router) {
    *EXTRA.get_or_init(Default::default).lock().unwrap() = Some(routes);
}

/// Also serve the health and change events (`GET /events`) on this port, behind the same token
/// as `/mcp`. Call before [`restart`].
pub fn serve_events() {
    EVENTS.store(true, Ordering::Relaxed);
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    /// Only this site's events.
    #[serde(default)]
    site: Option<String>,
    /// Start after this event number (what `Last-Event-ID` says on a reconnect).
    #[serde(default)]
    after: Option<u64>,
}

/// Server-sent events, one per [`opencomposer_core::events::Stamped`] as JSON, with `id` its
/// number and `event` its kind. A stream rather than a tool: a tool answers once, so a watcher
/// would have to poll it. A client that reconnects with `Last-Event-ID` (or `?after=`) first
/// gets the kept events it missed. ponytail: one that falls a few hundred events behind skips
/// ahead; resume from the last id seen to fill the gap from what's kept.
async fn events(State(app): State<Arc<App>>, headers: axum::http::HeaderMap, axum::extract::Query(q): axum::extract::Query<EventsQuery>) -> impl IntoResponse {
    use futures_util::StreamExt;
    use tokio::sync::broadcast::error::RecvError;
    // Subscribe before reading the backlog so nothing falls between them.
    let rx = app.events.subscribe();
    let after = headers.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).or(q.after);
    let backlog = after.map(|n| app.events.since(n)).unwrap_or_default();
    let last = backlog.last().map(|e| e.seq).or(after).unwrap_or(0);
    let live = futures_util::stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(e) if e.seq > last => return Some((e, rx)),
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    });
    let site = q.site;
    let stream = futures_util::stream::iter(backlog)
        .chain(live)
        .filter(move |e| std::future::ready(site.as_deref().is_none_or(|s| s == e.site)))
        .map(|e| {
            let data = serde_json::to_string(&e).unwrap_or_default();
            Ok::<_, std::convert::Infallible>(sse::Event::default().id(e.seq.to_string()).event(e.event.kind()).data(data))
        });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// (Re)start the server with the current settings.
pub async fn restart(app: Arc<App>) {
    if let Some(h) = RUNNING.get_or_init(Default::default).lock().unwrap().take() {
        h.abort();
    }
    let cfg = app.config().mcp;
    let ip = if cfg.lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
    let addr = SocketAddr::from((ip, cfg.port));
    let url = format!("http://{}:{}/mcp", if cfg.lan { lan_ip().unwrap_or_else(|| "127.0.0.1".into()) } else { "127.0.0.1".into() }, cfg.port);
    // If the port is taken (another openComposer, a test server…), still serve the in-app
    // agent on a free loopback port, and say so: external clients need the configured one.
    let (listener, fallback) = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => (l, None),
        Err(e) => match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await {
            Ok(l) => (l, Some(format!("port {} is in use ({e}); external MCP clients can't connect until it's free", cfg.port))),
            Err(e2) => {
                mcp_status::set(&app, McpStatus { listening: false, url, lan: cfg.lan, error: Some(format!("can't listen on {addr}: {e}; no fallback either: {e2}")), port: 0 });
                return;
            }
        },
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
    let service = |source: &'static str| {
        let app = app.clone();
        StreamableHttpService::new(
            move || Ok(OpenComposerMcp::new(app.clone(), source)),
            LocalSessionManager::default().into(),
            {
                let mut c = StreamableHttpServerConfig::default();
                c.legacy_session_mode = false;
                c.json_response = true;
                // The token is the gate; LAN clients reach us by IP or hostname.
                c.allowed_hosts = vec![];
                c
            },
        )
    };
    let mut router = axum::Router::new()
        .nest_service("/mcp", service("MCP client"))
        .nest_service("/agent/mcp", service("In-app agent"));
    if EVENTS.load(Ordering::Relaxed) {
        router = router.merge(axum::Router::new().route("/events", axum::routing::get(events)).with_state(app.clone()));
    }
    if let Some(extra) = EXTRA.get_or_init(Default::default).lock().unwrap().clone() {
        router = router.merge(extra);
    }
    let router = router
        .layer(middleware::from_fn_with_state(app.clone(), require_token))
        // Driver web tabs: guarded by a per-launch key in the path, not the bearer token.
        .merge(opencomposer_core::webui::router(app.clone()))
        // Camera live views: guarded by a per-view token in the path.
        .merge(opencomposer_core::camera_live::router())
        // Sign-in for MCP clients; approval happens in the app window.
        .merge(crate::oauth::router(app.clone()));
    mcp_status::set(&app, McpStatus { listening: true, url, lan: cfg.lan, error: fallback, port });
    let task = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            tracing::error!("MCP server stopped: {e}");
        }
    });
    *RUNNING.get_or_init(Default::default).lock().unwrap() = Some(task.abort_handle());
}

/// This machine's LAN address, for the URL shown to other machines.
pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn agent_instructions_cover_discovery_add_and_update() {
        for step in [
            "start with agent_catalog. Only add an entry with a null id",
            "add_agent {kind, name} for a built-in, or add_driver_agent {driver, name, from_library}",
            "Copy driver and from_library from driver_agents",
            "Check the new id with agent_catalog and get_item. Use update_driver for an existing agent",
        ] {
            assert!(super::INSTRUCTIONS.contains(step), "missing MCP guidance for {step}");
        }
    }

    /// The tool list every MCP client sees: names, descriptions, input schemas and hints. A
    /// failure means clients would see something new. If that's meant, rewrite the file with
    /// `OC_UPDATE_SNAPSHOT=1 cargo test -p opencomposer-mcp tool_list` and commit it.
    #[test]
    fn tool_list_is_the_snapshot() {
        let tools = super::OpenComposerMcp::tool_router().list_all();
        let now = serde_json::to_string_pretty(&tools).unwrap() + "\n";
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/snapshots/tools.json");
        if std::env::var_os("OC_UPDATE_SNAPSHOT").is_some() {
            std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
            std::fs::write(path, &now).unwrap();
            return;
        }
        // A Windows checkout has CRLF line ends.
        let was = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        if was != now {
            let line = was.lines().zip(now.lines()).position(|(a, b)| a != b).unwrap_or(was.lines().count().min(now.lines().count()));
            panic!(
                "the MCP tool list changed from snapshots/tools.json at line {}:\n  was: {}\n  now: {}",
                line + 1,
                was.lines().nth(line).unwrap_or("(end)"),
                now.lines().nth(line).unwrap_or("(end)")
            );
        }
    }

    #[test]
    fn routine_editor_exposes_guarded_write() {
        let tool = super::OpenComposerMcp::tool_router().list_all().into_iter().find(|t| t.name == "set_routine_field").unwrap();
        let schema = serde_json::json!(tool);
        assert_eq!(schema["annotations"]["readOnlyHint"], false);
        let required = schema["inputSchema"]["required"].as_array().unwrap();
        for key in ["id", "field", "expected", "value"] {
            assert!(required.contains(&serde_json::json!(key)));
        }
        assert!(schema["inputSchema"]["properties"].get("command").is_none());
    }
}
