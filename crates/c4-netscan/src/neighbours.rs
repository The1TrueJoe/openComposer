//! The computer's ARP/neighbour table, read the way each OS allows without root: Linux's
//! `/proc/net/arp`, `arp -an` on macOS and the BSDs, `arp -a` on Windows.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

pub fn read() -> std::io::Result<BTreeMap<Ipv4Addr, String>> {
    let text = if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/net/arp")?
    } else {
        let flag = if cfg!(windows) { "-a" } else { "-an" };
        let out = std::process::Command::new("arp").arg(flag).output()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    Ok(parse(&text))
}

/// Address → MAC (`aa:bb:cc:dd:ee:ff`) for every complete unicast entry. Pure, for tests.
pub fn parse(text: &str) -> BTreeMap<Ipv4Addr, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(ip) = words
            .iter()
            .find_map(|w| w.trim_matches(|c| c == '(' || c == ')').parse::<Ipv4Addr>().ok())
        else {
            continue;
        };
        let Some(mac) = words.iter().find_map(|w| mac(w)) else { continue };
        out.insert(ip, mac);
    }
    out
}

/// A MAC token, normalised; `None` for anything else, broadcast, all-zero or multicast.
pub fn mac(w: &str) -> Option<String> {
    let parts: Vec<&str> = w.split([':', '-']).collect();
    if parts.len() != 6
        || !parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return None;
    }
    let bytes: Vec<u8> = parts.iter().filter_map(|p| u8::from_str_radix(p, 16).ok()).collect();
    if bytes.iter().all(|b| *b == 0) || bytes.iter().all(|b| *b == 0xff) || bytes[0] & 1 == 1 {
        return None;
    }
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_os_format() {
        let mac_os = "? (192.168.1.1) at 0:11:22:33:44:55 on en0 ifscope [ethernet]\n\
                      ? (192.168.1.172) at 0:f:ff:91:63:cb on en0 ifscope [ethernet]\n\
                      ? (192.168.1.9) at (incomplete) on en0 ifscope [ethernet]\n\
                      ? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]";
        let t = parse(mac_os);
        assert_eq!(t.len(), 2);
        assert_eq!(t[&"192.168.1.172".parse::<Ipv4Addr>().unwrap()], "00:0f:ff:91:63:cb");
        let linux = "IP address       HW type     Flags       HW address            Mask     Device\n\
                     192.168.1.50     0x1         0x2         00:0f:ff:91:63:cb     *        eth0\n\
                     192.168.1.60     0x1         0x0         00:00:00:00:00:00     *        eth0";
        assert_eq!(parse(linux).len(), 1);
        let windows = "Interface: 192.168.1.20 --- 0x5\n  Internet Address      Physical Address      Type\n  \
                       192.168.1.172         00-0f-ff-91-63-cb     dynamic\n  192.168.1.255         ff-ff-ff-ff-ff-ff     static";
        let w = parse(windows);
        assert_eq!(w.len(), 1);
        assert_eq!(w.values().next().unwrap(), "00:0f:ff:91:63:cb");
    }
}
