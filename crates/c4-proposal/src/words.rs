//! Reading one item's words: how many, how many buttons, who makes it, the model number and
//! what kind of device it is. Plain string rules, each tested on the phrasing proposals use.

use crate::model::Kind;

/// Makers proposals name, as written (lowercase) and as shown. Longest first is applied at
/// match time, so "bowers & wilkins" wins over a shorter name inside it.
const MAKERS: &[(&str, &str)] = &[
    ("control4", "Control4"),
    ("control 4", "Control4"),
    ("snap one", "Snap One"),
    ("triad", "Triad"),
    ("episode", "Episode"),
    ("binary", "Binary"),
    ("araknis", "Araknis"),
    ("wattbox", "WattBox"),
    ("pakedge", "Pakedge"),
    ("luma", "Luma"),
    ("strong", "Strong"),
    ("sony", "Sony"),
    ("samsung", "Samsung"),
    ("lg", "LG"),
    ("apple", "Apple"),
    ("roku", "Roku"),
    ("nvidia", "NVIDIA"),
    ("amazon", "Amazon"),
    ("google", "Google"),
    ("denon", "Denon"),
    ("marantz", "Marantz"),
    ("yamaha", "Yamaha"),
    ("onkyo", "Onkyo"),
    ("pioneer", "Pioneer"),
    ("integra", "Integra"),
    ("anthem", "Anthem"),
    ("arcam", "Arcam"),
    ("nad", "NAD"),
    ("mcintosh", "McIntosh"),
    ("sonos", "Sonos"),
    ("bluesound", "Bluesound"),
    ("bose", "Bose"),
    ("klipsch", "Klipsch"),
    ("polk", "Polk"),
    ("kef", "KEF"),
    ("bowers & wilkins", "Bowers & Wilkins"),
    ("b&w", "Bowers & Wilkins"),
    ("sonance", "Sonance"),
    ("origin acoustics", "Origin Acoustics"),
    ("panasonic", "Panasonic"),
    ("sharp", "Sharp"),
    ("vizio", "Vizio"),
    ("tcl", "TCL"),
    ("hisense", "Hisense"),
    ("epson", "Epson"),
    ("jvc", "JVC"),
    ("benq", "BenQ"),
    ("optoma", "Optoma"),
    ("kaleidescape", "Kaleidescape"),
    ("directv", "DIRECTV"),
    ("dish", "DISH"),
    ("xfinity", "Xfinity"),
    ("tivo", "TiVo"),
    ("lutron", "Lutron"),
    ("leviton", "Leviton"),
    ("legrand", "Legrand"),
    ("honeywell", "Honeywell"),
    ("resideo", "Resideo"),
    ("ecobee", "ecobee"),
    ("aprilaire", "Aprilaire"),
    ("yale", "Yale"),
    ("schlage", "Schlage"),
    ("kwikset", "Kwikset"),
    ("ring", "Ring"),
    ("doorbird", "DoorBird"),
    ("axis", "Axis"),
    ("ubiquiti", "Ubiquiti"),
    ("netgear", "Netgear"),
    ("ruckus", "Ruckus"),
    ("middle atlantic", "Middle Atlantic"),
    ("panamax", "Panamax"),
    ("surgex", "SurgeX"),
    ("apc", "APC"),
    ("atlona", "Atlona"),
    ("just add power", "Just Add Power"),
    ("key digital", "Key Digital"),
    ("philips hue", "Philips Hue"),
    ("philips", "Philips"),
    ("nest", "Nest"),
    ("chief", "Chief"),
    ("sanus", "Sanus"),
];

/// Model number prefixes that name their maker.
const MODEL_PREFIXES: &[(&str, &str)] = &[("c4-", "Control4"), ("wb-", "WattBox"), ("an-", "Araknis"), ("lum-", "Luma")];

/// `text` lowercased contains `word` with no letter or digit either side.
pub fn has_word(text: &str, word: &str) -> bool {
    find_word(text, word).is_some()
}

fn find_word(text: &str, word: &str) -> Option<usize> {
    if word.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if edge(before) && edge(after) {
            return Some(at);
        }
        from = at + word.len();
    }
    None
}

