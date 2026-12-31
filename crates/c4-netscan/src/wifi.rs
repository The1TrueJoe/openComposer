//! Nearby Wi-Fi as this computer hears it, read with what each OS offers without admin rights,
//! and where those networks sit against Zigbee's channels in the 2.4 GHz band.
//!
//! - macOS: `system_profiler SPAirPortDataType -json`. Names are hidden unless the app has
//!   Location access; channel, width and signal are always there.
//! - Windows: `netsh wlan show networks mode=bssid`. Windows 11 asks for Location to be on for
//!   apps; the parser keys on values, not the (translated) labels.
//! - Linux: NetworkManager's `nmcli`, else `iw dev <if> scan dump` (the last scan, no root).
//!
//! Read-only: nothing is joined, nothing is sent but the OS's own scan.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

/// Below this a network is too faint to matter to a Zigbee radio near this computer.
pub const FAINT_DBM: i32 = -85;
/// A network this strong still crowds a Zigbee channel just past its edge.
pub const STRONG_DBM: i32 = -60;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Network {
    /// `None` when the OS hides it.
    pub ssid: Option<String>,
    pub bssid: Option<String>,
    pub channel: u32,
    /// `2.4`, `5` or `6` (GHz).
    pub band: String,
    pub width_mhz: Option<u32>,
    /// dBm, measured or (from a percentage) estimated.
    pub signal_dbm: Option<i32>,
    /// The OS gave a percentage, and `signal_dbm` is estimated from it.
    pub signal_estimated: bool,
    /// This computer is joined to it.
    pub connected: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Scan {
    pub networks: Vec<Network>,
    /// What read them: `system_profiler`, `netsh`, `nmcli` or `iw`.
    pub source: String,
    pub notes: Vec<String>,
}

/// Scan with what this OS offers. Blocking: takes a few seconds.
pub fn scan() -> Result<Scan, String> {
    if cfg!(target_os = "macos") {
        let out = run("system_profiler", &["SPAirPortDataType", "-json"])?;
        let networks = parse_system_profiler(&out)?;
        let mut notes = vec![];
        if networks.iter().any(|n| n.ssid.is_none()) {
            notes.push("macOS hides network names from apps without Location access; channels and signal, which are what matter here, are shown.".into());
        }
        Ok(Scan { networks, source: "system_profiler".into(), notes })
    } else if cfg!(windows) {
        let out = run("netsh", &["wlan", "show", "networks", "mode=bssid"])?;
        let networks = parse_netsh(&out);
        if networks.is_empty() {
            let low = out.to_lowercase();
            if low.contains("location") {
                return Err("Windows lists Wi-Fi networks to apps only with Location on: Settings › Privacy & security › Location, then let desktop apps use it.".into());
            }
            if low.contains("wlansvc") || low.contains("no wireless interface") {
                return Err("This computer has no Wi-Fi adapter turned on (the WLAN service isn't running).".into());
            }
        }
        Ok(Scan { networks, source: "netsh".into(), notes: vec![] })
    } else {
        match run("nmcli", &["-t", "-f", "IN-USE,SSID,BSSID,CHAN,SIGNAL", "dev", "wifi", "list", "--rescan", "auto"]) {
            Ok(out) => Ok(Scan { networks: parse_nmcli(&out), source: "nmcli".into(), notes: vec![] }),
            Err(nm) => {
                let ifaces = wireless_ifaces();
                if ifaces.is_empty() {
                    return Err(format!("No Wi-Fi interface was found, and nmcli didn't answer ({nm})."));
                }
                let mut networks = vec![];
                let mut last = None;
                for i in &ifaces {
                    match run("iw", &["dev", i, "scan", "dump"]) {
                        Ok(out) => networks.extend(parse_iw(&out)),
                        Err(e) => last = Some(e),
                    }
                }
                if networks.is_empty() {
                    if let Some(e) = last {
                        return Err(format!("Neither nmcli ({nm}) nor iw ({e}) could list Wi-Fi networks. Install NetworkManager or iw."));
                    }
                }
                Ok(Scan {
                    networks,
                    source: "iw".into(),
                    notes: vec!["Read from the interface's last scan (iw scan dump); it may be a few minutes old.".into()],
                })
            }
        }
    }
}

/// Run a program, at most 30 s, and give its standard output.
fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up from the app.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("{program} didn't start: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > Duration::from_secs(30) => {
                let _ = child.kill();
                return Err(format!("{program} took longer than 30 seconds"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() && stdout.trim().is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{program} failed: {}", err.trim().lines().next().unwrap_or("no message")));
    }
    Ok(stdout)
}

fn wireless_ifaces() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir("/sys/class/net") else { return vec![] };
    let mut out: Vec<String> = dir
        .flatten()
        .filter(|e| e.path().join("wireless").exists() || e.path().join("phy80211").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn band_of(channel: u32) -> &'static str {
    if channel <= 14 { "2.4" } else { "5" }
}

/// The band and channel a centre frequency (MHz) is.
pub fn from_mhz(mhz: u32) -> Option<(u32, &'static str)> {
    match mhz {
        2484 => Some((14, "2.4")),
        2412..=2472 => Some(((mhz - 2407) / 5, "2.4")),
        5955..=7115 => Some(((mhz - 5950) / 5, "6")),
        5000..=5900 => Some(((mhz - 5000) / 5, "5")),
        _ => None,
    }
}

/// Windows and NetworkManager give 0-100; Windows' own mapping back to dBm.
fn percent_to_dbm(p: u32) -> i32 {
    (p.min(100) as i32) / 2 - 100
}

fn leading_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let end = s.char_indices().find(|(i, c)| !(c.is_ascii_digit() || (*i == 0 && *c == '-'))).map_or(s.len(), |(i, _)| i);
    s[..end].parse().ok()
}

/// macOS `system_profiler SPAirPortDataType -json`.
pub fn parse_system_profiler(json: &str) -> Result<Vec<Network>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("system_profiler's answer didn't read: {e}"))?;
    let mut out = vec![];
    let ifaces = v["SPAirPortDataType"].as_array().into_iter().flatten().filter_map(|x| x["spairport_airport_interfaces"].as_array()).flatten();
    for iface in ifaces {
        let current = iface.get("spairport_current_network_information");
        let current_name = current.and_then(|c| c["_name"].as_str());
        let entries = current
            .filter(|c| c.get("spairport_network_channel").is_some())
            .map(|c| (c, true))
            .into_iter()
            .chain(iface["spairport_airport_other_local_wireless_networks"].as_array().into_iter().flatten().map(|n| (n, false)));
        for (n, connected) in entries {
            let Some(chan) = n["spairport_network_channel"].as_str().map(str::to_string).or_else(|| n["spairport_network_channel"].as_u64().map(|c| c.to_string())) else {
                continue;
            };
            let Some(channel) = leading_int(&chan).and_then(|c| u32::try_from(c).ok()) else { continue };
            let band = if chan.contains("6GHz") {
                "6"
            } else if chan.contains("5GHz") {
                "5"
            } else if chan.contains("2GHz") {
                "2.4"
            } else {
                band_of(channel)
            };
            let width_mhz = chan
                .split(|c: char| !c.is_ascii_alphanumeric())
                .find_map(|w| w.strip_suffix("MHz").and_then(|n| n.parse().ok()));
            let signal_dbm = n["spairport_signal_noise"].as_str().and_then(leading_int).map(|d| d as i32);
            let name = n["_name"].as_str().or(if connected { current_name } else { None });
            let ssid = name.filter(|s| !s.is_empty() && *s != "<redacted>").map(str::to_string);
            out.push(Network { ssid, bssid: None, channel, band: band.into(), width_mhz, signal_dbm, signal_estimated: false, connected });
        }
    }
    Ok(out)
}

