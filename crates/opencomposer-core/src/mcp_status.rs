//! What the MCP server is doing: listening where, or why not. The server (opencomposer-mcp)
//! sets it; the in-app agent, the web UI and the settings page read it.

use std::sync::{Mutex, OnceLock};

use crate::state::App;

#[derive(Clone, Debug, serde::Serialize)]
pub struct McpStatus {
    pub listening: bool,
    pub url: String,
    pub lan: bool,
    pub error: Option<String>,
    /// The port actually bound — the configured one, or a fallback when it was taken (the
    /// in-app agent always uses this).
    pub port: u16,
}

static STATUS: OnceLock<Mutex<McpStatus>> = OnceLock::new();

pub fn status() -> McpStatus {
    STATUS
        .get_or_init(|| Mutex::new(McpStatus { listening: false, url: String::new(), lan: false, error: None, port: 0 }))
        .lock()
        .unwrap()
        .clone()
}

/// Record the server's state and tell the UI.
pub fn set(app: &App, s: McpStatus) {
    *STATUS.get_or_init(|| Mutex::new(s.clone())).lock().unwrap() = s.clone();
    app.emit("mcp", &s);
}