/// The maker named in `text`, as shown, with where its name starts and ends.
pub fn maker_in(text: &str) -> Option<(&'static str, usize, usize)> {
    let lower = text.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; match only when it didn't.
    if lower.len() != text.len() {
        return None;
    }
    let mut makers: Vec<&(&str, &str)> = MAKERS.iter().collect();
    makers.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    makers
        .into_iter()
        .filter_map(|(w, shown)| find_word(&lower, w).map(|at| (*shown, at, at + w.len())))
        .min_by_key(|(_, at, _)| *at)
}

/// The maker a model number's prefix names (`C4-KD120` is Control4's).
pub fn maker_of_model(model: &str) -> Option<&'static str> {
    let m = model.to_ascii_lowercase();
    MODEL_PREFIXES.iter().find(|(p, _)| m.starts_with(p)).map(|(_, shown)| *shown)
}

/// A maker as shown, when `name` is one we know under another spelling.
pub fn known_maker(name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase();
    MAKERS.iter().find(|(w, _)| *w == n).map(|(_, shown)| *shown)
}

/// Whether a word looks like a model number: letters and digits, often with dashes, and not a
/// size or a spec (`65in`, `8-zone`, `4K`).
pub fn is_model(tok: &str) -> bool {
    let t = trim_punct(tok);
    if t.len() < 3 || t.len() > 32 {
        return false;
    }
    if !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '.' | '_')) {
        return false;
    }
    if !t.chars().any(|c| c.is_ascii_digit()) || !t.chars().any(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    const UNITS: &[&str] = &[
        "in", "inch", "ft", "m", "mm", "cm", "w", "k", "p", "hz", "zone", "zones", "ch", "channel", "button", "buttons", "btn", "gb",
        "tb", "mb", "v", "a", "awg", "port", "ports", "gang", "way", "st", "nd", "rd", "th", "pc", "pcs", "pk", "pack", "pair", "yr", "year",
    ];
    let num_end = lower.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(lower.len());
    if num_end > 0 && UNITS.contains(&lower[num_end..].trim_start_matches('-')) {
        return false;
    }
    if lower.starts_with('x') && lower[1..].chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    !lower.starts_with("qty")
}

fn trim_punct(t: &str) -> &str {
    t.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']' | '"' | '\'' | '*'))
}

/// The model number in `text`, preferring the first one after `after` (the maker's name).
pub fn model_in(text: &str, after: usize) -> Option<String> {
    let mut first: Option<String> = None;
    let mut pos = 0;
    for tok in text.split_whitespace() {
        let at = text[pos..].find(tok).map(|i| pos + i).unwrap_or(pos);
        pos = at + tok.len();
        // "Control4" has a digit but is the maker.
        if is_model(tok) && known_maker(trim_punct(tok)).is_none() {
            let t = trim_punct(tok).to_string();
            if at >= after {
                return Some(t);
            }
            first.get_or_insert(t);
        }
    }
    first
}

