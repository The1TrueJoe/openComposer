//! What a controller's system manager reports about the machine itself, parsed into plain
//! data: services and their boot setting (`status`), load, memory and processes (`procpoll`),
//! and the machine's disks, interfaces, sockets, packages and kernel log (`sysinfo`). The
//! transport is the crate root; this module only reads text.
//!
//! The answers are the output of ordinary tools (`free`-style meminfo, busybox `df`, `ps`,
//! `ifconfig`, `netstat`, `dpkg -l`) wrapped in XML-like tags, seen on OS 3.3. Parsing is
//! forgiving: a line that doesn't fit is skipped, never an error, so a different OS release
//! shows less rather than nothing.

use std::collections::BTreeMap;

use serde::Serialize;

/// Memory in KB, from meminfo. `used` is what programs hold: total less free, buffers, page
/// cache and reclaimable slab, as `free` counts it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Memory {
    pub total_kb: u64,
    pub free_kb: u64,
    pub available_kb: u64,
    pub used_kb: u64,
    pub buffers_kb: u64,
    pub cached_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

/// Load averages and the scheduler's running/total task counts (`/proc/loadavg`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Load {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
    pub running: u32,
    pub tasks: u32,
}

/// One process. `procpoll` gives the name, resident memory and CPU share; `sysinfo`'s process
/// list adds the user, virtual size, state and full command, matched by pid.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub rss_kb: u64,
    /// Percent of one CPU, as `top` shows it (can pass 100 on more than one core).
    pub cpu: f64,
    /// A kernel thread: no memory of its own.
    pub kernel: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ProcPoll {
    pub load: Option<Load>,
    pub memory: Memory,
    pub processes: Vec<Process>,
}

/// A service the system manager runs, and whether it's on: enabled services are kept running
/// and start at boot; disabled ones are stopped.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Service {
    pub name: String,
    pub enabled: bool,
    /// The word the system manager used (`enabled`, `disabled`, or something newer).
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Disk {
    pub filesystem: String,
    pub mount: String,
    pub size_kb: u64,
    pub used_kb: u64,
    pub available_kb: u64,
    /// Another controller's share, mounted over the network.
    pub network: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Interface {
    pub name: String,
    pub mac: Option<String>,
    pub ipv4: Option<String>,
    pub netmask: Option<String>,
    pub ipv6: Vec<String>,
    pub up: bool,
    pub running: bool,
    pub loopback: bool,
    pub mtu: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_errors: u64,
    pub tx_errors: u64,
}

/// A socket from `netstat`. `state` is empty for UDP.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Socket {
    pub proto: String,
    pub local_address: String,
    pub local_port: u16,
    pub remote_address: String,
    pub remote_port: u16,
    pub state: String,
}

/// One row of the process list in `sysinfo` (busybox `ps`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PsRow {
    pub pid: u32,
    pub user: String,
    pub vsz_kb: u64,
    pub state: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub arch: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SysInfo {
    pub uname: String,
    pub disks: Vec<Disk>,
    pub memory: Memory,
    pub interfaces: Vec<Interface>,
    pub sockets: Vec<Socket>,
    pub hosts: Vec<String>,
    pub processes: Vec<PsRow>,
    pub packages: Vec<Package>,
    /// The kernel's ring buffer, as is.
    pub kernel: String,
    pub wireless: String,
}

/// Who the controller says it is. Each field is its own system manager command; one that
/// failed is left empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct About {
    pub common_name: String,
    /// From the common name (`control4_<model>_<mac>`), e.g. EA1.
    pub model: Option<String>,
    pub mac: Option<String>,
    pub uuid: String,
    pub service_tag: String,
    pub system_version: String,
    pub hostname: String,
    pub nameservers: Vec<String>,
    /// Whether this controller runs the project's Director.
    pub director_host: bool,
    /// The controller's clock and zone, as it reported them.
    pub date: String,
    pub time: String,
    pub timezone: String,
}

/// The text inside `<tag>…</tag>`, entities decoded.
pub fn section(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(unescape(&xml[start..end]))
}

/// Entities decoded, numeric ones too (`&#60;`). Text that isn't valid escaped XML (a bare `&`)
/// comes back as sent.
fn unescape(s: &str) -> String {
    quick_xml::escape::unescape(s).map_or_else(|_| s.to_string(), |t| t.into_owned())
}

