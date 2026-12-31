//! How well a driver fits an item, and what to search for. The search itself (the controller,
//! the library, Control4's database, the open registry) is the caller's: this only scores what
//! comes back, so the same rules apply whatever answered.

use crate::model::{Confidence, DriverPick, Item, Kind};

/// Letters and digits only, lowercase: `XBR-65X900H` and `xbr65x900h` are the same model.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What to search the driver sources for, best first: the model, then maker and kind.
pub fn queries(item: &Item) -> Vec<String> {
    let mut q = Vec::new();
    // Characters a search query would read as syntax.
    let clean = |s: &str| s.chars().map(|c| if "/\\:()[]{}^~*?\"!+&|".contains(c) { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if !item.model.trim().is_empty() {
        q.push(clean(&item.model));
    }
    let kind = kind_word(item.kind);
    if !item.manufacturer.is_empty() && !kind.is_empty() {
        q.push(clean(&format!("{} {kind}", item.manufacturer)));
    }
    if q.is_empty() {
        let words: Vec<&str> = item.description.split_whitespace().take(3).collect();
        if !words.is_empty() {
            q.push(clean(&words.join(" ")));
        }
    }
    q.dedup();
    q
}

/// The word a driver database knows the kind by.
fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Tv => "TV",
        Kind::Projector => "projector",
        Kind::Receiver => "receiver",
        Kind::Amplifier => "amplifier",
        Kind::Soundbar => "soundbar",
        Kind::Matrix => "matrix",
        Kind::VideoSource => "",
        Kind::AudioSource => "",
        Kind::Keypad => "keypad",
        Kind::Lighting => "dimmer",
        Kind::Thermostat => "thermostat",
        Kind::Camera => "camera",
        Kind::Doorbell => "door station",
        Kind::Lock => "lock",
        Kind::Touchscreen => "touch screen",
        Kind::Remote => "remote",
        Kind::Network => "",
        Kind::Power => "",
        Kind::Controller | Kind::Speaker | Kind::Passive | Kind::Other => "",
    }
}

/// A driver's score for an item, 0 to 1, and why, in words.
pub fn score(item: &Item, d: &DriverPick, proxies: &[String]) -> (f32, String) {
    let mut s = 0.0f32;
    let mut why: Vec<&str> = Vec::new();
    let model = norm(&item.model);
    let models: Vec<String> = d.model.split([',', ';', '/', '|']).map(norm).filter(|m| !m.is_empty()).collect();
    let hay = norm(&format!("{} {} {}", d.model, d.name, d.filename));
    if model.len() >= 3 && models.iter().any(|m| *m == model) {
        s += 0.6;
        why.push("the model is in its list");
    } else if model.len() >= 4 && hay.contains(&model) {
        s += 0.55;
        why.push("the model is in its name");
    } else if model.len() >= 5 && models.iter().any(|m| common_prefix(m, &model) >= 5) {
        s += 0.3;
        why.push("same model family");
    }
    let maker = norm(&item.manufacturer);
    let theirs = norm(&d.manufacturer);
    if !maker.is_empty() && !theirs.is_empty() && (theirs.contains(&maker) || maker.contains(&theirs)) {
        s += 0.25;
        why.push("same maker");
    }
    let about = norm(&format!("{} {} {}", d.name, d.filename, proxies.join(" ")));
    if item.kind.driver_words().iter().any(|w| about.contains(&norm(w))) {
        s += 0.15;
        why.push("the right kind of device");
    }
    (s.min(1.0), why.join(", "))
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// Score every candidate, keep the best five, and pick the best when it is a fair fit
/// (Medium or better). A Low best stays a candidate and the item is flagged.
pub fn choose(item: &mut Item, found: Vec<(DriverPick, Vec<String>)>) {
    let mut scored: Vec<DriverPick> = found
        .into_iter()
        .map(|(mut d, proxies)| {
            let (s, why) = score(item, &d, &proxies);
            d.score = s;
            d.reason = why;
            d
        })
        .filter(|d| d.score > 0.0)
        .collect();
    // Best first; at equal scores a file already here beats one that needs installing.
    scored.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.install_from.is_some().cmp(&b.install_from.is_some())));
    let mut seen = std::collections::HashSet::new();
    scored.retain(|d| seen.insert(d.filename.to_lowercase()));
    scored.truncate(5);
    let best = scored.first().map(|d| Confidence::of(d.score)).unwrap_or_default();
    item.confidence = best;
    item.driver = scored.first().filter(|_| best >= Confidence::Medium).cloned();
    item.candidates = scored;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tv() -> Item {
        Item { id: "i1".into(), manufacturer: "Sony".into(), model: "XBR-65X900H".into(), kind: Kind::Tv, quantity: 1, ..Default::default() }
    }

    fn pick(filename: &str, maker: &str, model: &str, name: &str) -> DriverPick {
        DriverPick { filename: filename.into(), manufacturer: maker.into(), model: model.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn the_listed_model_wins() {
        let mut i = tv();
        choose(&mut i, vec![
            (pick("tv_sony_generic.c4i", "Sony", "", "Sony TV"), vec!["tv".into()]),
            (pick("tv_sony_bravia.c4z", "Sony", "XBR-55X900H, XBR-65X900H", "Sony Bravia"), vec!["tv".into()]),
            (pick("receiver_denon.c4i", "Denon", "AVR-X3800H", "Denon AVR"), vec!["receiver".into()]),
        ]);
        assert_eq!(i.driver.as_ref().map(|d| d.filename.as_str()), Some("tv_sony_bravia.c4z"));
        assert_eq!(i.confidence, Confidence::High);
        assert_eq!(i.candidates.len(), 2, "the Denon scores nothing and is dropped");
    }

    #[test]
    fn maker_only_is_flagged_not_picked() {
        let mut i = Item { kind: Kind::Other, ..tv() };
        choose(&mut i, vec![(pick("sony_thing.c4z", "Sony", "ABC-1", "Sony gadget"), vec![])]);
        assert_eq!(i.confidence, Confidence::Low);
        assert!(i.driver.is_none());
        assert_eq!(i.candidates.len(), 1);
    }

    #[test]
    fn queries_skip_search_syntax() {
        let i = Item { model: "AN-310/24".into(), ..tv() };
        assert_eq!(queries(&i), ["AN-310 24", "Sony TV"]);
    }
}