/// Windows `netsh wlan show networks mode=bssid`. Labels are translated, so this goes by shape:
/// `SSID n : name`, a BSSID line holding a MAC, then the first `NN%` is the signal and the first
/// bare number after it the channel (the load figures come later).
pub fn parse_netsh(text: &str) -> Vec<Network> {
    let mut out = vec![];
    let mut ssid: Option<String> = None;
    let mut cur: Option<Network> = None;
    let mut seen_signal = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if key.starts_with("BSSID") {
            keep(cur.take(), &mut out);
            cur = Some(Network { ssid: ssid.clone(), bssid: crate::neighbours::mac(value), ..Default::default() });
            seen_signal = false;
            continue;
        }
        if key.starts_with("SSID") {
            keep(cur.take(), &mut out);
            ssid = Some(value.to_string()).filter(|s| !s.is_empty());
            continue;
        }
        let Some(n) = cur.as_mut() else { continue };
        // Windows 11 says the band before the channel.
        if value.replace(' ', "").eq_ignore_ascii_case("6GHz") {
            n.band = "6".into();
        } else if !seen_signal {
            if let Some(p) = value.strip_suffix('%').and_then(|p| p.trim().parse::<u32>().ok()) {
                n.signal_dbm = Some(percent_to_dbm(p));
                n.signal_estimated = true;
                seen_signal = true;
            }
        } else if n.channel == 0 {
            if let Ok(c) = value.parse::<u32>() {
                if (1..=233).contains(&c) {
                    n.channel = c;
                    if n.band != "6" {
                        n.band = band_of(c).into();
                    }
                }
            }
        }
    }
    keep(cur.take(), &mut out);
    out
}

