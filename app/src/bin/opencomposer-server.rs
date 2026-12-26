//! openComposer without a window: the MCP server and the controllers it may reach, set up
//! from the environment and a sites file, for running in a container under an orchestrator.
//!
//!   opencomposer-server            serve (the default)
//!   opencomposer-server check      read the identity and sites file, print the sites, exit
//!   opencomposer-server health     exit 0 if the MCP port answers (for a container healthcheck)
//!   opencomposer-server relay-init <public host[:port]>
//!                                  set up openComposer's own relay in OC_RELAY_DIR, exit
//!   opencomposer-server version
//!
//! Environment (each secret also takes a `_FILE` form, for Docker/Kubernetes secrets):
//!   OPENCOMPOSER_DATA   data folder (config, pinned fingerprints, backups, logs). Image: /data
//!   C4_CERT, C4_KEY     client certificate and key (PEM), or
//!   C4_P12, C4_P12_PASSWORD
//!   OC_SITES            sites file (default $OPENCOMPOSER_DATA/sites.json)
//!   OC_MCP_TOKEN        bearer token MCP clients send (default: the saved or a new one,
//!                       written to $OPENCOMPOSER_DATA/mcp-token)
//!   OC_MCP_PORT         default 7710
//!   OC_LISTEN           "all" (default, for a container) or "loopback"
//!   OC_DRIVER_UPDATES   hours between scheduled driver update checks (applied on bypass and
//!                       auto sites, proposed on approve ones); "off" or 0 turns them off
//!                       (the default)
//!   OC_RELAY_DIR        openComposer's relay folder (default $OPENCOMPOSER_DATA/relay)
//!
//! See site/src/pages/docs/server.md for setup.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use opencomposer_core::config::{self, AccessMode, SavedDirector};
use opencomposer::mcp;
use opencomposer_core::{certs, state};
use serde::Deserialize;

#[derive(Deserialize)]
struct SitesFile {
    sites: Vec<Site>,
}

/// One controller the server may reach.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    /// Stable id agents pass as `director`; keep it when the address changes.
    id: String,
    name: String,
    /// Address or hostname of the controller (or a tunnel/VPN address that reaches it).
    host: String,
    /// read_only, approve, auto or bypass. Approve waits for a click nobody can give here.
    mode: AccessMode,
    /// SHA-256 of the controller's certificate. Unset: pinned on first connect.
    #[serde(default)]
    fingerprint: Option<String>,
    #[serde(default = "yes")]
    web_api: bool,
    #[serde(default)]
    web_api_addr: Option<String>,
}

fn yes() -> bool {
    true
}

fn env(name: &str) -> anyhow::Result<Option<String>> {
    if let Ok(v) = std::env::var(name) {
        return Ok(Some(v));
    }
    match std::env::var(format!("{name}_FILE")) {
        Ok(p) => Ok(Some(
            std::fs::read_to_string(&p)
                .with_context(|| format!("{name}_FILE={p}"))?
                .trim_end()
                .to_string(),
        )),
        Err(_) => Ok(None),
    }
}

fn port() -> anyhow::Result<u16> {
    Ok(match env("OC_MCP_PORT")? {
        Some(p) => p
            .parse()
            .with_context(|| format!("OC_MCP_PORT is \"{p}\""))?,
        None => config::DEFAULT_MCP_PORT,
    })
}

fn identity() -> anyhow::Result<certs::StoredIdentity> {
    if let Some(p12) = std::env::var_os("C4_P12") {
        let password = env("C4_P12_PASSWORD")?
            .context("C4_P12 is set; set C4_P12_PASSWORD (or C4_P12_PASSWORD_FILE) too")?;
        return certs::from_p12(p12.as_ref(), &password);
    }
    match (std::env::var_os("C4_CERT"), std::env::var_os("C4_KEY")) {
        (Some(c), Some(k)) => certs::from_pem_files(c.as_ref(), k.as_ref()),
        _ => bail!("no client certificate: set C4_CERT and C4_KEY, or C4_P12 and C4_P12_PASSWORD"),
    }
}

fn sites(data: &Path) -> anyhow::Result<(PathBuf, Vec<Site>)> {
    let path = std::env::var_os("OC_SITES")
        .map(PathBuf::from)
        .unwrap_or_else(|| data.join("sites.json"));
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("sites file {}", path.display()))?;
    let f: SitesFile =
        serde_json::from_str(&text).with_context(|| format!("sites file {}", path.display()))?;
    let mut seen = std::collections::HashSet::new();
    for s in &f.sites {
        if s.id.trim().is_empty() || !seen.insert(s.id.clone()) {
            bail!(
                "sites file {}: every site needs its own non-empty id (\"{}\")",
                path.display(),
                s.id
            );
        }
    }
    Ok((path, f.sites))
}

fn mode_name(m: &AccessMode) -> &'static str {
    match m {
        AccessMode::ReadOnly => "read_only",
        AccessMode::Approve => "approve",
        AccessMode::Auto => "auto",
        AccessMode::Bypass => "bypass",
    }
}

/// Write a secret where only the owner can read it, the way the config file is saved.
fn write_private(path: &Path, value: &str) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, value)?;
    config::restrict(&tmp);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