pub fn parse_memory(text: &str) -> Memory {
    let kv: BTreeMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim(), v.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    let get = |k: &str| kv.get(k).copied().unwrap_or(0);
    let (total, free, buffers, cached, reclaim) = (get("MemTotal"), get("MemFree"), get("Buffers"), get("Cached"), get("SReclaimable"));
    let cache = buffers + cached + reclaim;
    Memory {
        total_kb: total,
        free_kb: free,
        available_kb: kv.get("MemAvailable").copied().unwrap_or((free + cache).min(total)),
        used_kb: total.saturating_sub(free + cache),
        buffers_kb: buffers,
        cached_kb: cached + reclaim,
        swap_total_kb: get("SwapTotal"),
        swap_free_kb: get("SwapFree"),
    }
}

pub fn parse_load(text: &str) -> Option<Load> {
    let mut t = text.split_whitespace();
    let (one, five, fifteen) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let (running, tasks) = t.next().and_then(|s| s.split_once('/')).map(|(r, n)| (r.parse().unwrap_or(0), n.parse().unwrap_or(0))).unwrap_or((0, 0));
    Some(Load { one, five, fifteen, running, tasks })
}

/// Rows of `PID <name…> <number>` under a header, keyed by pid: the name may hold spaces.
fn pid_name_value(text: &str) -> Vec<(u32, String, Option<f64>)> {
    text.lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            let pid: u32 = t.first()?.parse().ok()?;
            match t.last().and_then(|v| v.parse::<f64>().ok()) {
                Some(v) if t.len() >= 3 => Some((pid, t[1..t.len() - 1].join(" "), Some(v))),
                _ if t.len() >= 2 => Some((pid, t[1..].join(" "), None)),
                _ => None,
            }
        })
        .collect()
}

/// A `procpoll` answer: load, memory, and every process with its memory and CPU share.
pub fn parse_procpoll(xml: &str) -> ProcPoll {
    let cpu: BTreeMap<u32, f64> = section(xml, "cpu").map(|c| pid_name_value(&c).into_iter().map(|(p, _, v)| (p, v.unwrap_or(0.0))).collect()).unwrap_or_default();
    let processes = section(xml, "procs")
        .map(|p| {
            pid_name_value(&p)
                .into_iter()
                .map(|(pid, name, rss)| {
                    let rss_kb = rss.unwrap_or(0.0) as u64;
                    Process { pid, name, rss_kb, cpu: cpu.get(&pid).copied().unwrap_or(0.0), kernel: rss_kb == 0 }
                })
                .collect()
        })
        .unwrap_or_default();
    ProcPoll {
        load: section(xml, "load").as_deref().and_then(parse_load),
        memory: section(xml, "memory").map(|m| parse_memory(&m)).unwrap_or_default(),
        processes,
    }
}

/// `status`: `NAME STATE` rows.
pub fn parse_services(lines: &[String]) -> Vec<Service> {
    lines
        .iter()
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            let (name, state) = (t.next()?, t.next()?);
            (name != "NAME").then(|| Service { name: name.into(), enabled: state == "enabled", state: state.into() })
        })
        .collect()
}

/// A size as busybox prints it: KB, or with an m/g suffix.
fn kb(s: &str) -> Option<u64> {
    let s = s.trim();
    let (n, mul) = match s.chars().last()? {
        'm' | 'M' => (&s[..s.len() - 1], 1024.0),
        'g' | 'G' => (&s[..s.len() - 1], 1024.0 * 1024.0),
        _ => (s, 1.0),
    };
    n.parse::<f64>().ok().map(|v| (v * mul) as u64)
}

/// `df -k`. A long filesystem name puts the numbers on the next line.
pub fn parse_disks(text: &str) -> Vec<Disk> {
    let mut out = Vec::new();
    let mut pending: Option<String> = None;
    for line in text.lines().skip_while(|l| !l.starts_with("Filesystem")).skip(1) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let row: Vec<&str> = match (t.len(), pending.take()) {
            (1, _) => {
                pending = Some(t[0].to_string());
                continue;
            }
            (5, Some(fs)) => {
                let mut r = vec![fs];
                r.extend(t.iter().map(|s| s.to_string()));
                out.extend(disk(&r.iter().map(String::as_str).collect::<Vec<_>>()));
                continue;
            }
            (n, _) if n >= 6 => t,
            _ => continue,
        };
        out.extend(disk(&row));
    }
    out
}

fn disk(r: &[&str]) -> Option<Disk> {
    let filesystem = r[0].to_string();
    Some(Disk {
        network: filesystem.starts_with("//") || filesystem.contains(":/"),
        size_kb: r[1].parse().ok()?,
        used_kb: r[2].parse().ok()?,
        available_kb: r[3].parse().ok()?,
        mount: r[5..].join(" "),
        filesystem,
    })
}

