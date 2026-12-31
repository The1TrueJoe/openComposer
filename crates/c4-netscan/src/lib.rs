//! Finding what is on the local network, gently.
//!
//! * [`subnets`]: which networks may be scanned (private ones only, at most [`subnets::MAX_HOSTS`]
//!   addresses each) and this computer's own.
//! * [`probe`]: a rate-limited TCP connect to a few ports per address. A refused connection
//!   still says a host is there.
//! * [`neighbours`]: the computer's ARP/neighbour table, read without root.
//! * [`mdns`]: an mDNS/Bonjour browse.
//! * [`classify`]: a label per host from its MAC vendor, open ports, mDNS services and SDDP.
//! * [`scan`] puts them together and stops when asked.
//!
//! What it is not: a vulnerability scanner. It opens a TCP connection and closes it; it never
//! sends data on it, logs in or tries a password.

pub mod classify;
pub mod mdns;
pub mod neighbours;
pub mod probe;
pub mod subnets;
pub mod wifi;

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Ports probed when none are given: remote access, web, Control4 (5020/5021 Director, 5810
/// system manager, 8883 MQTT), Sonos (1400), Roku (8060), Cast (8008), AirPlay (7000).
pub const DEFAULT_PORTS: &[u16] = &[22, 80, 443, 1400, 5020, 5021, 5810, 7000, 8008, 8060, 8080, 8443, 8883];

/// What to scan and how fast.
#[derive(Clone, Debug)]
pub struct Options {
    /// Networks to probe; empty means this computer's own private networks.
    pub subnets: Vec<ipnet::Ipv4Net>,
    pub ports: Vec<u16>,
    /// TCP connects started per second.
    pub rate: u32,
    pub connect_timeout: Duration,
    /// How long to browse mDNS; zero turns it off.
    pub mdns: Duration,
    /// Addresses and MACs known without looking (a site off this computer's network supplies
    /// them): listed whether or not they answer here, their MAC over the neighbour table's.
    pub supplied: BTreeMap<Ipv4Addr, String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            subnets: vec![],
            ports: DEFAULT_PORTS.to_vec(),
            rate: 150,
            connect_timeout: Duration::from_millis(700),
            mdns: Duration::from_secs(5),
            supplied: BTreeMap::new(),
        }
    }
}

/// A Control4 SDDP answer, passed in by the caller (it has its own discovery).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Sddp {
    pub device_type: String,
    pub manufacturer: String,
    pub model: String,
    pub host: String,
}

/// One address that answered somehow.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Host {
    pub ip: Ipv4Addr,
    /// `aa:bb:cc:dd:ee:ff`, from the neighbour table.
    pub mac: Option<String>,
    /// From the MAC's IEEE registration.
    pub vendor: Option<String>,
    pub hostname: Option<String>,
    pub open_ports: Vec<u16>,
    /// mDNS service types, e.g. `_sonos._tcp`.
    pub services: Vec<String>,
    /// mDNS instance names (what the device calls itself).
    pub names: Vec<String>,
    /// A model from mDNS TXT records or SDDP.
    pub model: Option<String>,
    pub sddp: Option<Sddp>,
    /// What it most likely is, e.g. "Control4 controller", "Sonos speaker".
    pub kind: Option<String>,
    /// Likely Control4 gear (Control4 MAC, SDDP or Director ports).
    pub control4: bool,
    /// How it was found: tcp, arp, mdns, sddp.
    pub found_by: Vec<String>,
}