fn keep(n: Option<Network>, out: &mut Vec<Network>) {
    if let Some(n) = n.filter(|n| n.channel > 0) {
        out.push(n);
    }
}

/// `nmcli -t -f IN-USE,SSID,BSSID,CHAN,SIGNAL dev wifi list`: colon-separated, `\:` escaped.
pub fn parse_nmcli(text: &str) -> Vec<Network> {
    let mut out = vec![];
    for line in text.lines() {
        let mut fields = vec![String::new()];
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(n) = chars.next() {
                        fields.last_mut().unwrap().push(n);
                    }
                }
                ':' => fields.push(String::new()),
                c => fields.last_mut().unwrap().push(c),
            }
        }
        let [in_use, ssid, bssid, chan, signal] = <[String; 5]>::try_from(fields).unwrap_or_default();
        let Ok(channel) = chan.trim().parse::<u32>() else { continue };
        let pct = signal.trim().parse::<u32>().ok();
        out.push(Network {
            ssid: Some(ssid).filter(|s| !s.is_empty()),
            bssid: crate::neighbours::mac(&bssid),
            channel,
            band: band_of(channel).into(),
            width_mhz: None,
            signal_dbm: pct.map(percent_to_dbm),
            signal_estimated: pct.is_some(),
            connected: in_use.trim() == "*",
        });
    }
    out
}

/// `iw dev <if> scan dump`.
pub fn parse_iw(text: &str) -> Vec<Network> {
    fn done(cur: &mut Option<Network>, mhz: &mut Option<u32>, out: &mut Vec<Network>) {
        if let Some(mut n) = cur.take() {
            if let Some((c, band)) = mhz.take().and_then(from_mhz) {
                n.channel = c;
                n.band = band.into();
                out.push(n);
            }
        }
    }
    let mut out = vec![];
    let mut cur: Option<Network> = None;
    let mut mhz: Option<u32> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = line.strip_prefix("BSS ") {
            done(&mut cur, &mut mhz, &mut out);
            let mac = rest.split(['(', ' ']).next().unwrap_or("");
            cur = Some(Network { bssid: crate::neighbours::mac(mac), connected: rest.contains("associated"), ..Default::default() });
            continue;
        }
        let Some(n) = cur.as_mut() else { continue };
        if let Some(f) = t.strip_prefix("freq:") {
            mhz = f.trim().split('.').next().and_then(|f| f.trim().parse().ok());
        } else if let Some(s) = t.strip_prefix("signal:") {
            n.signal_dbm = s.trim().split([' ', '.']).next().and_then(|d| d.parse().ok());
        } else if let Some(s) = t.strip_prefix("SSID:") {
            n.ssid = Some(s.trim().to_string()).filter(|s| !s.is_empty());
        }
    }
    done(&mut cur, &mut mhz, &mut out);
    out
}

// ---- Wi-Fi against Zigbee ------------------------------------------------------------------

/// A Zigbee channel's centre (11-26), MHz.
pub fn zigbee_mhz(channel: u32) -> Option<u32> {
    (11..=26).contains(&channel).then(|| 2405 + 5 * (channel - 11))
}

