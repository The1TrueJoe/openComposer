//! An mDNS/Bonjour browse: every service type the network announces (the DNS-SD meta query)
//! plus a list of common AV and home ones, each resolved to an address.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};

const META: &str = "_services._dns-sd._udp.local.";

/// Browsed even if nothing answers the meta query.
pub const KNOWN: &[&str] = &[
    "_sonos._tcp.local.",
    "_googlecast._tcp.local.",
    "_airplay._tcp.local.",
    "_raop._tcp.local.",
    "_hue._tcp.local.",
    "_spotify-connect._tcp.local.",
    "_amzn-wplay._tcp.local.",
    "_androidtvremote2._tcp.local.",
    "_hap._tcp.local.",
    "_matter._tcp.local.",
    "_companion-link._tcp.local.",
    "_ipp._tcp.local.",
    "_printer._tcp.local.",
    "_http._tcp.local.",
    "_ssh._tcp.local.",
    "_smb._tcp.local.",
    "_device-info._tcp.local.",
    "_esphomelib._tcp.local.",
    "_home-assistant._tcp.local.",
];

/// One resolved instance on one address.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Service {
    /// The type without the domain, e.g. `_sonos._tcp`.
    pub service: String,
    /// The instance's own name, e.g. "Living Room".
    pub instance: String,
    pub host: String,
    pub ip: Ipv4Addr,
    pub port: u16,
    /// A model from the TXT record, when it has one.
    pub model: Option<String>,
}

fn start(d: &ServiceDaemon, tx: &tokio::sync::mpsc::UnboundedSender<ServiceEvent>, browsing: &mut HashSet<String>, ty: &str) {
    if !browsing.insert(ty.to_string()) {
        return;
    }
    if let Ok(r) = d.browse(ty) {
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Ok(ev) = r.recv_async().await {
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
    }
}

fn unescape(s: &str) -> String {
    s.replace("\\.", ".").replace("\\\\", "\\")
}

/// `Living Room._sonos._tcp.local.` → `Living Room`.
pub fn instance_of(fullname: &str, ty_domain: &str) -> String {
    let base = fullname.strip_suffix(ty_domain).unwrap_or(fullname).trim_end_matches('.');
    unescape(base)
}

/// A service type the meta query named, if it looks like one.
pub fn service_type(name: &str) -> Option<String> {
    let n = unescape(name);
    (n.starts_with('_') && (n.ends_with("._tcp.local.") || n.ends_with("._udp.local."))).then_some(n)
}

/// Browse for `dur` (or until `stop`), then shut the daemon down.
pub async fn browse(dur: Duration, mut stop: tokio::sync::watch::Receiver<bool>) -> Result<Vec<Service>, String> {
    let d = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut browsing = HashSet::new();
    start(&d, &tx, &mut browsing, META);
    for k in KNOWN {
        start(&d, &tx, &mut browsing, k);
    }
    let mut out: Vec<Service> = Vec::new();
    let deadline = tokio::time::sleep(dur);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => break,
            r = stop.changed() => if r.is_err() || *stop.borrow() { break },
            ev = rx.recv() => match ev {
                Some(ServiceEvent::ServiceFound(ty, name)) if ty == META => {
                    if let Some(t) = service_type(&name) {
                        start(&d, &tx, &mut browsing, &t);
                    }
                }
                Some(ServiceEvent::ServiceResolved(r)) => {
                    let model = ["model", "md", "mdl", "am"].iter().find_map(|k| r.get_property_val_str(k)).map(str::to_string).filter(|m| !m.is_empty());
                    let service = r.ty_domain.trim_end_matches('.').trim_end_matches(".local").to_string();
                    let instance = instance_of(r.get_fullname(), &r.ty_domain);
                    for ip in r.get_addresses_v4() {
                        let s = Service { service: service.clone(), instance: instance.clone(), host: r.get_hostname().to_string(), ip, port: r.get_port(), model: model.clone() };
                        if !out.contains(&s) {
                            out.push(s);
                        }
                    }
                }
                Some(_) => {}
                None => break,
            }
        }
    }
    let _ = d.shutdown();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_apart() {
        assert_eq!(instance_of("Living Room._sonos._tcp.local.", "_sonos._tcp.local."), "Living Room");
        assert_eq!(instance_of("Mr\\. Den._airplay._tcp.local.", "_airplay._tcp.local."), "Mr. Den");
        assert_eq!(service_type("_sonos._tcp.local.").as_deref(), Some("_sonos._tcp.local."));
        assert_eq!(service_type("_sonos\\._tcp.local.").as_deref(), Some("_sonos._tcp.local."));
        assert_eq!(service_type("Kitchen._sonos._tcp.local."), None);
    }
}
