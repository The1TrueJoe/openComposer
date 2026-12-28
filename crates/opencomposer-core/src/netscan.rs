//! The network scan (Network › Scan) and its tool: what is on this computer's local networks
//! beyond what SDDP announces, with likely Control4 gear and common AV and home devices
//! labelled, and each address matched to the project device identified at it.
//!
//! What it is not: an intrusion tool. Private subnets only, a gentle rate, a TCP connect that
//! is closed at once, no logins. One scan at a time; leaving the page stops it.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{App, AppError, AppResult};

fn current() -> &'static Mutex<Option<tokio::sync::watch::Sender<bool>>> {
    static C: OnceLock<Mutex<Option<tokio::sync::watch::Sender<bool>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ScanArgs {
    /// Director id, name or host whose project devices to match addresses against. Omit for
    /// the active one; the scan runs without it if none is connected.
    #[serde(default)]
    pub director: Option<String>,
    /// Private subnets to scan, e.g. `192.168.1.0/24` (a bare address means its /24; at most a
    /// /22 each). Omit for this computer's own private networks.
    #[serde(default)]
    pub subnets: Vec<String>,
    /// TCP ports to probe (at most 32). Omit for the default list: 22, 80, 443, 1400, 5020,
    /// 5021, 5810, 7000, 8008, 8060, 8080, 8443, 8883.
    #[serde(default)]
    pub ports: Option<Vec<u16>>,
    /// Connects started per second (default 150, at most 500).
    #[serde(default)]
    pub rate: Option<u32>,
    /// Browse mDNS/Bonjour too (default true).
    #[serde(default)]
    pub mdns: Option<bool>,
    /// Listen for SDDP announcements too (default true).
    #[serde(default)]
    pub sddp: Option<bool>,
}

/// The controller and neighbours a site supplies, by IPv4 address.
fn supplied(site: &c4_site::Site) -> std::collections::BTreeMap<Ipv4Addr, String> {
    let controller = site.controller_host().zip(site.mac.clone());
    controller
        .into_iter()
        .chain(site.neighbours.iter().map(|n| (n.address.clone(), n.mac.clone())))
        .filter_map(|(ip, mac)| Some((ip.trim().parse().ok()?, c4_netscan::neighbours::mac(mac.trim())?)))
        .collect()
}

/// Run a scan; a new one stops the one before. Read-only.
pub async fn scan(app: &Arc<App>, a: ScanArgs) -> AppResult<Value> {
    let subnets = a
        .subnets
        .iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| c4_netscan::subnets::parse(s))
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::Other)?;
    let mut opts = c4_netscan::Options {
        subnets,
        ..Default::default()
    };
    if let Some(p) = a.ports.filter(|p| !p.is_empty()) {
        if p.contains(&0) {
            return Err(AppError::Other("port 0 isn't a port".into()));
        }
        opts.ports = p;
    }
    if let Some(r) = a.rate {
        opts.rate = r;
    }
    if a.mdns == Some(false) {
        opts.mdns = Duration::ZERO;
    }
    // What a site off this network says is on it, which the scan can't see from here.
    if let Ok(site) = app.resolve_director(a.director.as_deref()) {
        opts.supplied = supplied(&site);
    }
    let (tx, rx) = tokio::sync::watch::channel(false);
    if let Some(old) = current().lock().unwrap().replace(tx) {
        let _ = old.send(true);
    }
    let sddp = if a.sddp.unwrap_or(true) {
        c4_director::discovery::discover("*", Duration::from_secs(4))
            .await
            .unwrap_or_default()
    } else {
        vec![]
    };
    let sddp: Vec<(Ipv4Addr, c4_netscan::Sddp)> = sddp
        .into_iter()
        .filter_map(|d| {
            let ip = d.address.split(':').next()?.parse().ok()?;
            Some((
                ip,
                c4_netscan::Sddp {
                    device_type: d.device_type,
                    manufacturer: d.manufacturer,
                    model: d.model,
                    host: d.host,
                },
            ))
        })
        .collect();
    let result = c4_netscan::scan(opts, sddp, rx).await.map_err(AppError::Other)?;
    // Match addresses to the project, when a Director is at hand; the scan stands without one.
    let bindings = match app.session(a.director.as_deref()).await {
        Ok(s) => s.snapshot(false).await.ok().map(|snap| {
            let p = &snap.project;
            p.network_bindings
                .iter()
                .filter(|b| !b.address.is_empty())
                .map(|b| {
                    (
                        b.address.split(':').next().unwrap_or("").to_string(),
                        json!({ "id": b.device, "name": p.name_of(b.device), "path": p.path(b.device) }),
                    )
                })
                .collect::<Vec<_>>()
        }),
        Err(_) => None,
    };
    let hosts: Vec<Value> = result
        .hosts
        .iter()
        .map(|h| {
            let mut v = serde_json::to_value(h).unwrap_or_default();
            let ip = h.ip.to_string();
            let matched: Vec<&Value> = bindings.iter().flatten().filter(|(addr, _)| *addr == ip).map(|(_, d)| d).collect();
            v["project"] = json!(matched);
            v
        })
        .collect();
    Ok(json!({
        "hosts": hosts,
        "subnets": result.subnets,
        "ports": result.ports,
        "probes": result.probes,
        "elapsed_ms": result.elapsed_ms,
        "stopped": result.stopped,
        "notes": result.notes,
        "control4": result.hosts.iter().filter(|h| h.control4).count(),
        "matched_project": bindings.is_some(),
    }))
}

/// Stop the scan that is running, if one is; it returns what it found so far.
pub fn stop() -> Value {
    let stopped = current().lock().unwrap().take().map(|t| t.send(true).is_ok()).unwrap_or(false);
    json!({ "stopped": stopped })
}