async fn health() -> anyhow::Result<()> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port()?));
    tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(addr))
        .await
        .context("timed out")?
        .with_context(|| format!("nothing listening on {addr}"))?;
    Ok(())
}

/// `relay-init <public host[:port]>`: write openComposer's relay folder (CA, server keys,
/// server.conf) for the relay container to mount. Local files only.
fn relay_init() -> anyhow::Result<()> {
    let Some(host) = std::env::args().nth(2) else {
        bail!("usage: opencomposer-server relay-init <public host or address>[:port]  (where controllers will dial the relay)");
    };
    let endpoint = c4_relay::Endpoint::parse(&host)?;
    let paths = config::Paths::resolve()?;
    let dir = opencomposer_core::relay::dir_for(&paths);
    let out = opencomposer_core::relay::init(&dir, &endpoint).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    println!("{}", out["note"].as_str().unwrap_or_default());
    println!("relay folder: {}", dir.display());
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "serve".into());
    match cmd.as_str() {
        "version" | "--version" => {
            println!("opencomposer-server {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "health" => return health().await,
        "relay-init" => return relay_init(),
        "serve" | "check" => {}
        other => bail!("unknown command \"{other}\": use serve, check, health, relay-init or version"),
    }

    let paths = config::Paths::resolve()?;
    let _log = opencomposer_core::init_logging(&paths);
    let id = identity()?;
    let (sites_path, sites) = sites(&paths.data)?;
    if cmd == "check" {
        println!(
            "identity ok; {} site(s) in {}:",
            sites.len(),
            sites_path.display()
        );
        for s in &sites {
            println!(
                "  {:<16} {:<10} {}  ({})",
                s.id,
                mode_name(&s.mode),
                s.host,
                s.name
            );
        }
        return Ok(());
    }

    let app = state::App::new(paths.clone());
    app.use_identity(id);
    let token = env("OC_MCP_TOKEN")?;
    let lan = match env("OC_LISTEN")?.as_deref() {
        None | Some("all") => true,
        Some("loopback") => false,
        Some(other) => bail!("OC_LISTEN is \"{other}\"; use \"all\" or \"loopback\""),
    };
    let port = port()?;
    let driver_updates = match env("OC_DRIVER_UPDATES")?.as_deref().map(str::trim) {
        None => None,
        Some("" | "off" | "0") => Some(0),
        Some(h) => Some(h.parse::<u32>().with_context(|| {
            format!("OC_DRIVER_UPDATES is \"{h}\"; give hours between checks, or \"off\"")
        })?),
    };
    let cfg = app.update_config(|c| {
        if let Some(h) = driver_updates {
            c.driver_updates.auto = h > 0;
            if h > 0 {
                c.driver_updates.every_hours = h;
            }
        }
        // Keep fingerprints pinned by an earlier run for the same site and address, so a
        // changed certificate is refused instead of trusted afresh.
        let earlier = std::mem::take(&mut c.directors);
        for s in &sites {
            let kept = earlier.iter().find(|d| d.id == s.id && d.host == s.host);
            c.directors.push(SavedDirector {
                id: s.id.clone(),
                name: s.name.clone(),
                host: s.host.clone(),
                fingerprint: s
                    .fingerprint
                    .clone()
                    .or_else(|| kept.and_then(|d| d.fingerprint.clone())),
                mode: s.mode.clone(),
                web_api: s.web_api,
                web_api_addr: s.web_api_addr.clone(),
                web_api_fingerprint: kept.and_then(|d| d.web_api_fingerprint.clone()),
            });
        }
        c.active_director = sites.first().map(|s| s.id.clone());
        c.mcp.port = port;
        c.mcp.lan = lan;
        if let Some(t) = &token {
            c.mcp.token = t.clone();
        }
    })?;
    for s in &sites {
        tracing::info!(site = %s.id, host = %s.host, mode = mode_name(&s.mode), "site");
        if s.mode == AccessMode::Approve {
            tracing::warn!(site = %s.id, "approve mode: writes wait for an approval nobody can give here, then expire; use bypass or read_only");
        }
    }

    if cfg.driver_updates.auto {
        tracing::info!(
            "scheduled driver updates every {} h",
            cfg.driver_updates.every_hours
        );
    }
    tokio::spawn(opencomposer_core::driver_updates::run(app.clone(), true));
    mcp::restart(app.clone()).await;
    let st = opencomposer_core::mcp_status::status();
    if !st.listening || st.port != port || st.lan != lan {
        bail!(
            "the MCP server is not listening on port {port}: {}",
            st.error.unwrap_or_else(|| "port taken".into())
        );
    }
    if token.is_none() {
        let f = paths.data.join("mcp-token");
        write_private(&f, &cfg.mcp.token)?;
        tracing::info!("MCP bearer token in {}", f.display());
    }
    tracing::info!(
        "openComposer server {} listening on {}:{port}/mcp",
        env!("CARGO_PKG_VERSION"),
        if lan { "0.0.0.0" } else { "127.0.0.1" }
    );

    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    tracing::info!("stopping");
    Ok(())
}
