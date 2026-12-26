//! What a host most likely is, from what was seen of it. Heuristics, in order: SDDP and the
//! Control4 MAC prefix, Control4's ports, mDNS service types, the MAC vendor, then well-known
//! ports.

use crate::Host;

/// Control4's IEEE prefix.
pub const CONTROL4_OUI: &str = "00:0f:ff";

/// The MAC's registered vendor, tidied.
pub fn vendor(mac: &str) -> Option<String> {
    let org = oui_data::lookup(mac)?.organization().trim();
    (!org.is_empty()).then(|| org.to_string())
}

const SERVICES: &[(&str, &str)] = &[
    ("_sonos._tcp", "Sonos speaker"),
    ("_googlecast._tcp", "Google Cast device"),
    ("_hue._tcp", "Philips Hue bridge"),
    ("_amzn-wplay._tcp", "Amazon Fire TV"),
    ("_androidtvremote2._tcp", "Android TV"),
    ("_home-assistant._tcp", "Home Assistant"),
    ("_esphomelib._tcp", "ESPHome device"),
    ("_spotify-connect._tcp", "Spotify Connect speaker"),
    ("_matter._tcp", "Matter device"),
    ("_hap._tcp", "HomeKit accessory"),
    ("_ipp._tcp", "Printer"),
    ("_printer._tcp", "Printer"),
    ("_companion-link._tcp", "Apple device"),
];

const VENDORS: &[(&str, &str)] = &[
    ("sonos", "Sonos speaker"),
    ("roku", "Roku"),
    ("signify", "Philips Hue bridge"),
    ("philips lighting", "Philips Hue bridge"),
    ("lutron", "Lutron device"),
    ("denon", "AV receiver"),
    ("marantz", "AV receiver"),
    ("sound united", "AV receiver"),
    ("onkyo", "AV receiver"),
    ("yamaha", "Yamaha device"),
    ("synology", "NAS"),
    ("qnap", "NAS"),
    ("ubiquiti", "Network equipment"),
    ("cisco", "Network equipment"),
    ("netgear", "Network equipment"),
    ("tp-link", "Network equipment"),
    ("araknis", "Network equipment"),
    ("espressif", "Wi-Fi gadget"),
    ("amazon", "Amazon device"),
    ("google", "Google device"),
    ("apple", "Apple device"),
    ("samsung", "Samsung device"),
    ("lg electronics", "LG device"),
    ("sony", "Sony device"),
];

const PORTS: &[(u16, &str)] = &[
    (1400, "Sonos speaker"),
    (8060, "Roku"),
    (8008, "Google Cast device"),
    (7000, "AirPlay device"),
];

/// A label for the host and whether it is likely Control4 gear.
pub fn kind(h: &Host) -> (Option<String>, bool) {
    let open = |p: u16| h.open_ports.contains(&p);
    let c4_mac = h.mac.as_deref().is_some_and(|m| m.to_ascii_lowercase().starts_with(CONTROL4_OUI));
    let c4_sddp = h.sddp.as_ref().is_some_and(|s| s.device_type.starts_with("c4:control4"));
    let director = open(5021) || open(5020);
    let control4 = c4_mac || c4_sddp || (director && open(5810));
    if control4 {
        let model = h.sddp.as_ref().map(|s| s.model.trim()).filter(|m| !m.is_empty());
        let what = if director || h.sddp.as_ref().is_some_and(|s| s.device_type.starts_with("c4:control4_")) {
            "controller"
        } else {
            "device"
        };
        return (
            Some(match model {
                Some(m) => format!("Control4 {what} ({m})"),
                None => format!("Control4 {what}"),
            }),
            true,
        );
    }
    if let Some(s) = &h.sddp {
        let name = [s.manufacturer.trim(), s.model.trim()]
            .iter()
            .filter(|x| !x.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        return (Some(if name.is_empty() { "SDDP device".into() } else { name }), false);
    }
    let has = |t: &str| h.services.iter().any(|s| s == t);
    if has("_airplay._tcp") || has("_raop._tcp") {
        let apple_tv = h.model.as_deref().is_some_and(|m| m.starts_with("AppleTV"));
        if apple_tv {
            return (Some("Apple TV".into()), false);
        }
    }
    if let Some((_, k)) = SERVICES.iter().find(|(t, _)| has(t)) {
        return (Some((*k).into()), false);
    }
    if has("_airplay._tcp") || has("_raop._tcp") {
        return (Some("AirPlay device".into()), false);
    }
    let v = h.vendor.as_deref().unwrap_or("").to_ascii_lowercase();
    if let Some((_, k)) = VENDORS.iter().find(|(n, _)| v.contains(n)) {
        return (Some((*k).into()), false);
    }
    if let Some((_, k)) = PORTS.iter().find(|(p, _)| open(*p)) {
        return (Some((*k).into()), false);
    }
    if has("_ssh._tcp") || has("_smb._tcp") {
        return (Some("Computer".into()), false);
    }
    (None, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sddp;

    fn h() -> Host {
        Host {
            ip: "192.168.1.2".parse().unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn control4_by_mac_sddp_or_ports() {
        let mut a = h();
        a.mac = Some("00:0F:FF:91:63:CB".into());
        a.open_ports = vec![5021];
        assert_eq!(kind(&a), (Some("Control4 controller".into()), true));
        let mut b = h();
        b.sddp = Some(Sddp {
            device_type: "c4:control4_ea1".into(),
            model: "EA-1".into(),
            ..Default::default()
        });
        assert_eq!(kind(&b), (Some("Control4 controller (EA-1)".into()), true));
        let mut c = h();
        c.open_ports = vec![443, 5020, 5021, 5810];
        assert!(kind(&c).1);
        let mut d = h();
        d.open_ports = vec![5021];
        assert!(!kind(&d).1, "one Director port alone could be anything");
    }

    #[test]
    fn third_party_sddp_names_itself() {
        let mut a = h();
        a.sddp = Some(Sddp {
            device_type: "c4:av_gen:sony".into(),
            manufacturer: "Sony".into(),
            model: "STR-DN840".into(),
            ..Default::default()
        });
        assert_eq!(kind(&a), (Some("Sony STR-DN840".into()), false));
    }

    #[test]
    fn av_and_iot_by_service_vendor_and_port() {
        let mut a = h();
        a.services = vec!["_airplay._tcp".into()];
        a.model = Some("AppleTV11,1".into());
        assert_eq!(kind(&a).0.as_deref(), Some("Apple TV"));
        let mut b = h();
        b.services = vec!["_airplay._tcp".into(), "_sonos._tcp".into()];
        assert_eq!(kind(&b).0.as_deref(), Some("Sonos speaker"));
        let mut c = h();
        c.vendor = Some("Roku, Inc".into());
        assert_eq!(kind(&c).0.as_deref(), Some("Roku"));
        let mut d = h();
        d.open_ports = vec![8060];
        assert_eq!(kind(&d).0.as_deref(), Some("Roku"));
        assert_eq!(kind(&h()), (None, false));
    }

    #[test]
    fn control4_prefix_has_a_vendor() {
        assert!(vendor("00:0f:ff:91:63:cb").is_some_and(|v| v.to_ascii_lowercase().contains("control4")));
    }
}