/// busybox `ifconfig`: one block per interface, blank lines between.
pub fn parse_interfaces(text: &str) -> Vec<Interface> {
    let mut out: Vec<Interface> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            let mut i = Interface { name: line.split_whitespace().next().unwrap_or_default().to_string(), ..Default::default() };
            i.mac = after(line, "HWaddr ").map(str::to_string);
            i.loopback = line.contains("Local Loopback");
            out.push(i);
            continue;
        }
        let Some(i) = out.last_mut() else { continue };
        let l = line.trim();
        if l.starts_with("inet addr:") {
            i.ipv4 = after(l, "inet addr:").map(str::to_string);
            i.netmask = after(l, "Mask:").map(str::to_string);
        } else if l.starts_with("inet6 addr:") {
            i.ipv6.extend(after(l, "inet6 addr: ").map(str::to_string));
        } else if l.contains("MTU:") {
            let flags: Vec<&str> = l.split_whitespace().collect();
            i.up = flags.contains(&"UP");
            i.running = flags.contains(&"RUNNING");
            i.mtu = after(l, "MTU:").and_then(|v| v.parse().ok());
        } else if l.starts_with("RX packets") {
            i.rx_errors = after(l, "errors:").and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if l.starts_with("TX packets") {
            i.tx_errors = after(l, "errors:").and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if l.starts_with("RX bytes") {
            i.rx_bytes = after(l, "RX bytes:").and_then(|v| v.parse().ok()).unwrap_or(0);
            i.tx_bytes = after(l, "TX bytes:").and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    out
}

/// The word after `key` in `line`.
fn after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = &line[line.find(key)? + key.len()..];
    rest.split_whitespace().next().filter(|w| !w.is_empty())
}

/// `netstat -an` (TCP and UDP rows).
pub fn parse_sockets(text: &str) -> Vec<Socket> {
    text.lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() < 5 || !(t[0].starts_with("tcp") || t[0].starts_with("udp")) {
                return None;
            }
            let (la, lp) = endpoint(t[3])?;
            let (ra, rp) = endpoint(t[4]).unwrap_or((t[4].to_string(), 0));
            Some(Socket { proto: t[0].into(), local_address: la, local_port: lp, remote_address: ra, remote_port: rp, state: t.get(5).copied().unwrap_or_default().into() })
        })
        .collect()
}

fn endpoint(s: &str) -> Option<(String, u16)> {
    let (a, p) = s.rsplit_once(':')?;
    Some((a.to_string(), p.parse().unwrap_or(0)))
}

/// busybox `ps`: `PID USER VSZ STAT COMMAND`.
pub fn parse_ps(text: &str) -> Vec<PsRow> {
    text.lines()
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            let pid = t.next()?.parse().ok()?;
            let (user, vsz, state) = (t.next()?, t.next()?, t.next()?);
            Some(PsRow { pid, user: user.into(), vsz_kb: kb(vsz).unwrap_or(0), state: state.into(), command: t.collect::<Vec<_>>().join(" ") })
        })
        .collect()
}

/// `dpkg -l`: installed rows after the `+++-` rule.
pub fn parse_packages(text: &str) -> Vec<Package> {
    text.lines()
        .skip_while(|l| !l.starts_with("+++-"))
        .skip(1)
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            let status = t.next()?;
            if status.len() != 2 {
                return None;
            }
            let (name, version, arch) = (t.next()?, t.next()?, t.next()?);
            Some(Package { name: name.into(), version: version.into(), arch: arch.into(), description: t.collect::<Vec<_>>().join(" ") })
        })
        .collect()
}

pub fn parse_sysinfo(xml: &str) -> SysInfo {
    let s = |tag: &str| section(xml, tag).unwrap_or_default();
    SysInfo {
        uname: s("uname").trim().to_string(),
        disks: parse_disks(&s("diskfree")),
        memory: parse_memory(&s("memory")),
        interfaces: parse_interfaces(&s("ifconfig")),
        sockets: parse_sockets(&s("netstat")),
        hosts: s("hosts").lines().map(str::trim_end).filter(|l| !l.is_empty()).map(String::from).collect(),
        processes: parse_ps(&s("procs")),
        packages: parse_packages(&s("packages")),
        kernel: s("kernel"),
        wireless: s("wireless"),
    }
}

/// `key=value` lines (`net`, `net iface <name>`).
pub fn key_values(lines: &[String]) -> BTreeMap<String, String> {
    lines.iter().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect()
}