/// A quantity written before or after an item (`2x`, `(2)`, `Qty 2`, `x2`), and the text without it.
pub fn take_quantity(text: &str) -> (Option<u32>, String) {
    let t = text.trim();
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.is_empty() {
        return (None, String::new());
    }
    let num = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=999).contains(n));
    let rest = |n: usize| words[n..].join(" ");
    let w0 = words[0].to_ascii_lowercase();
    // "Qty 2", "Qty: 2", "Qty:2"
    if let Some(after) = w0.strip_prefix("qty") {
        let after = after.trim_start_matches(['.', ':']);
        if let Some(n) = num(after) {
            return (Some(n), rest(1));
        }
        if let Some(n) = words.get(1).and_then(|w| num(w.trim_end_matches(':'))) {
            return (Some(n), rest(2));
        }
    }
    // "(2)", "2x", "2×", "2 x", "2 -", "2 Sony …"
    let inner = w0.trim_start_matches('(').trim_end_matches(')');
    if w0.starts_with('(') && w0.ends_with(')') {
        if let Some(n) = num(inner) {
            return (Some(n), rest(1));
        }
    }
    for suffix in ["x", "×", "pcs", "pc", "ea"] {
        if let Some(n) = w0.strip_suffix(suffix).and_then(num) {
            return (Some(n), rest(1));
        }
    }
    if let Some(n) = num(&w0) {
        match words.get(1).map(|w| w.to_ascii_lowercase()) {
            Some(w) if ["x", "×", "-", "–", "ea", "pcs"].contains(&w.as_str()) => return (Some(n), rest(2)),
            // A count, then a word that starts with a capital: "2 Sony TVs".
            Some(_) if words[1].chars().next().is_some_and(|c| c.is_uppercase()) => return (Some(n), rest(1)),
            _ => {}
        }
    }
    // "… x2", "… (x2)", "… (2)", "… Qty 2"
    let last = words[words.len() - 1].to_ascii_lowercase();
    let last_inner = last.trim_start_matches('(').trim_end_matches(')');
    if words.len() > 1 {
        if let Some(n) = last_inner.strip_prefix('x').or_else(|| last_inner.strip_prefix('×')).and_then(num) {
            return (Some(n), words[..words.len() - 1].join(" "));
        }
        if last.starts_with('(') && last.ends_with(')') {
            if let Some(n) = num(last_inner) {
                return (Some(n), words[..words.len() - 1].join(" "));
            }
        }
        if words.len() > 2 && words[words.len() - 2].eq_ignore_ascii_case("qty") {
            if let Some(n) = num(&last) {
                return (Some(n), words[..words.len() - 2].join(" "));
            }
        }
    }
    (None, t.to_string())
}

/// A quantity column's value: `2`, `2.00`, `2 ea`.
pub fn quantity_cell(text: &str) -> Option<u32> {
    let first = text.split_whitespace().next()?;
    let n: f64 = first.replace(',', "").parse().ok()?;
    (n >= 1.0 && n <= 999.0 && n.fract() == 0.0).then_some(n as u32)
}

/// A keypad's button count: `6-button`, `6 Button`, `(6 btn)`.
pub fn buttons_in(text: &str) -> Option<u32> {
    let lower = text.to_lowercase().replace(['-', '(', ')'], " ");
    let words: Vec<&str> = lower.split_whitespace().collect();
    words.windows(2).find_map(|w| {
        let unit = w[1].trim_end_matches(['s', ',', '.']);
        (unit == "button" || unit == "btn").then(|| w[0].parse::<u32>().ok()).flatten().filter(|n| (1..=16).contains(n))
    })
}

/// An amplifier's zones, when the description says: `8-zone`, `16-channel` (two per zone).
pub fn zones_in(text: &str) -> Option<u32> {
    let lower = text.to_lowercase().replace('-', " ");
    let words: Vec<&str> = lower.split_whitespace().collect();
    words.windows(2).find_map(|w| {
        let n = w[0].parse::<u32>().ok().filter(|n| (1..=64).contains(n))?;
        let unit = w[1].trim_end_matches(['s', ',', '.']);
        match unit {
            "zone" => Some(n),
            "channel" | "ch" => Some((n / 2).max(1)),
            _ => None,
        }
    })
}

