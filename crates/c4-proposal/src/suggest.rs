//! The connections a plan's equipment usually has, offered as suggestions the person ticks:
//! sources into the room's receiver (or straight into the TV), the receiver into the TV, a TV's
//! sound into its soundbar, sources in the rack into a matrix and the matrix out to each TV, and
//! an amplifier's outputs to the rooms that have speakers and nothing to drive them.
//!
//! What it is not: a wiring diagram. It names items, not ports; ports are picked when the plan
//! is loaded, from the drivers' own connections.

use crate::model::{Item, Kind, Link, Plan, Suggestion};
use crate::words;

fn live(i: &Item) -> bool {
    !i.skip
}

/// Every suggestion, none of them accepted.
pub fn suggest(plan: &Plan) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = Vec::new();
    let mut add = |kind: Link, from: &Item, to: &Item, reason: &str| {
        out.push(Suggestion {
            id: String::new(),
            kind,
            from: from.id.clone(),
            from_unit: 1,
            to: Some(to.id.clone()),
            to_unit: 1,
            room: None,
            output: None,
            label: format!("{} → {}", from.name, to.name),
            reason: reason.to_string(),
            accepted: false,
        });
    };
    let matrix = plan.rooms.iter().flat_map(|r| r.items.iter()).find(|i| live(i) && i.kind == Kind::Matrix);
    for room in &plan.rooms {
        let of = |k: &[Kind]| room.items.iter().filter(|i| live(i) && k.contains(&i.kind)).collect::<Vec<_>>();
        let displays = of(&[Kind::Tv, Kind::Projector]);
        let receivers = of(&[Kind::Receiver]);
        let soundbars = of(&[Kind::Soundbar]);
        let video = of(&[Kind::VideoSource]);
        let audio = of(&[Kind::AudioSource]);
        let amps = of(&[Kind::Amplifier]);
        let in_matrix_room = matrix.is_some_and(|m| room.items.iter().any(|i| i.id == m.id));
        if let Some(m) = matrix.filter(|_| in_matrix_room) {
            for s in &video {
                add(Link::Video, s, m, "Sources in the rack usually feed the matrix, which sends them to every TV.");
            }
        } else if let Some(rx) = receivers.first() {
            for s in &video {
                add(Link::Video, s, rx, "Sources usually go into the room's receiver over HDMI.");
            }
            for s in &audio {
                add(Link::Audio, s, rx, "A music streamer usually plays through the room's receiver.");
            }
            if let Some(d) = displays.first() {
                add(Link::Video, rx, d, "The receiver passes the picture on to the TV.");
            }
        } else if let Some(d) = displays.first() {
            for s in &video {
                add(Link::Video, s, d, "With no receiver here, the source goes straight into the TV.");
            }
        }
        if let (Some(d), Some(sb)) = (displays.first(), soundbars.first()) {
            if receivers.is_empty() {
                add(Link::Audio, d, sb, "The TV's sound usually goes to the soundbar over HDMI ARC.");
            }
        }
        if let Some(m) = matrix.filter(|_| !in_matrix_room && receivers.is_empty() && video.is_empty()) {
            if let Some(d) = displays.first() {
                add(Link::Video, m, d, "This TV has no source of its own, so it is fed from the matrix.");
            }
        }
        if let Some(a) = amps.first() {
            for s in &audio {
                add(Link::Audio, s, a, "A music streamer next to an amplifier usually feeds it.");
            }
        }
    }
    out.extend(zones(plan));
    for (n, s) in out.iter_mut().enumerate() {
        s.id = format!("c{}", n + 1);
    }
    out
}

/// Amplifier outputs to the rooms that have speakers but no receiver, amplifier or soundbar of
/// their own, in the order the proposal lists them, as many as the amplifiers have zones.
fn zones(plan: &Plan) -> Vec<Suggestion> {
    let mut outputs: Vec<(&Item, u32, u32)> = Vec::new();
    for a in plan.rooms.iter().flat_map(|r| r.items.iter()).filter(|i| live(i) && i.kind == Kind::Amplifier) {
        // Unknown zone counts: one per room that needs one, up to eight.
        let per = words::zones_in(&format!("{} {}", a.model, a.description)).unwrap_or(8);
        for unit in 1..=a.quantity.max(1) {
            for out in 1..=per {
                outputs.push((a, unit, out));
            }
        }
    }
    let needy = plan.rooms.iter().filter(|r| {
        let has = |k: &[Kind]| r.items.iter().any(|i| live(i) && k.contains(&i.kind));
        r.items.iter().any(|i| i.kind == Kind::Speaker) && !has(&[Kind::Receiver, Kind::Amplifier, Kind::Soundbar])
    });
    needy
        .zip(outputs)
        .map(|(room, (amp, unit, out))| Suggestion {
            id: String::new(),
            kind: Link::Zone,
            from: amp.id.clone(),
            from_unit: unit,
            to: None,
            to_unit: 1,
            room: Some(room.name.clone()),
            output: Some(out),
            label: format!("{}{} output {out} → {}", amp.name, if amp.quantity > 1 { format!(" {unit}") } else { String::new() }, room.name),
            reason: "This room has speakers and nothing in it to drive them.".into(),
            accepted: false,
        })
        .collect()
}
