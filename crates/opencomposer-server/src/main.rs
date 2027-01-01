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
//!   OC_SITES            sites file (default $OPENCOMPOSER_DATA/sites.json). With none named
//!                       and no default one, the sites are those saved over /sites
//!   OC_MCP_TOKEN        bearer token MCP clients send (default: the saved or a new one,
//!                       written to $OPENCOMPOSER_DATA/mcp-token)
//!   OC_MCP_PORT         default 7710
//!   OC_LISTEN           "all" (default, for a container) or "loopback"
//!   OC_DRIVER_UPDATES   hours between scheduled driver update checks (applied on bypass and
//!                       auto sites, proposed on approve ones); "off" or 0 turns them off
//!                       (the default)
//!   OC_RELAY_DIR        openComposer's relay folder (default $OPENCOMPOSER_DATA/relay)
//!   OC_UI_PORT          serve the window's UI to browsers on this port (off when unset)
//!   OC_UI_LISTEN        "loopback" (default) or "all"
//!   OC_UI_DIR           the built UI (ui/dist) to serve at / and at each site's page,
//!                       /sites/<id>/ (the image has it); without it only the API is served
//!
//! Besides /mcp, the port serves /events: health and change events as server-sent events,
//! and /sites, to add, change and remove sites while it runs (see `site_api`), behind the same
//! token (opencomposer_core::events). With OC_UI_PORT, a second port serves
//! the UI's commands and events to a browser, behind the same token, for the whole server at /
//! and for one site at /sites/<id>/ (see `ui`).
//!
//! See site/src/pages/docs/server.md for setup.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use axum::serve::ListenerExt;
use c4_site::AccessMode;
use c4_site::file::{self, Entry, FileError};
use opencomposer_core::config;
use opencomposer_core::{certs, state};

mod site_api;
mod ui;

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

/// The sites file, or `None` when none is named and the default one isn't there: the sites are
/// then the ones saved by an earlier run, kept over the site API (`site_api`).
fn sites(data: &Path) -> anyhow::Result<Option<(PathBuf, Vec<Entry>)>> {
    let named = std::env::var_os("OC_SITES").map(PathBuf::from);
    let path = named.clone().unwrap_or_else(|| data.join("sites.json"));
    if named.is_none() && !path.exists() {
        return Ok(None);
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("sites file {}", path.display()))?;
    let sites = match file::parse(&text) {
        Err(e @ (FileError::Id(_) | FileError::Proxy { .. })) => {
            bail!("sites file {}: {e}", path.display())
        }
        r => r.with_context(|| format!("sites file {}", path.display()))?,
    };
    Ok(Some((path, sites)))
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
    let file = sites(&paths.data)?;
    let app = state::App::new(paths.clone());
    if cmd == "check" {
        match &file {
            Some((path, sites)) => {
                println!("identity ok; {} site(s) in {}:", sites.len(), path.display());
                for s in sites {
                    println!("  {:<16} {:<10} {}  ({})", s.id, s.mode.as_str(), s.host, s.name);
                }
            }
            None => {
                let saved = app.config().directors;
                println!("identity ok; no sites file, {} saved site(s):", saved.len());
                for s in &saved {
                    println!("  {:<16} {:<10} {}  ({})", s.id, s.mode.as_str(), s.host, s.name);
                }
            }
        }
        return Ok(());
    }

    app.use_identity(id);
    let token = env("OC_MCP_TOKEN")?;
    let lan = match env("OC_LISTEN")?.as_deref() {
        None | Some("all") => true,
        Some("loopback") => false,
        Some(other) => bail!("OC_LISTEN is \"{other}\"; use \"all\" or \"loopback\""),
    };
    let port = port()?;
    let ui_port = match env("OC_UI_PORT")? {
        Some(p) => Some(
            p.parse::<u16>()
                .with_context(|| format!("OC_UI_PORT is \"{p}\""))?,
        ),
        None => None,
    };
    let ui_ip: std::net::IpAddr = match env("OC_UI_LISTEN")?.as_deref() {
        None | Some("loopback") => [127, 0, 0, 1].into(),
        Some("all") => [0, 0, 0, 0].into(),
        Some(other) => bail!("OC_UI_LISTEN is \"{other}\"; use \"loopback\" or \"all\""),
    };
    let ui_dir = std::env::var_os("OC_UI_DIR").map(PathBuf::from);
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
        if let Some((_, sites)) = &file {
            let earlier = std::mem::take(&mut c.directors);
            c.directors = sites.iter().map(|s| s.to_site(&earlier)).collect();
            c.active_director = sites.first().map(|s| s.id.clone());
        }
        c.mcp.port = port;
        c.mcp.lan = lan;
        if let Some(t) = &token {
            c.mcp.token = t.clone();
        }
    })?;
    if file.is_none() {
        tracing::info!("no sites file: {} saved site(s), changed over /sites", cfg.directors.len());
    }
    for s in &cfg.directors {
        tracing::info!(site = %s.id, host = %s.host, mode = s.mode.as_str(), "site");
        if s.mode == AccessMode::Approve {
            if ui_port.is_none() {
                tracing::warn!(site = %s.id, "approve mode: writes wait for an approval nobody can give without OC_UI_PORT, then expire; use bypass or read_only, or approve them on the site's page");
            }
        }
    }

    if cfg.driver_updates.auto {
        tracing::info!(
            "scheduled driver updates every {} h",
            cfg.driver_updates.every_hours
        );
    }
    tokio::spawn(opencomposer_core::driver_updates::run(app.clone(), true));
    opencomposer_mcp::serve_events();
    opencomposer_mcp::also_serve(site_api::router(app.clone()));
    opencomposer_mcp::restart(app.clone()).await;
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
        "openComposer server {} listening on {}:{port}/mcp (events at /events)",
        env!("CARGO_PKG_VERSION"),
        if lan { "0.0.0.0" } else { "127.0.0.1" }
    );
    if let Some(p) = ui_port {
        let addr = std::net::SocketAddr::new(ui_ip, p);
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("OC_UI_PORT: can't listen on {addr}"))?;
        let what = if ui_dir.is_some() { "the UI" } else { "the UI's API" };
        tracing::info!("{what} on http://{addr}/ (same token as MCP)");
        let router = ui::router(app.clone(), ui_dir);
        // Small answers go out at once rather than waiting on the last one's ACK (Nagle).
        let listener = listener.tap_io(|tcp| {
            let _ = tcp.set_nodelay(true);
        });
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!("UI server stopped: {e}");
            }
        });
    }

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