/// What kind of device the words describe. Earlier rules win: an "Apple TV" is a source, not a TV.
pub fn kind_of(maker: &str, model: &str, description: &str) -> Kind {
    let h = format!("{} {} {}", maker, model, description).to_lowercase();
    let any = |ws: &[&str]| ws.iter().any(|w| has_word(&h, w));
    let maker_l = maker.to_lowercase();
    let model_l = model.to_lowercase();
    if any(&["keypad", "keypads"]) {
        return Kind::Keypad;
    }
    if any(&["touch screen", "touchscreen", "touch panel", "touch screens"]) {
        return Kind::Touchscreen;
    }
    if any(&["doorbell", "door station", "intercom", "door bell", "video doorbell"]) {
        return Kind::Doorbell;
    }
    if any(&["thermostat", "thermostats"]) {
        return Kind::Thermostat;
    }
    if any(&["remote", "remotes", "remote control"]) && !any(&["remote access", "remote management", "remote power"]) {
        return Kind::Remote;
    }
    if any(&["camera", "cameras", "nvr"]) {
        return Kind::Camera;
    }
    if any(&["lock", "locks", "deadbolt"]) {
        return Kind::Lock;
    }
    let network = any(&["router", "access point", "wap", "gigabit", "firewall", "wifi", "wi fi", "wi-fi", "mesh", "poe", "ethernet", "managed switch", "network switch", "port switch"]);
    if !network && (any(&["dimmer", "dimmers", "light switch", "lighting", "paddle", "fan control", "fan speed"]) || (any(&["switch", "switches"]) && ["lutron", "leviton", "legrand", "control4"].contains(&maker_l.as_str()))) {
        return Kind::Lighting;
    }
    if network {
        return Kind::Network;
    }
    if any(&["power conditioner", "ups", "pdu", "surge", "power manager", "battery backup"]) || maker_l == "wattbox" {
        return Kind::Power;
    }
    let controller_model = ["core1", "core 1", "core3", "core 3", "core5", "core 5", "ea-1", "ea-3", "ea-5", "ca-1", "ca-10", "hc-250", "hc-800"];
    if any(&["controller", "home controller", "automation controller"]) || controller_model.iter().any(|m| model_l.starts_with(m) || h.contains(m)) {
        return Kind::Controller;
    }
    if any(&["soundbar", "sound bar"]) {
        return Kind::Soundbar;
    }
    if any(&["amplifier", "amp", "amps", "zone amp", "power amp"]) {
        return Kind::Amplifier;
    }
    // A satellite or cable "receiver" is a source.
    if any(&["receiver", "avr", "av receiver"]) && !any(&["satellite", "genie", "cable", "directv", "dish", "xfinity", "hopper", "tivo"]) {
        return Kind::Receiver;
    }
    if any(&["extender", "balun", "hdbaset"]) {
        return Kind::Passive;
    }
    if any(&["matrix", "switcher", "hdmi distribution", "video distribution"]) {
        return Kind::Matrix;
    }
    if any(&["audio streamer", "music streamer", "turntable", "tuner", "heos", "bluesound", "music server", "streaming amplifier"]) || maker_l == "sonos" && !any(&["speaker", "speakers", "subwoofer"]) {
        return Kind::AudioSource;
    }
    if any(&[
        "apple tv", "roku", "shield", "fire tv", "firestick", "chromecast", "streaming", "streamer", "media player", "cable box", "satellite",
        "dvr", "blu-ray", "blu ray", "bluray", "dvd", "kaleidescape", "tivo", "xbox", "playstation", "game console", "receiver box", "genie",
    ]) {
        return Kind::VideoSource;
    }
    if any(&["projector", "projectors"]) {
        return Kind::Projector;
    }
    if any(&["mount", "mounts", "bracket", "projection screen", "cable", "cables", "wire", "wiring", "rack", "shelf", "labor", "labour", "installation", "install", "programming", "wall plate", "keystone", "connector", "connectors", "misc", "miscellaneous", "design fee", "warranty", "back box", "backbox", "enclosure", "conduit", "batteries", "trim ring", "service"]) {
        return Kind::Passive;
    }
    if any(&["tv", "tvs", "television", "display", "oled", "qled", "flat panel", "monitor"]) {
        return Kind::Tv;
    }
    if any(&["subwoofer", "speaker", "speakers", "in-ceiling", "in ceiling", "in-wall", "in wall", "landscape", "outdoor speaker", "sub"]) {
        return Kind::Speaker;
    }
    Kind::Other
}

/// The device name to use: short, as a person would call it in the room.
pub fn default_name(maker: &str, model: &str, description: &str, kind: Kind, buttons: Option<u32>) -> String {
    match kind {
        Kind::Keypad => match buttons {
            Some(n) => format!("{n}-button keypad"),
            None => "Keypad".into(),
        },
        Kind::VideoSource | Kind::AudioSource | Kind::Other | Kind::Lighting | Kind::Network | Kind::Power => {
            let words: Vec<&str> = description.split_whitespace().take(4).collect();
            if !words.is_empty() {
                words.join(" ")
            } else {
                [maker, model].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
            }
        }
        _ if !maker.is_empty() => format!("{maker} {}", kind.label()),
        _ => kind.label().to_string(),
    }
}

