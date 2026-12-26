//! Which networks may be scanned: private ones (RFC 1918) of at most [`MAX_HOSTS`] addresses.

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;

/// The most addresses one subnet may hold (a /22).
pub const MAX_HOSTS: u32 = 1024;
const MIN_PREFIX: u8 = 22;

/// Whether every address of `net` is private and there aren't too many of them.
pub fn check(net: &Ipv4Net) -> Result<(), String> {
    if !(net.network().is_private() && net.broadcast().is_private()) {
        return Err(format!(
            "{net} isn't a private network; openComposer only scans 10.x, 172.16-31.x and 192.168.x"
        ));
    }
    if net.prefix_len() < MIN_PREFIX {
        return Err(format!(
            "{net} holds more than {MAX_HOSTS} addresses; scan a /{MIN_PREFIX} or smaller"
        ));
    }
    Ok(())
}

/// `192.168.1.0/24`, or a bare address for its /24.
pub fn parse(s: &str) -> Result<Ipv4Net, String> {
    let s = s.trim();
    let net = match s.parse::<Ipv4Net>() {
        Ok(n) => n.trunc(),
        Err(_) => {
            let ip: Ipv4Addr = s.parse().map_err(|_| format!("“{s}” isn't a subnet like 192.168.1.0/24"))?;
            Ipv4Net::new(ip, 24).map_err(|e| e.to_string())?.trunc()
        }
    };
    check(&net)?;
    Ok(net)
}

/// A network an interface sits on; one bigger than a /22 is narrowed to the /24 around the
/// interface's address (said in the second value).
pub fn narrow(ip: Ipv4Addr, prefix: u8) -> (Option<Ipv4Net>, Option<String>) {
    if !ip.is_private() || ip.is_loopback() {
        return (None, None);
    }
    let Ok(net) = Ipv4Net::new(ip, prefix.min(32)) else {
        return (None, None);
    };
    let net = net.trunc();
    if net.prefix_len() >= MIN_PREFIX {
        return (Some(net), None);
    }
    let small = Ipv4Net::new(ip, 24).map(|n| n.trunc()).ok();
    let note = small
        .map(|s| format!("{net} is large, so only {s} (around this computer's address) was scanned; give a subnet to scan another part"));
    (small, note)
}

/// This computer's private IPv4 networks.
pub fn local() -> (Vec<Ipv4Net>, Vec<String>) {
    let mut nets = Vec::new();
    let mut notes = Vec::new();
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v4) = &i.addr {
            let (net, note) = narrow(v4.ip, v4.prefixlen);
            if let Some(n) = net
                && !nets.contains(&n)
            {
                nets.push(n);
                notes.extend(note);
            }
        }
    }
    (nets, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_small_private_networks() {
        assert!(parse("192.168.1.0/24").is_ok());
        assert_eq!(parse("192.168.1.77").unwrap().to_string(), "192.168.1.0/24");
        assert_eq!(parse("10.1.2.3/23").unwrap().to_string(), "10.1.2.0/23");
        assert!(parse("8.8.8.0/24").is_err());
        assert!(parse("10.0.0.0/8").is_err());
        assert!(parse("172.32.0.0/24").is_err());
        assert!(parse("nonsense").is_err());
    }

    #[test]
    fn big_interfaces_narrow_to_a_24() {
        let (n, note) = narrow("10.20.30.40".parse().unwrap(), 16);
        assert_eq!(n.unwrap().to_string(), "10.20.30.0/24");
        assert!(note.is_some());
        let (n, note) = narrow("192.168.1.5".parse().unwrap(), 24);
        assert_eq!(n.unwrap().to_string(), "192.168.1.0/24");
        assert!(note.is_none());
        assert_eq!(narrow("100.101.1.1".parse().unwrap(), 24).0, None);
    }
}