impl Host {
    /// A host with nothing known yet but its address.
    pub fn new(ip: Ipv4Addr) -> Self {
        Self {
            ip,
            mac: None,
            vendor: None,
            hostname: None,
            open_ports: vec![],
            services: vec![],
            names: vec![],
            model: None,
            sddp: None,
            kind: None,
            control4: false,
            found_by: vec![],
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ScanResult {
    pub hosts: Vec<Host>,
    pub subnets: Vec<String>,
    pub ports: Vec<u16>,
    /// TCP connects made.
    pub probes: usize,
    pub elapsed_ms: u64,
    /// Stopped before the end (the page was left, or asked to stop).
    pub stopped: bool,
    /// What was left out and why, in words.
    pub notes: Vec<String>,
}

fn host<'a>(map: &'a mut BTreeMap<Ipv4Addr, Host>, ip: Ipv4Addr, by: &str) -> &'a mut Host {
    let h = map.entry(ip).or_insert_with(|| Host::new(ip));
    if !h.found_by.iter().any(|b| b == by) {
        h.found_by.push(by.to_string());
    }
    h
}

/// Merge what each source found, by address, and label each host. Pure, for tests.
pub fn merge(
    tcp: &[probe::Answer],
    arp: &BTreeMap<Ipv4Addr, String>,
    mdns: &[mdns::Service],
    sddp: &[(Ipv4Addr, Sddp)],
    within: &[ipnet::Ipv4Net],
) -> Vec<Host> {
    let inside = |ip: &Ipv4Addr| within.is_empty() || within.iter().any(|n| n.contains(ip));
    let mut map: BTreeMap<Ipv4Addr, Host> = BTreeMap::new();
    for a in tcp {
        let h = host(&mut map, a.ip, "tcp");
        if a.open && !h.open_ports.contains(&a.port) {
            h.open_ports.push(a.port);
        }
    }
    for s in mdns.iter().filter(|s| inside(&s.ip)) {
        let h = host(&mut map, s.ip, "mdns");
        if !h.services.contains(&s.service) {
            h.services.push(s.service.clone());
        }
        if !s.instance.is_empty() && !h.names.contains(&s.instance) {
            h.names.push(s.instance.clone());
        }
        if h.hostname.is_none() && !s.host.is_empty() {
            h.hostname = Some(s.host.trim_end_matches('.').trim_end_matches(".local").to_string());
        }
        if h.model.is_none() {
            h.model = s.model.clone();
        }
    }
    for (ip, s) in sddp.iter().filter(|(ip, _)| inside(ip)) {
        let h = host(&mut map, *ip, "sddp");
        if h.hostname.is_none() && !s.host.is_empty() {
            h.hostname = Some(s.host.clone());
        }
        if h.model.is_none() && !s.model.is_empty() {
            h.model = Some(s.model.clone());
        }
        h.sddp = Some(s.clone());
    }
    // The neighbour table only adds a MAC to hosts already found, or a host on a scanned network.
    for (ip, mac) in arp {
        if map.contains_key(ip) || (!within.is_empty() && inside(ip)) {
            host(&mut map, *ip, "arp").mac = Some(mac.clone());
        }
    }
    let mut out: Vec<Host> = map.into_values().collect();
    for h in &mut out {
        h.open_ports.sort_unstable();
        h.services.sort();
        h.vendor = h.mac.as_deref().and_then(classify::vendor);
        let (kind, c4) = classify::kind(h);
        h.kind = kind;
        h.control4 = c4;
    }
    out
}

/// Put supplied neighbours in, found or not.
pub fn add_supplied(hosts: &mut Vec<Host>, supplied: &BTreeMap<Ipv4Addr, String>) {
    for (ip, mac) in supplied {
        let i = match hosts.iter().position(|h| h.ip == *ip) {
            Some(i) => i,
            None => {
                hosts.push(Host::new(*ip));
                hosts.len() - 1
            }
        };
        let h = &mut hosts[i];
        h.mac = Some(mac.clone());
        if !h.found_by.iter().any(|b| b == "supplied") {
            h.found_by.push("supplied".into());
        }
        h.vendor = classify::vendor(mac);
        let (kind, c4) = classify::kind(h);
        h.kind = kind;
        h.control4 = c4;
    }
    hosts.sort_by_key(|h| h.ip);
}

/// Scan: probe the subnets, browse mDNS alongside, read the neighbour table and merge with the
/// caller's SDDP answers. Stops early, keeping what it found, when `stop` turns true.
pub async fn scan(opts: Options, sddp: Vec<(Ipv4Addr, Sddp)>, stop: tokio::sync::watch::Receiver<bool>) -> Result<ScanResult, String> {
    let t = Instant::now();
    let mut notes = Vec::new();
    let nets = if opts.subnets.is_empty() {
        let (nets, n) = subnets::local();
        notes.extend(n);
        nets
    } else {
        opts.subnets.clone()
    };
    for n in &nets {
        subnets::check(n)?;
    }
    if nets.is_empty() {
        return Err("this computer has no private network to scan (10.x, 172.16-31.x or 192.168.x); give a subnet".into());
    }
    let ports: Vec<u16> = {
        let mut p = opts.ports.clone();
        p.sort_unstable();
        p.dedup();
        p.truncate(probe::MAX_PORTS);
        p
    };
    let targets: Vec<Ipv4Addr> = nets.iter().flat_map(|n| n.hosts()).collect();
    let rate = opts.rate.clamp(1, probe::MAX_RATE);
    let mdns_task = (!opts.mdns.is_zero()).then(|| tokio::spawn(mdns::browse(opts.mdns, stop.clone())));
    let (answers, probes, stopped) = probe::sweep(&targets, &ports, rate, opts.connect_timeout, stop.clone()).await;
    let found = match mdns_task {
        Some(task) => match task.await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                notes.push(format!("mDNS browse failed: {e}"));
                vec![]
            }
            Err(_) => vec![],
        },
        None => vec![],
    };
    let arp = match tokio::task::spawn_blocking(neighbours::read).await {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => {
            notes.push(format!(
                "couldn't read this computer's neighbour table, so MAC addresses are missing: {e}"
            ));
            BTreeMap::new()
        }
        Err(_) => BTreeMap::new(),
    };
    let mut hosts = merge(&answers, &arp, &found, &sddp, &nets);
    add_supplied(&mut hosts, &opts.supplied);
    Ok(ScanResult {
        hosts,
        subnets: nets.iter().map(|n| n.to_string()).collect(),
        ports,
        probes,
        elapsed_ms: t.elapsed().as_millis() as u64,
        stopped: stopped || *stop.borrow(),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_sources_by_address() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let tcp = vec![
            probe::Answer {
                ip: ip("192.168.1.172"),
                port: 5021,
                open: true,
            },
            probe::Answer {
                ip: ip("192.168.1.172"),
                port: 22,
                open: true,
            },
            probe::Answer {
                ip: ip("192.168.1.20"),
                port: 80,
                open: false,
            },
        ];
        let mut arp = BTreeMap::new();
        arp.insert(ip("192.168.1.172"), "00:0f:ff:91:63:cb".to_string());
        arp.insert(ip("192.168.1.99"), "11:22:33:44:55:66".to_string());
        arp.insert(ip("10.0.0.5"), "11:22:33:44:55:67".to_string());
        let mdns = vec![mdns::Service {
            service: "_sonos._tcp".into(),
            instance: "Den".into(),
            host: "Sonos-ABC.local.".into(),
            ip: ip("192.168.1.30"),
            port: 1443,
            model: Some("One".into()),
        }];
        let nets = vec!["192.168.1.0/24".parse().unwrap()];
        let hosts = merge(&tcp, &arp, &mdns, &[], &nets);
        let ips: Vec<String> = hosts.iter().map(|h| h.ip.to_string()).collect();
        assert_eq!(ips, ["192.168.1.20", "192.168.1.30", "192.168.1.99", "192.168.1.172"]);
        let ea = hosts.iter().find(|h| h.ip == ip("192.168.1.172")).unwrap();
        assert_eq!(ea.open_ports, [22, 5021]);
        assert!(ea.control4);
        assert_eq!(ea.found_by, ["tcp", "arp"]);
        let sonos = hosts.iter().find(|h| h.ip == ip("192.168.1.30")).unwrap();
        assert_eq!(sonos.hostname.as_deref(), Some("Sonos-ABC"));
        assert_eq!(sonos.kind.as_deref(), Some("Sonos speaker"));
        // A refused port says the host is there but isn't listed as open.
        assert!(hosts.iter().find(|h| h.ip == ip("192.168.1.20")).unwrap().open_ports.is_empty());
    }

    #[test]
    fn supplied_neighbours_are_listed_and_win() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let mut hosts = vec![Host::new(ip("192.168.1.20"))];
        hosts[0].mac = Some("11:22:33:44:55:66".into());
        let supplied = BTreeMap::from([
            (ip("192.168.1.20"), "aa:bb:cc:dd:ee:ff".to_string()),
            (ip("192.168.1.5"), "00:0f:ff:01:02:03".to_string()),
        ]);
        add_supplied(&mut hosts, &supplied);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].ip, ip("192.168.1.5"));
        assert_eq!(hosts[0].found_by, ["supplied"]);
        assert_eq!(hosts[1].mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
    }
}