/// A line that adds up rather than lists: totals, tax, deposits.
pub fn is_total(text: &str) -> bool {
    let l = text.trim().to_lowercase();
    ["total", "subtotal", "sub-total", "sub total", "tax", "sales tax", "shipping", "freight", "deposit", "balance", "grand total", "discount", "payment", "amount due"]
        .iter()
        .any(|w| l == *w || l.starts_with(&format!("{w} ")) || l.starts_with(&format!("{w}:")))
}

/// Labels of a proposal's front matter, never rooms: `Date:`, `Prepared for:`.
pub fn is_label(text: &str) -> bool {
    let l = text.trim().trim_end_matches(':').to_lowercase();
    [
        "date", "phone", "email", "e-mail", "fax", "prepared for", "prepared by", "customer", "client", "address", "quote", "quote #",
        "quote number", "proposal", "proposal #", "project", "project name", "job", "invoice", "page", "valid", "valid until", "expires",
        "terms", "notes", "note", "contact", "sales rep", "rep", "salesperson", "company", "attn", "attention", "ship to", "bill to", "po",
        "p.o.", "reference", "ref", "website", "web", "mobile", "cell", "tel", "revision", "version", "scope", "summary", "name", "signature",
        "approved", "accepted",
    ]
    .contains(&l.as_str())
        || is_total(&l)
}

/// Words that make a short line a room heading.
const ROOM_WORDS: &[&str] = &[
    "room", "bedroom", "bed", "kitchen", "living", "family", "theater", "theatre", "office", "garage", "patio", "porch", "den", "basement",
    "bath", "bathroom", "master", "primary", "guest", "dining", "great", "media", "gym", "pool", "deck", "rack", "equipment", "closet", "hall",
    "hallway", "entry", "foyer", "loft", "bonus", "kids", "nursery", "study", "library", "bar", "lounge", "outdoor", "outdoors", "yard",
    "exterior", "whole", "house", "system", "wine", "laundry", "mudroom", "attic", "suite", "game", "playroom", "sunroom", "lanai",
    "courtyard", "infrastructure", "network", "upstairs", "downstairs", "stairs", "terrace", "balcony", "cabana", "barn", "shop", "studio",
    // Outside and entries: "Front Door", "Driveway", "Back Yard".
    "door", "front", "back", "rear", "driveway", "entrance", "gate", "landscape", "walkway",
];

/// The room a heading line names, if it is one: short, no prices, and either ending in a colon,
/// in capitals, or using a room word.
pub fn room_heading(text: &str) -> Option<String> {
    let mut t = text.trim();
    // "1. Living Room", "A) Theater"
    if let Some((head, rest)) = t.split_once([' ']) {
        let h = head.trim_end_matches(['.', ')']);
        if (head.ends_with('.') || head.ends_with(')')) && h.len() <= 2 && h.chars().all(|c| c.is_ascii_alphanumeric()) {
            t = rest.trim();
        }
    }
    let colon = t.ends_with(':');
    let t = t.trim_end_matches(':').trim();
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.is_empty() || words.len() > 6 || t.len() > 40 || t.contains('$') || t.contains('@') || is_label(t) {
        return None;
    }
    if t.chars().filter(|c| c.is_ascii_digit()).count() > 2 || words.iter().any(|w| is_model(w)) {
        return None;
    }
    let letters: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    let caps = letters.len() > 2 && letters.iter().all(|c| c.is_uppercase());
    let lower = t.to_lowercase();
    let roomy = ROOM_WORDS.iter().any(|w| has_word(&lower, w));
    (colon || caps || roomy).then(|| if caps { title_case(t) } else { t.to_string() })
}