/// The model and MAC address in a common name like `control4_core3_000FFF123456`.
pub fn model_and_mac(common_name: &str) -> (Option<String>, Option<String>) {
    let parts: Vec<&str> = common_name.trim().split('_').collect();
    let Some((last, middle)) = parts.split_last() else { return (None, None) };
    let mac = (last.len() == 12 && last.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| last.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).to_uppercase()).collect::<Vec<_>>().join(":"));
    let model = match middle {
        [first, rest @ ..] if first.eq_ignore_ascii_case("control4") && !rest.is_empty() && mac.is_some() => Some(rest.join("_").to_uppercase()),
        _ => None,
    };
    (model, mac)
}

/// Lines of `log` whose destination is a file, deduplicated: what `tail` can follow.
pub fn log_files(loggers: &[crate::Logger]) -> Vec<String> {
    let mut files: Vec<String> = loggers.iter().map(|l| l.destination.clone()).filter(|d| d.starts_with('/') && !d.contains(char::is_whitespace)).collect();
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEM: &str = "MemTotal:        2000000 kB\nMemFree:          100000 kB\nBuffers:          150000 kB\nCached:           300000 kB\nSReclaimable:      50000 kB\nSwapTotal:       1000000 kB\nSwapFree:         900000 kB\n";

    #[test]
    fn memory_counts_cache_as_free() {
        let m = parse_memory(MEM);
        assert_eq!(m.total_kb, 2_000_000);
        assert_eq!(m.used_kb, 2_000_000 - 100_000 - 150_000 - 300_000 - 50_000);
        assert_eq!(m.available_kb, 600_000);
        assert_eq!(m.cached_kb, 350_000);
        assert_eq!((m.swap_total_kb, m.swap_free_kb), (1_000_000, 900_000));
    }

    #[test]
    fn procpoll_joins_memory_and_cpu_by_pid() {
        let xml = format!(
            "<procpoll>\n<load>1.50 1.25 0.75 2/300 999</load>\n<memory>{MEM}</memory>\n<procs>PID COMMAND           RSS\n    2 kthreadd            0\n  210 galcore daemon      0\n  400 director        250000\n  401 audio server      4096</procs>\n<cpu>  PID COMMAND            %CPU\n  400 director           7\n  401 audio server       2\n</cpu>\n</procpoll>"
        );
        let p = parse_procpoll(&xml);
        assert_eq!(p.load, Some(Load { one: 1.5, five: 1.25, fifteen: 0.75, running: 2, tasks: 300 }));
        assert_eq!(p.memory.total_kb, 2_000_000);
        assert_eq!(p.processes.len(), 4);
        let d = &p.processes[2];
        assert_eq!((d.pid, d.name.as_str(), d.rss_kb, d.cpu, d.kernel), (400, "director", 250_000, 7.0, false));
        assert_eq!(p.processes[1].name, "galcore daemon");
        assert!(p.processes[1].kernel);
        assert_eq!((p.processes[3].name.as_str(), p.processes[3].cpu), ("audio server", 2.0));
    }

    #[test]
    fn services_skip_the_header() {
        let s = parse_services(&["NAME           STATE".into(), "director       enabled".into(), "openvpn        disabled".into()]);
        assert_eq!(s, vec![
            Service { name: "director".into(), enabled: true, state: "enabled".into() },
            Service { name: "openvpn".into(), enabled: false, state: "disabled".into() },
        ]);
    }

    #[test]
    fn disks_handle_names_that_wrap() {
        let df = "Filesystem           1K-blocks      Used Available Use% Mounted on\n/dev/mmcblk0p1         6000000   3000000   2700000  52% /\ntmpfs                    65536     18000     47536  28% /var\n//Other-Controller-000FFF000001/media\n                       6000000   2000000   4000000  33% /mnt/internal/net/other_media\n";
        let d = parse_disks(df);
        assert_eq!(d.len(), 3);
        assert_eq!((d[0].mount.as_str(), d[0].used_kb, d[0].network), ("/", 3_000_000, false));
        assert_eq!(d[1].mount, "/var");
        assert_eq!((d[2].filesystem.as_str(), d[2].available_kb, d[2].network), ("//Other-Controller-000FFF000001/media", 4_000_000, true));
    }

    #[test]
    fn interfaces_read_addresses_flags_and_counters() {
        let text = "eth0      Link encap:Ethernet  HWaddr 00:0F:FF:00:00:01  \n          inet addr:10.1.2.3  Bcast:10.1.2.255  Mask:255.255.255.0\n          inet6 addr: fe80::20f:ffff:fe00:1/64 Scope:Link\n          UP BROADCAST RUNNING MULTICAST  MTU:1500  Metric:1\n          RX packets:10 errors:1 dropped:0 overruns:0 frame:0\n          TX packets:20 errors:2 dropped:0 overruns:0 carrier:0\n          RX bytes:4096 (4.0 KiB)  TX bytes:8192 (8.0 KiB)\n\nlo        Link encap:Local Loopback  \n          inet addr:127.0.0.1  Mask:255.0.0.0\n          UP LOOPBACK RUNNING  MTU:65536  Metric:1\n";
        let i = parse_interfaces(text);
        assert_eq!(i.len(), 2);
        assert_eq!(i[0].mac.as_deref(), Some("00:0F:FF:00:00:01"));
        assert_eq!((i[0].ipv4.as_deref(), i[0].netmask.as_deref()), (Some("10.1.2.3"), Some("255.255.255.0")));
        assert_eq!(i[0].ipv6, vec!["fe80::20f:ffff:fe00:1/64".to_string()]);
        assert!(i[0].up && i[0].running && !i[0].loopback);
        assert_eq!((i[0].mtu, i[0].rx_bytes, i[0].tx_bytes, i[0].rx_errors, i[0].tx_errors), (Some(1500), 4096, 8192, 1, 2));
        assert!(i[1].loopback);
    }

    #[test]
    fn sockets_split_address_and_port() {
        let s = parse_sockets("Proto Recv-Q Send-Q Local Address           Foreign Address         State\ntcp        0      0 0.0.0.0:5021            0.0.0.0:*               LISTEN\ntcp        0      0 10.1.2.3:40000          10.1.2.4:445            ESTABLISHED\nudp        0      0 0.0.0.0:1900            0.0.0.0:*\n");
        assert_eq!(s.len(), 3);
        assert_eq!((s[0].local_port, s[0].state.as_str(), s[0].remote_port), (5021, "LISTEN", 0));
        assert_eq!((s[1].remote_address.as_str(), s[1].remote_port), ("10.1.2.4", 445));
        assert_eq!((s[2].proto.as_str(), s[2].state.as_str()), ("udp", ""));
    }

    #[test]
    fn ps_and_packages() {
        let ps = parse_ps("PID USER       VSZ STAT COMMAND\n    2 root         0 SW   [kthreadd]\n  400 root      120m S    /usr/bin/example --flag\n");
        assert_eq!(ps[0].command, "[kthreadd]");
        assert_eq!((ps[1].vsz_kb, ps[1].command.as_str()), (120 * 1024, "/usr/bin/example --flag"));
        let pk = parse_packages("Desired=Unknown\n||/ Name   Version   Architecture Description\n+++-======-=========-============-===========\nii  busybox  1.27.1  i586  Busybox - base system utilities\nii  zlib     1.2.11  i586  Compression\n");
        assert_eq!(pk.len(), 2);
        assert_eq!((pk[0].name.as_str(), pk[0].version.as_str(), pk[0].description.as_str()), ("busybox", "1.27.1", "Busybox - base system utilities"));
    }

    #[test]
    fn sections_decode_entities() {
        assert_eq!(section("<sysinfo><procs>5 root 0 SW&lt; [k]</procs></sysinfo>", "procs").as_deref(), Some("5 root 0 SW< [k]"));
        assert_eq!(section("<a>x</a>", "b"), None);
        assert_eq!(section("<a>&#60;b&#x3e; &amp;amp;</a>", "a").as_deref(), Some("<b> &amp;"));
        assert_eq!(section("<a>a & b</a>", "a").as_deref(), Some("a & b"));
    }

    #[test]
    fn model_and_mac_from_common_name() {
        assert_eq!(model_and_mac("control4_core3_000FFF0A0B0C"), (Some("CORE3".into()), Some("00:0F:FF:0A:0B:0C".into())));
        assert_eq!(model_and_mac("something_else"), (None, None));
    }

    #[test]
    fn log_files_are_file_destinations_once() {
        let rows = crate::parse_loggers(&[
            "director  syslog   debug  set  file          /var/log/debug/director.log".into(),
            "director  program  info   set  rootAppender  localhost,director,uucp".into(),
            "other     syslog   debug  set  file          /var/log/debug/director.log".into(),
        ]);
        assert_eq!(log_files(&rows), vec!["/var/log/debug/director.log".to_string()]);
    }
}