/// A 2.4 GHz Wi-Fi channel's centre (1-14), MHz.
pub fn wifi_mhz(channel: u32) -> Option<u32> {
    match channel {
        1..=13 => Some(2407 + 5 * channel),
        14 => Some(2484),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// Inside the Wi-Fi channel.
    Overlaps,
    /// Just past its edge, where a strong network still spills over.
    NextTo,
}

/// The MHz a network fills, low and high edge. A 20 MHz network fills about 22 MHz around its
/// channel. A 40 MHz one adds the 20 MHz above its primary channel (primaries 1 to 4) or below
/// it (10 to 14); on 5 to 9 it may be either side and the OS doesn't say which, so both count.
pub fn span(wifi_channel: u32, width: Option<u32>) -> Option<(u32, u32)> {
    let w = wifi_mhz(wifi_channel)?;
    Some(match (width.unwrap_or(20) >= 40, wifi_channel) {
        (false, _) => (w - 11, w + 11),
        (true, 1..=4) => (w - 11, w + 31),
        (true, 10..) => (w - 31, w + 11),
        (true, _) => (w - 31, w + 31),
    })
}

/// How a Wi-Fi channel of `width` MHz sits against a Zigbee channel (2 MHz wide): inside the
/// span it fills, or within 3 MHz of its edge.
pub fn relation(wifi_channel: u32, width: Option<u32>, zigbee_channel: u32) -> Option<Relation> {
    let ((lo, hi), z) = (span(wifi_channel, width)?, zigbee_mhz(zigbee_channel)?);
    if (lo..=hi).contains(&z) {
        Some(Relation::Overlaps)
    } else if (lo - 3..=hi + 3).contains(&z) {
        Some(Relation::NextTo)
    } else {
        None
    }
}

/// A Zigbee channel the project or Director says a mesh is on.
#[derive(Clone, Debug, Serialize)]
pub struct ZigbeeChannel {
    pub channel: u32,
    /// The mesh's controller, as the project names it.
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub relation: Relation,
    pub wifi_channel: u32,
    pub zigbee_channel: u32,
    pub networks: usize,
    pub strongest_dbm: Option<i32>,
    /// One plain sentence.
    pub sentence: String,
}

/// 2.4 GHz networks loud enough to count, grouped by channel: (channel, widest, count, strongest).
fn groups(networks: &[Network]) -> Vec<(u32, Option<u32>, usize, Option<i32>)> {
    let mut by: std::collections::BTreeMap<u32, (Option<u32>, usize, Option<i32>)> = Default::default();
    for n in networks.iter().filter(|n| n.band == "2.4" && n.signal_dbm.is_none_or(|s| s >= FAINT_DBM)) {
        let e = by.entry(n.channel).or_default();
        e.0 = e.0.max(n.width_mhz);
        e.1 += 1;
        e.2 = match (e.2, n.signal_dbm) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    by.into_iter().map(|(c, (w, n, s))| (c, w, n, s)).collect()
}

fn counts(n: usize, strongest: Option<i32>) -> String {
    let nets = if n == 1 { "1 network".to_string() } else { format!("{n} networks") };
    match strongest {
        Some(s) if n == 1 => format!("{nets} at {s} dBm"),
        Some(s) => format!("{nets}, the strongest at {s} dBm"),
        None => nets,
    }
}

/// Where the Wi-Fi heard here meets the Zigbee channels in use, strongest first.
pub fn findings(networks: &[Network], zigbee: &[ZigbeeChannel]) -> Vec<Finding> {
    let mut out = vec![];
    for (wc, width, n, strongest) in groups(networks) {
        for z in zigbee {
            let Some(rel) = relation(wc, width, z.channel) else { continue };
            let wide = if width.unwrap_or(20) >= 40 { ", 40 MHz wide" } else { "" };
            let who = if z.name.is_empty() { String::new() } else { format!(" ({})", z.name) };
            let sentence = match rel {
                Relation::Overlaps => {
                    format!("Wi-Fi on channel {wc} overlaps Zigbee channel {}{who}: {}{wide}.", z.channel, counts(n, strongest))
                }
                Relation::NextTo if strongest.is_some_and(|s| s >= STRONG_DBM) => format!(
                    "Strong Wi-Fi on channel {wc} sits next to Zigbee channel {}{who} and can still crowd it: {}{wide}.",
                    z.channel,
                    counts(n, strongest)
                ),
                Relation::NextTo => continue,
            };
            out.push(Finding { relation: rel, wifi_channel: wc, zigbee_channel: z.channel, networks: n, strongest_dbm: strongest, sentence });
        }
    }
    out.sort_by_key(|f| (f.relation != Relation::Overlaps, std::cmp::Reverse(f.strongest_dbm.unwrap_or(-100))));
    out
}

/// Zigbee channels no Wi-Fi heard here overlaps, nor sits strongly next to.
pub fn clear_channels(networks: &[Network]) -> Vec<u32> {
    let g = groups(networks);
    (11..=26)
        .filter(|&z| {
            g.iter().all(|&(wc, width, _, strongest)| match relation(wc, width, z) {
                Some(Relation::Overlaps) => false,
                Some(Relation::NextTo) => !strongest.is_some_and(|s| s >= STRONG_DBM),
                None => true,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // This computer's own answer on macOS 26 (names hidden: no Location access), trimmed.
    const SYSTEM_PROFILER: &str = r#"{"SPAirPortDataType":[{"spairport_airport_interfaces":[{"_name":"en1",
      "spairport_current_network_information":{"spairport_network_channel":"153 (5GHz, 80MHz)","spairport_network_phymode":"802.11ax","spairport_signal_noise":"-60 dBm / -76 dBm"},
      "spairport_airport_other_local_wireless_networks":[
        {"_name":"<redacted>","spairport_network_channel":"6 (2GHz, 20MHz)","spairport_signal_noise":"-69 dBm / -81 dBm"},
        {"_name":"<redacted>","spairport_network_channel":"11 (2GHz, 20MHz)","spairport_signal_noise":"-45 dBm / -81 dBm"},
        {"_name":"<redacted>","spairport_network_channel":"1 (2GHz, 20MHz)","spairport_signal_noise":"-73 dBm / -81 dBm"},
        {"_name":"Upstairs","spairport_network_channel":"11 (2GHz, 40MHz)","spairport_signal_noise":"-61 dBm / -81 dBm"},
        {"_name":"<redacted>","spairport_network_channel":"37 (6GHz, 160MHz)","spairport_signal_noise":"-70 dBm / -92 dBm"}]},
      {"_name":"awdl0","spairport_current_network_information":{"spairport_network_type":"spairport_network_type_station"}}]}]}"#;

    #[test]
    fn reads_macos() {
        let n = parse_system_profiler(SYSTEM_PROFILER).unwrap();
        assert_eq!(n.len(), 6);
        assert_eq!((n[0].channel, n[0].band.as_str(), n[0].width_mhz, n[0].connected), (153, "5", Some(80), true));
        assert_eq!((n[2].channel, n[2].band.as_str(), n[2].signal_dbm, n[2].ssid.as_deref()), (11, "2.4", Some(-45), None));
        assert_eq!((n[4].ssid.as_deref(), n[4].width_mhz), (Some("Upstairs"), Some(40)));
        assert_eq!((n[5].channel, n[5].band.as_str()), (37, "6"));
        assert!(parse_system_profiler("not json").is_err());
    }

    const NETSH: &str = "
Interface name : Wi-Fi
There are 2 networks currently visible.

SSID 1 : Garage
    Network type            : Infrastructure
    Authentication          : WPA2-Personal
    Encryption              : CCMP
    BSSID 1                 : 74:83:c2:11:22:33
         Signal             : 90%
         Radio type         : 802.11ax
         Band               : 2.4 GHz
         Channel            : 11
         Bss Load:
             Connected Stations:        4
             Channel Utilization:       38 (14 %)
         Basic rates (Mbps) : 1 2 5.5 11
    BSSID 2                 : 74:83:c2:11:22:34
         Signal             : 40%
         Radio type         : 802.11ax
         Band               : 5 GHz
         Channel            : 36

SSID 2 :
    Network type            : Infrastructure
    BSSID 1                 : 9c:53:22:aa:bb:cc
         Signal             : 62%
         Radio type         : 802.11n
         Channel            : 6
";

    #[test]
    fn reads_windows() {
        let n = parse_netsh(NETSH);
        assert_eq!(n.len(), 3, "{n:?}");
        assert_eq!((n[0].ssid.as_deref(), n[0].channel, n[0].signal_dbm, n[0].bssid.as_deref()), (Some("Garage"), 11, Some(-55), Some("74:83:c2:11:22:33")));
        assert!(n[0].signal_estimated);
        assert_eq!((n[1].channel, n[1].band.as_str()), (36, "5"));
        assert_eq!((n[2].ssid.as_deref(), n[2].channel, n[2].signal_dbm), (None, 6, Some(-69)));
        // German labels read the same.
        let de = NETSH.replace("Signal", "Signalstärke").replace("Channel  ", "Kanal    ").replace("Band ", "Frequenzband ");
        assert_eq!(parse_netsh(&de).iter().map(|n| n.channel).collect::<Vec<_>>(), [11, 36, 6]);
    }

    #[test]
    fn reads_linux() {
        let n = parse_nmcli("*:Home\\:Net:AA\\:BB\\:CC\\:00\\:11\\:22:6:72\n :Neighbour:AA\\:BB\\:CC\\:00\\:11\\:23:44:30\n :::bad:\n");
        assert_eq!(n.len(), 2);
        assert_eq!((n[0].ssid.as_deref(), n[0].bssid.as_deref(), n[0].channel, n[0].signal_dbm, n[0].connected), (Some("Home:Net"), Some("aa:bb:cc:00:11:22"), 6, Some(-64), true));
        assert_eq!((n[1].band.as_str(), n[1].connected), ("5", false));

        let iw = "BSS 74:83:c2:11:22:33(on wlan0) -- associated
\tfreq: 2462.0
\tsignal: -48.00 dBm
\tSSID: Garage
BSS 74:83:c2:11:22:34(on wlan0)
\tfreq: 5180
\tsignal: -71.00 dBm
\tSSID:
BSS 74:83:c2:11:22:35(on wlan0)
\tfreq: 6115
\tsignal: -80.00 dBm
";
        let n = parse_iw(iw);
        assert_eq!(n.len(), 3);
        assert_eq!((n[0].channel, n[0].signal_dbm, n[0].connected, n[0].ssid.as_deref()), (11, Some(-48), true, Some("Garage")));
        assert_eq!((n[1].channel, n[1].band.as_str(), n[1].ssid.as_deref()), (36, "5", None));
        assert_eq!((n[2].channel, n[2].band.as_str()), (33, "6"));
    }

    #[test]
    fn channel_maths() {
        assert_eq!((wifi_mhz(1), wifi_mhz(14), wifi_mhz(15)), (Some(2412), Some(2484), None));
        assert_eq!((zigbee_mhz(11), zigbee_mhz(26), zigbee_mhz(10)), (Some(2405), Some(2480), None));
        // The usual picture: 11-14 under Wi-Fi 1, 15 between 1 and 6, 25 just past 11.
        assert_eq!(relation(1, None, 11), Some(Relation::Overlaps));
        assert_eq!(relation(1, None, 14), Some(Relation::Overlaps));
        assert_eq!(relation(6, None, 15), Some(Relation::NextTo));
        assert_eq!(relation(11, None, 24), Some(Relation::Overlaps));
        assert_eq!(relation(11, None, 25), Some(Relation::NextTo));
        assert_eq!(relation(11, None, 26), None);
        // 40 MHz on 11 bonds downward with 7; on 1 upward with 5; on 6 either way.
        assert_eq!(span(11, Some(40)), Some((2431, 2473)));
        assert_eq!(relation(11, Some(40), 20), Some(Relation::Overlaps));
        assert_eq!(relation(11, Some(40), 26), None);
        assert_eq!(relation(1, Some(40), 16), Some(Relation::Overlaps));
        assert_eq!(relation(6, Some(40), 12), Some(Relation::Overlaps));
        assert_eq!(relation(6, Some(40), 11), Some(Relation::NextTo));
        assert_eq!(relation(36, None, 15), None);
    }

    fn net(channel: u32, dbm: i32) -> Network {
        Network { channel, band: band_of(channel).into(), signal_dbm: Some(dbm), ..Default::default() }
    }

    #[test]
    fn says_where_wifi_meets_zigbee() {
        let nets = [net(11, -45), net(11, -70), net(6, -80), net(1, -90), net(36, -40)];
        let zb = [ZigbeeChannel { channel: 25, name: "Lanai EA-1".into() }, ZigbeeChannel { channel: 24, name: String::new() }, ZigbeeChannel { channel: 15, name: "Main".into() }];
        let f = findings(&nets, &zb);
        let s: Vec<&str> = f.iter().map(|f| f.sentence.as_str()).collect();
        assert_eq!(s, [
            "Wi-Fi on channel 11 overlaps Zigbee channel 24: 2 networks, the strongest at -45 dBm.",
            "Strong Wi-Fi on channel 11 sits next to Zigbee channel 25 (Lanai EA-1) and can still crowd it: 2 networks, the strongest at -45 dBm.",
        ]);
        // Channel 6 at -80 dBm is next to 15 but weak; channel 1 at -90 is too faint to count.
        assert_eq!(clear_channels(&nets), [11, 12, 13, 14, 15, 26]);
        assert_eq!(clear_channels(&[]).len(), 16);
    }
}