fn title_case(t: &str) -> String {
    t.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Prices and part of a line that only repeat the money: `$1,299.00`.
pub fn without_prices(text: &str) -> String {
    text.split_whitespace().filter(|w| !w.starts_with('$') && !w.starts_with("USD")).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities() {
        assert_eq!(take_quantity("2x Sony XBR-65X900H"), (Some(2), "Sony XBR-65X900H".into()));
        assert_eq!(take_quantity("(3) Triad In-Ceiling Speakers"), (Some(3), "Triad In-Ceiling Speakers".into()));
        assert_eq!(take_quantity("Qty 4 Control4 dimmers"), (Some(4), "Control4 dimmers".into()));
        assert_eq!(take_quantity("Apple TV 4K x2"), (Some(2), "Apple TV 4K".into()));
        assert_eq!(take_quantity("2 Sony TVs"), (Some(2), "Sony TVs".into()));
        assert_eq!(take_quantity("65\" Sony TV"), (None, "65\" Sony TV".into()));
        assert_eq!(take_quantity("4K streamer"), (None, "4K streamer".into()));
        assert_eq!(quantity_cell("2.00"), Some(2));
        assert_eq!(quantity_cell("$12.50"), None);
    }

    #[test]
    fn models_and_makers() {
        assert!(is_model("XBR-65X900H"));
        assert!(is_model("C4-KD120"));
        assert!(!is_model("65in"));
        assert!(!is_model("8-Zone"));
        assert!(!is_model("4K"));
        assert!(!is_model("HDMI"));
        assert_eq!(model_in("Sony Bravia XR-77A80L OLED", 0).as_deref(), Some("XR-77A80L"));
        assert_eq!(maker_in("Denon AVR-X3800H receiver").map(|m| m.0), Some("Denon"));
        assert_eq!(maker_in("pair of B&W 705 speakers").map(|m| m.0), Some("Bowers & Wilkins"));
        assert_eq!(maker_in("Strongbox"), None);
        assert_eq!(maker_of_model("C4-KD120"), Some("Control4"));
    }

    #[test]
    fn buttons_and_zones() {
        assert_eq!(buttons_in("Configurable Keypad, 6-Button"), Some(6));
        assert_eq!(buttons_in("keypad (2 btn)"), Some(2));
        assert_eq!(zones_in("Triad 8-Zone amplifier"), Some(8));
        assert_eq!(zones_in("16-channel amp"), Some(8));
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("Apple", "A2843", "Apple TV 4K"), Kind::VideoSource);
        assert_eq!(kind_of("Sony", "XBR-65X900H", "65 inch 4K TV"), Kind::Tv);
        assert_eq!(kind_of("Control4", "C4-KD120", "Configurable Keypad"), Kind::Keypad);
        assert_eq!(kind_of("Triad", "TS-PAMP8-100", "8-zone amplifier"), Kind::Amplifier);
        assert_eq!(kind_of("Triad", "", "In-Ceiling Speakers"), Kind::Speaker);
        assert_eq!(kind_of("Araknis", "AN-310-SW-16", "16-port gigabit switch"), Kind::Network);
        assert_eq!(kind_of("Lutron", "", "Paddle dimmer"), Kind::Lighting);
        assert_eq!(kind_of("", "", "HDMI cable 2m"), Kind::Passive);
        assert_eq!(kind_of("Denon", "AVR-X3800H", "AV receiver"), Kind::Receiver);
    }

    #[test]
    fn headings() {
        assert_eq!(room_heading("Living Room").as_deref(), Some("Living Room"));
        assert_eq!(room_heading("PRIMARY SUITE:").as_deref(), Some("Primary Suite"));
        assert_eq!(room_heading("2. Theater").as_deref(), Some("Theater"));
        assert_eq!(room_heading("Front Door").as_deref(), Some("Front Door"));
        assert_eq!(room_heading("Video doorbell"), None);
        assert_eq!(room_heading("Date:"), None);
        assert_eq!(room_heading("Sony XBR-65X900H"), None);
        assert_eq!(room_heading("Subtotal"), None);
        assert_eq!(room_heading("Thank you for the opportunity to quote this project"), None);
    }
}
