//! Run openComposer's MCP server without a window, for end-to-end tests.
//!
//!   OPENCOMPOSER_DATA=/tmp/oc C4_CERT=client.pem C4_KEY=client.key \
//!     cargo run -p opencomposer-mcp --example headless -- <writable-host> [<read-only-host>]
//!
//! Writes to the first host are approved automatically (point it at a Virtual
//! Director, or a controller you own and may change); the second host is added
//! read-only. `OC_WRITES=read-only` makes every host read-only. The identity can come
//! from a .p12 instead of PEM files (`C4_P12`, `C4_P12_PASSWORD`); either way it stays in
//! memory. Each host's pinned fingerprints are kept between runs in the same data folder. The MCP server listens on this
//! computer only. Its bearer token and the web UI key go to owner-only files in the data
//! folder (`mcp-token`, `webui-key`), not the terminal, where logs and scrollback keep them.

use std::time::Duration;

use c4_site::{AccessMode, Site};
use opencomposer_core::{certs, config, state};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let hosts: Vec<String> = std::env::args().skip(1).collect();
    let app = state::App::new(config::Paths::resolve()?);
    let id = match std::env::var_os("C4_P12") {
        Some(p12) => {
            let password = std::env::var("C4_P12_PASSWORD").map_err(|_| anyhow::anyhow!("set C4_P12_PASSWORD for C4_P12"))?;
            certs::from_p12(p12.as_ref(), &password)?
        }
        None => certs::from_pem_files(std::env::var("C4_CERT")?.as_ref(), std::env::var("C4_KEY")?.as_ref())?,
    };
    app.use_identity(id);
    let writes = match std::env::var("OC_WRITES").as_deref() {
        Ok("read-only") => false,
        Ok("auto") | Err(_) => true,
        Ok(other) => anyhow::bail!("OC_WRITES is \"{other}\"; use \"read-only\", or \"auto\" (the default)"),
    };
    app.update_config(|c| {
        // Keep the fingerprints an earlier run pinned for the same host, so a changed
        // certificate is noticed instead of trusted afresh.
        let earlier = std::mem::take(&mut c.directors);
        for (i, h) in hosts.iter().enumerate() {
            let id = format!("d{i}");
            let kept = earlier.iter().find(|d| d.id == id && &d.host == h);
            c.directors.push(Site {
                name: if i == 0 { "Virtual".into() } else { "Real".into() },
                host: h.clone(),
                fingerprint: kept.and_then(|d| d.fingerprint.clone()),
                mode: if i == 0 && writes { AccessMode::Approve } else { AccessMode::ReadOnly },
                // Only the virtual one; its web API is loopback-only, reached via an SSH tunnel.
                web_api: i == 0,
                web_api_addr: if i == 0 { std::env::var("VIRTUAL_WEB_API").ok() } else { None },
                sysman_fingerprint: kept.filter(|d| d.address.is_none() && d.proxy.is_none())
                    .and_then(|d| d.sysman_fingerprint.clone()),
                web_api_fingerprint: kept.and_then(|d| d.web_api_fingerprint.clone()),
                proxy: None,
                address: None,
                mac: None,
                neighbours: vec![],
                id,
            });
        }
        c.active_director = Some("d0".into());
        // Loopback only: the default listens on the whole network, and this harness
        // auto-approves writes.
        c.mcp.lan = false;
    })?;
    opencomposer_mcp::restart(app.clone()).await;
    let cfg = app.config();
    // The listening port, which is a free loopback one when the configured port is taken
    // (e.g. by the installed app): `url` names the configured one.
    let st = opencomposer_core::mcp_status::status();
    anyhow::ensure!(st.listening && !st.lan, "the MCP server is not listening on loopback only: {:?}", st.error);
    let data = config::Paths::resolve()?.data;
    let token = write_private(&data.join("mcp-token"), &cfg.mcp.token)?;
    let key = write_private(&data.join("webui-key"), opencomposer_core::webui::key())?;
    println!("MCP http://127.0.0.1:{}/mcp; token in {}, web UI key in {}", st.port, token.display(), key.display());

    // Auto-approver for the writable (virtual) Director only.
    let a2 = app.clone();
    tokio::spawn(async move {
        loop {
            for ap in a2.approvals.list() {
                if ap.status == opencomposer_core::approvals::Status::Pending && ap.director_id == "d0" {
                    println!("auto-approving: {:?}", ap.descriptions);
                    a2.approvals.decide(&ap.id, true, None);
                }
            }
            // Stand-in for the person clicking Allow on an MCP sign-in.
            for r in opencomposer_mcp::oauth::pending() {
                println!("auto-approving sign-in for {}", r.client_name);
                opencomposer_mcp::oauth::decide(&r.id, true);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
    tokio::signal::ctrl_c().await?;
    Ok(())
}

/// Write a secret where only the owner can read it, the way the config file is saved.
fn write_private(path: &std::path::Path, value: &str) -> anyhow::Result<std::path::PathBuf> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, value)?;
    config::restrict(&tmp);
    std::fs::rename(&tmp, path)?;
    Ok(path.to_path_buf())
}
