//! The whole-house media grid: every room against every source it could watch or listen to,
//! and for each pair whether it plays there, and if not, what stops it. Read-only.
//!
//! Paths come from the project's connections by the rules of the UI's room source walk
//! (`roomSources` in ui/src/lib/control.ts): from a room's end-points back along AV connections,
//! through switches and receivers, to the devices that make the picture or sound. When the
//! controller's web API answers, its own menus (one read for every room) confirm or contradict
//! each cell. What it is not: a writer, or a check of what is playing now.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use c4_project::catalog::Catalog;
use c4_project::{ItemKind, Project};
use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::state::{App, AppResult};

/// The controller's menus are a nicety: a grid from the project alone beats waiting.
const LIVE_WAIT: Duration = Duration::from_secs(10);

// The classes of lib/control.ts, so the grid and the room's own source list agree, plus apps
// on a player's App input (RF_MINI_APP), which the controller offers in Watch.
static VIDEO_CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new("HDMI|VIDEO|COMPONENT|COMPOSITE|DVI|HDBASET|SDI|RF_MINI_APP").unwrap());
static MEDIA_CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("STEREO|DIGITAL|COAX|OPTICAL|SPDIF|AUDIO|HDMI|VIDEO|COMPONENT|COMPOSITE|DVI|HDBASET|SDI").unwrap());
static NOT_MEDIA: LazyLock<Regex> = LazyLock::new(|| Regex::new("_SELECTION|_VOLUME|IR_|RS_?232|CONTROL|TEMPERATURE|SECURITY").unwrap());
/// Proxies that pass a picture or sound on rather than make it: walked through, not offered.
/// A controller carries the digital audio stream and its on-screen picture; the controller
/// never offers itself as a source (seen on a real 3.3 house).
static PASS_THROUGH: LazyLock<Regex> = LazyLock::new(|| Regex::new("^(avswitch|receiver|amplifier|tv|projector|display|audio_?matrix|controller)").unwrap());
static VIDEO_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)video").unwrap());

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Menu {
    Watch,
    Listen,
}

impl Menu {
    const BOTH: [Menu; 2] = [Menu::Watch, Menu::Listen];
    fn label(self) -> &'static str {
        match self {
            Menu::Watch => "Watch",
            Menu::Listen => "Listen",
        }
    }
    fn list(self) -> &'static str {
        match self {
            Menu::Watch => "OrderedWatchList",
            Menu::Listen => "OrderedListenList",
        }
    }
    fn media(self) -> &'static Regex {
        match self {
            Menu::Watch => &*VIDEO_CLASS,
            Menu::Listen => &*MEDIA_CLASS,
        }
    }
    fn signal(self) -> &'static str {
        match self {
            Menu::Watch => "picture",
            Menu::Listen => "sound",
        }
    }
    fn kind(self) -> &'static str {
        match self {
            Menu::Watch => "video",
            Menu::Listen => "audio",
        }
    }
    /// Director's connection type for outputs of this kind (5 video, 6 audio).
    fn conn_type(self) -> u32 {
        match self {
            Menu::Watch => 5,
            Menu::Listen => 6,
        }
    }
}

/// One made AV connection: `from` (provider) feeds `input` on `to` (consumer).
struct Edge {
    from: u32,
    to: u32,
    input: String,
    classes: Vec<String>,
}

impl Edge {
    fn carries(&self, menu: Menu) -> bool {
        self.classes.iter().any(|k| menu.media().is_match(k) && !NOT_MEDIA.is_match(k))
    }
}

struct Graph<'a> {
    p: &'a Project,
    edges: Vec<Edge>,
    inputs: HashMap<u32, Vec<usize>>,
    outputs: HashMap<u32, Vec<usize>>,
}

/// How a room reaches a source: the hops from the source to the room's end-point.
#[derive(Clone)]
struct Reach {
    hops: Vec<String>,
}

impl<'a> Graph<'a> {
    fn new(p: &'a Project) -> Self {
        let mut g = Graph { p, edges: Vec::new(), inputs: HashMap::new(), outputs: HashMap::new() };
        for b in &p.bindings {
            if b.classes.iter().all(|k| NOT_MEDIA.is_match(k)) {
                continue;
            }
            let i = g.edges.len();
            g.edges.push(Edge { from: b.provider_device, to: b.consumer_device, input: b.consumer_name.clone(), classes: b.classes.clone() });
            g.inputs.entry(b.consumer_device).or_default().push(i);
            g.outputs.entry(b.provider_device).or_default().push(i);
        }
        g
    }

    fn proxies(&self, id: u32) -> Vec<u32> {
        self.p.item(id).map(|i| i.children.iter().copied().filter(|c| self.p.item(*c).is_some_and(|c| c.kind == ItemKind::Proxy)).collect()).unwrap_or_default()
    }

    fn parent(&self, id: u32) -> Option<u32> {
        self.p.item(id).filter(|i| i.kind == ItemKind::Proxy).and_then(|i| i.parent)
    }

    /// The device a proxy belongs to; anything else is its own.
    fn boxed(&self, id: u32) -> u32 {
        self.parent(id).unwrap_or(id)
    }

    /// A device and its proxies are one box: its connections may be declared on either.
    fn kin(&self, id: u32) -> Vec<u32> {
        let mut k = vec![id];
        k.extend(self.parent(id));
        k.extend(self.proxies(id));
        k
    }

    fn edges_of<'b>(&'b self, map: &'b HashMap<u32, Vec<usize>>, id: u32) -> impl Iterator<Item = &'b Edge> + 'b {
        self.kin(id).into_iter().flat_map(move |k| map.get(&k).into_iter().flatten().map(move |i| &self.edges[*i]))
    }

    fn pass_through(&self, id: u32) -> bool {
        let d = self.p.item(id).and_then(|i| i.driver.as_deref()).unwrap_or("").to_lowercase();
        PASS_THROUGH.is_match(d.trim_end_matches(".c4i").trim_end_matches(".c4z"))
    }

    /// What to pick for a device that is a source: its first proxy that makes media.
    fn selectable(&self, id: u32) -> Option<u32> {
        let it = self.p.item(id)?;
        if it.kind == ItemKind::Room {
            return None;
        }
        let kids = self.proxies(id);
        if it.kind == ItemKind::Device && !kids.is_empty() {
            return kids.into_iter().find(|k| !self.pass_through(*k));
        }
        (!self.pass_through(id)).then_some(id)
    }

    /// A room's end-points for a menu: the devices bound to its VIDEO_SELECTION (Watch) or
    /// AUDIO_SELECTION (Listen) connections. `video_audio`: the Video's Audio End-Points instead.
    fn ends(&self, room: u32, menu: Menu, video_audio: bool) -> Vec<u32> {
        let class = match (menu, video_audio) {
            (Menu::Watch, false) => "VIDEO_SELECTION",
            _ => "AUDIO_SELECTION",
        };
        let mut out = Vec::new();
        for b in self.p.bindings.iter().filter(|b| b.consumer_device == room && b.classes.iter().any(|c| c == class)) {
            let by_name = VIDEO_NAME.is_match(&b.consumer_name);
            let wanted = match (menu, video_audio) {
                (Menu::Watch, false) => true,
                (_, true) => by_name,
                (Menu::Listen, false) => !by_name,
            };
            if wanted && !out.contains(&b.provider_device) {
                out.push(b.provider_device);
            }
        }
        out
    }

    /// Every source the end-points can play, by the id a room selects, with its path.
    fn walk(&self, ends: &[u32], menu: Menu) -> BTreeMap<u32, Reach> {
        let mut found: BTreeMap<u32, Reach> = BTreeMap::new();
        let mut seen: HashSet<u32> = ends.iter().flat_map(|e| [*e, self.boxed(*e)]).collect();
        let mut hops_of: HashMap<u32, Vec<String>> = HashMap::new();
        let mut queue: VecDeque<(u32, Vec<String>)> = VecDeque::new();
        for e in ends {
            // The end-point's own source (a receiver's tuner) plays on it.
            if let Some(pick) = self.selectable(self.boxed(*e)) {
                found.entry(pick).or_insert(Reach { hops: vec![format!("{} (the room's end-point)", self.p.name_of(*e))] });
            }
            hops_of.insert(*e, Vec::new());
            queue.push_back((*e, Vec::new()));
        }
        while let Some((at, hops)) = queue.pop_front() {
            for e in self.edges_of(&self.inputs, at) {
                if seen.contains(&e.from) || !e.carries(menu) {
                    continue;
                }
                seen.insert(e.from);
                let mut h = vec![format!("{} ({})", self.p.name_of(e.to), e.input)];
                h.extend(hops.iter().cloned());
                if let Some(pick) = self.selectable(e.from) {
                    found.entry(pick).or_insert(Reach { hops: h.clone() });
                }
                hops_of.insert(e.from, h.clone());
                queue.push_back((e.from, h));
            }
        }
        // ponytail: media services (My Music, radio) consume the digital audio stream rather than
        // feed it, so a walk upstream never meets them; count them where that stream arrives.
        // Matches projects seen on 3.3; a service bound some other way is still missed.
        if menu == Menu::Listen {
            let reached: Vec<u32> = seen.iter().copied().collect();
            for n in reached {
                let hops = hops_of.get(&n).cloned().unwrap_or_default();
                for e in self.edges_of(&self.outputs, n) {
                    if seen.contains(&e.to) || !e.classes.iter().any(|c| c == "DIGITAL_AUDIO_CLIENT") {
                        continue;
                    }
                    if let Some(pick) = self.selectable(e.to) {
                        let mut h = vec![format!("{} (digital audio)", self.p.name_of(e.from))];
                        h.extend(hops.iter().cloned());
                        found.entry(pick).or_insert(Reach { hops: h });
                    }
                }
            }
        }
        found
    }

    /// Where a source's signal goes when it reaches no room: the last devices along its outputs.
    fn stops(&self, source: u32, menu: Menu) -> Vec<u32> {
        let start = self.boxed(source);
        let mut seen: HashSet<u32> = self.kin(start).into_iter().collect();
        let mut queue = VecDeque::from([start]);
        let mut stops = Vec::new();
        while let Some(at) = queue.pop_front() {
            let mut onward = false;
            for e in self.edges_of(&self.outputs, at) {
                if !e.carries(menu) {
                    continue;
                }
                onward = true;
                let next = self.boxed(e.to);
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
            if !onward && at != start && !stops.contains(&at) {
                stops.push(at);
            }
        }
        stops
    }

    fn connected(&self, source: u32, menu: Menu) -> bool {
        self.edges_of(&self.outputs, self.boxed(source)).any(|e| e.carries(menu))
    }
}

/// The controller's own Watch and Listen menus, per room, as boxes (devices).
pub type LiveMenus = BTreeMap<u32, BTreeMap<Menu, BTreeSet<u32>>>;

fn names(p: &Project, ids: &[u32], most: usize) -> String {
    let mut n: Vec<String> = Vec::new();
    for i in ids {
        let name = p.name_of(*i);
        if !n.contains(&name) {
            n.push(name);
        }
    }
    let more = n.len().saturating_sub(most);
    n.truncate(most);
    let mut s = match n.len() {
        0 => String::new(),
        1 => n[0].clone(),
        _ => format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1]),
    };
    if more > 0 {
        s = format!("{s} and {more} more");
    }
    s
}

/// The grid for `p`. `cat`: driver definitions, to find sources whose outputs are connected to
/// nothing (None leaves those out). `live`: the controller's menus, when it answered.
pub fn grid(p: &Project, cat: Option<&Catalog>, live: Option<&LiveMenus>) -> Value {
    let g = Graph::new(p);
    let mut rooms: Vec<u32> = p.items.values().filter(|i| i.kind == ItemKind::Room).map(|i| i.id).collect();
    rooms.sort_by_key(|r| (p.path(*r).to_lowercase(), *r));

    let mut out = serde_json::Map::new();
    for menu in Menu::BOTH {
        // Per room: its end-points and what they reach.
        let reach: BTreeMap<u32, (Vec<u32>, BTreeMap<u32, Reach>)> = rooms
            .iter()
            .map(|r| {
                let ends = g.ends(*r, menu, false);
                let found = g.walk(&ends, menu);
                (*r, (ends, found))
            })
            .collect();
        // Sound for a picture plays where the room's Video's Audio End-Point says, when it has one.
        let sound: BTreeMap<u32, (Vec<u32>, BTreeMap<u32, Reach>)> = if menu == Menu::Watch {
            rooms
                .iter()
                .filter_map(|r| {
                    let ends = g.ends(*r, Menu::Watch, true);
                    let video: BTreeSet<u32> = reach[r].0.iter().map(|e| g.boxed(*e)).collect();
                    // The display's own speakers need no path of their own.
                    if ends.is_empty() || ends.iter().all(|e| video.contains(&g.boxed(*e))) {
                        return None;
                    }
                    let found = g.walk(&ends, Menu::Listen);
                    Some((*r, (ends, found)))
                })
                .collect()
        } else {
            BTreeMap::new()
        };

        // Columns: whatever any room reaches, whatever the controller offers, and sources whose
        // outputs of this kind are connected to nothing.
        let mut sources: BTreeSet<u32> = reach.values().flat_map(|(_, f)| f.keys().copied()).collect();
        if let Some(live) = live {
            for menus in live.values() {
                for b in menus.get(&menu).into_iter().flatten() {
                    if let Some(pick) = g.selectable(*b) {
                        sources.insert(pick);
                    }
                }
            }
        }
        let mut orphans: BTreeSet<u32> = BTreeSet::new();
        if let Some(cat) = cat {
            for (id, info) in &cat.devices {
                let has_out = info.connections.iter().any(|c| !c.consumer && c.conn_type == menu.conn_type());
                if !has_out || g.connected(*id, menu) {
                    continue;
                }
                if let Some(pick) = g.selectable(g.boxed(*id)) {
                    if !sources.iter().any(|s| g.boxed(*s) == g.boxed(pick)) {
                        orphans.insert(pick);
                    }
                }
            }
        }
        sources.extend(orphans.iter().copied());
        let mut sources: Vec<u32> = sources.into_iter().collect();
        sources.sort_by_key(|s| (p.room_of(*s).map(|r| p.path(r.id).to_lowercase()).unwrap_or_default(), p.name_of(*s).to_lowercase(), *s));

        let plays_in = |s: u32| -> Vec<u32> { rooms.iter().copied().filter(|r| reach[r].1.contains_key(&s)).collect() };
        // A source the controller offers somewhere is connected, by bindings its driver makes at run time if not by the project's.
        let offered_anywhere: BTreeSet<u32> = live.map(|l| l.values().flat_map(|m| m.get(&menu).into_iter().flatten().copied()).collect()).unwrap_or_default();
        let connected = |s: u32| g.connected(s, menu) || offered_anywhere.contains(&g.boxed(s));
        let mut plays_count: HashMap<u32, usize> = HashMap::new();
        let room_name = |r: u32| p.name_of(r);
        let (mut n_plays, mut n_hidden, mut n_gaps) = (0usize, 0usize, 0usize);

        let mut rows = Vec::new();
        for r in &rooms {
            let (ends, found) = &reach[r];
            let lists = p.rooms.get(r);
            let hidden_in = |s: u32| -> bool {
                let entries = lists.and_then(|l| l.lists.get(menu.list()));
                let entries = entries.map(Vec::as_slice).unwrap_or(&[]);
                match entries.iter().find(|e| e.device == s) {
                    Some(e) => e.hidden,
                    None => entries.iter().any(|e| g.boxed(e.device) == g.boxed(s) && e.hidden),
                }
            };
            let live_here = live.and_then(|l| l.get(r)).and_then(|m| m.get(&menu));
            let mut cells = Vec::new();
            let mut playing = 0usize;
            for s in &sources {
                let s = *s;
                let name = p.name_of(s);
                let offered = live_here.map(|set| set.contains(&g.boxed(s)));
                let same_room = p.room_of(s).map(|x| x.id) == Some(*r);
                let path = found.get(&s).map(|x| {
                    let mut parts = vec![name.clone()];
                    parts.extend(x.hops.iter().cloned());
                    parts.join(" › ")
                });
                let (status, mut reason) = match (path.as_deref(), offered) {
                    // A rack room with no end-points keeps sources, it doesn't play them: no gap.
                    (_, _) if ends.is_empty() => (
                        "none",
                        format!(
                            "{} has no {} end-point: connect the room's {} to its {}.",
                            room_name(*r),
                            menu.kind(),
                            if menu == Menu::Watch { "Video End-Point" } else { "Audio End-Point" },
                            if menu == Menu::Watch { "display" } else { "receiver or amplifier" }
                        ),
                    ),
                    (Some(path), Some(false)) if !hidden_in(s) => (
                        "controller_missing",
                        format!("openComposer finds a path ({path}), but the controller doesn't offer it in {}. Refresh navigators, or check the source's driver.", room_name(*r)),
                    ),
                    (Some(path), Some(true)) => ("plays", format!("Plays here: {path}.")),
                    (Some(path), _) if hidden_in(s) => (
                        "hidden",
                        format!("Has a path ({path}), but {} hides it from its {} menu.", room_name(*r), menu.label()),
                    ),
                    (Some(path), _) => ("plays", format!("Plays here: {path}.")),
                    (None, Some(true)) => (
                        "plays",
                        "The controller offers it here, though openComposer finds no path in the project (a driver may make it at run time).".to_string(),
                    ),
                    (None, _) => {
                        let why = if !connected(s) {
                            format!("{name}'s {} outputs aren't connected to anything.", menu.kind())
                        } else {
                            let stops = g.stops(s, menu);
                            let mut w = format!("No path to {}: {name}'s {}", names(p, ends, 3), menu.signal());
                            w.push_str(&if stops.is_empty() { " goes nowhere that leads here.".to_string() } else { format!(" goes as far as {}.", names(p, &stops, 3)) });
                            let elsewhere = plays_in(s);
                            if !elsewhere.is_empty() {
                                w.push_str(&format!(" It plays in {}.", names(p, &elsewhere, 4)));
                            }
                            w
                        };
                        (if same_room { "no_path" } else { "none" }, why)
                    }
                };
                // A picture whose sound has no way to the room's Video's Audio End-Point.
                let mut silent = false;
                if status == "plays" && found.contains_key(&s) {
                    if let Some((aends, afound)) = sound.get(r) {
                        if !afound.contains_key(&s) {
                            silent = true;
                            reason.push_str(&format!(" No sound path to {} (the room's Video's Audio End-Point).", names(p, aends, 2)));
                        }
                    }
                }
                match status {
                    "plays" => {
                        n_plays += 1;
                        playing += 1;
                        *plays_count.entry(s).or_default() += 1;
                    }
                    "hidden" => n_hidden += 1,
                    "no_path" | "controller_missing" => n_gaps += 1,
                    _ => {}
                }
                let mut c = json!({ "source": s, "status": status, "reason": reason });
                if silent {
                    c["silent"] = json!(true);
                }
                cells.push(c);
            }
            let it = p.item(*r);
            let floor: Vec<String> = p.ancestors(*r).iter().map(|a| a.name.clone()).collect();
            let note = if ends.is_empty() {
                Some(format!("No {} end-point", menu.kind()))
            } else if playing == 0 {
                Some(format!("Nothing reaches {}", names(p, ends, 2)))
            } else {
                None
            };
            rows.push(json!({
                "id": r,
                "name": it.map(|i| i.name.clone()).unwrap_or_default(),
                "floor": floor.join(" › "),
                "hidden": lists.is_some_and(|l| l.hidden),
                "endpoints": ends.iter().map(|e| json!({ "id": e, "name": p.name_of(*e) })).collect::<Vec<_>>(),
                "note": note,
                "cells": cells,
            }));
        }
        let cols: Vec<Value> = sources
            .iter()
            .map(|s| {
                json!({
                    "id": s,
                    "name": p.name_of(*s),
                    "room": p.room_of(*s).map(|r| r.name.clone()),
                    "driver": p.item(g.boxed(*s)).and_then(|i| i.driver.clone()),
                    "connected": connected(*s),
                    "rooms": plays_count.get(s).copied().unwrap_or(0),
                })
            })
            .collect();
        out.insert(
            menu.label().to_lowercase(),
            json!({ "sources": cols, "rooms": rows, "counts": { "plays": n_plays, "hidden": n_hidden, "gaps": n_gaps } }),
        );
    }
    let mut v = Value::Object(out);
    v["project"] = json!(p.name);
    v["from"] = json!(if live.is_some() { "project and controller" } else { "project" });
    v
}

/// One menu as a CSV matrix: a row per room, a column per source. Cells read plays, hidden,
/// gap, or nothing.
pub fn csv(grid: &Value, menu: Menu) -> String {
    let m = &grid[menu.label().to_lowercase()];
    let sources: Vec<&Value> = m["sources"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let mut w = csv::Writer::from_writer(Vec::new());
    let mut head = vec!["Room".to_string(), "Floor".to_string(), "End-points".to_string()];
    head.extend(sources.iter().map(|s| s["name"].as_str().unwrap_or("").to_string()));
    let _ = w.write_record(&head);
    for r in m["rooms"].as_array().into_iter().flatten() {
        let ends: Vec<&str> = r["endpoints"].as_array().into_iter().flatten().filter_map(|e| e["name"].as_str()).collect();
        let mut row = vec![r["name"].as_str().unwrap_or("").to_string(), r["floor"].as_str().unwrap_or("").to_string(), ends.join("; ")];
        row.extend(r["cells"].as_array().into_iter().flatten().map(|c| mark(c).to_string()));
        let _ = w.write_record(&row);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

fn mark(cell: &Value) -> &'static str {
    match cell["status"].as_str().unwrap_or("") {
        "plays" if cell["silent"] == json!(true) => "plays, no sound",
        "plays" => "plays",
        "hidden" => "hidden",
        "no_path" | "controller_missing" => "gap",
        _ => "",
    }
}

/// The grid in words: per room, what it plays, hides and can't play, then sources connected to
/// nothing. Blank cells are left out: most sources belong to some rooms only.
pub fn text(grid: &Value) -> String {
    let mut s = format!("Media grid for {} (from the {})\n", grid["project"].as_str().unwrap_or("the project"), grid["from"].as_str().unwrap_or("project"));
    for menu in Menu::BOTH {
        let m = &grid[menu.label().to_lowercase()];
        let sources: BTreeMap<u64, &str> = m["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| Some((x["id"].as_u64()?, x["name"].as_str().unwrap_or(""))))
            .collect();
        s.push_str(&format!("\n{}\n", menu.label()));
        for r in m["rooms"].as_array().into_iter().flatten() {
            let ends: Vec<&str> = r["endpoints"].as_array().into_iter().flatten().filter_map(|e| e["name"].as_str()).collect();
            let floor = r["floor"].as_str().unwrap_or("");
            let name = r["name"].as_str().unwrap_or("");
            let head = if floor.is_empty() { name.to_string() } else { format!("{name} ({floor})") };
            if ends.is_empty() {
                s.push_str(&format!("{head}: no {} end-point\n", menu.kind()));
                continue;
            }
            s.push_str(&format!("{head}: on {}\n", ends.join(", ")));
            let of = |want: &[&str]| {
                r["cells"].as_array().into_iter().flatten().filter(|c| want.contains(&c["status"].as_str().unwrap_or(""))).collect::<Vec<&Value>>()
            };
            let name_of = |c: &Value| sources.get(&c["source"].as_u64().unwrap_or(0)).copied().unwrap_or("?").to_string();
            let plays: Vec<String> = of(&["plays"]).into_iter().map(|c| if c["silent"] == json!(true) { format!("{} (no sound)", name_of(c)) } else { name_of(c) }).collect();
            s.push_str(&format!("  plays: {}\n", if plays.is_empty() { "nothing".to_string() } else { plays.join(", ") }));
            let hidden: Vec<String> = of(&["hidden"]).into_iter().map(name_of).collect();
            if !hidden.is_empty() {
                s.push_str(&format!("  hidden: {}\n", hidden.join(", ")));
            }
            for c in of(&["no_path", "controller_missing"]) {
                s.push_str(&format!("  gap: {}: {}\n", name_of(c), c["reason"].as_str().unwrap_or("")));
            }
        }
        let loose: Vec<&str> = m["sources"].as_array().into_iter().flatten().filter(|x| x["connected"] == json!(false)).filter_map(|x| x["name"].as_str()).collect();
        if !loose.is_empty() {
            s.push_str(&format!("{} outputs connected to nothing: {}\n", menu.label(), loose.join(", ")));
        }
    }
    s
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GridFormat {
    /// Per room: what it plays, hides and can't play, with reasons (default).
    #[default]
    Text,
    /// One menu as a matrix, a row per room and a column per source.
    Csv,
    /// Every cell with its status and reason, as the app draws it.
    Json,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct MediaGridArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// text (default), csv or json.
    #[serde(default)]
    pub format: GridFormat,
    /// With csv: watch (default) or listen.
    #[serde(default)]
    pub menu: Option<Menu>,
    /// Skip the controller's own menus and answer from the project alone.
    #[serde(default)]
    pub project_only: bool,
}

/// The controller's Watch and Listen menus for every room, from one read of its navigator
/// configuration. None when its web API is off or doesn't answer in time.
async fn live_menus(app: &Arc<App>, s: &crate::state::Session, p: &Project) -> Option<LiveMenus> {
    let b = app.broker(s).await.ok()?;
    let ui = tokio::time::timeout(LIVE_WAIT, b.ui_configuration()).await.ok()?.ok()?;
    let g = Graph::new(p);
    let mut out = LiveMenus::new();
    for room in p.items.values().filter(|i| i.kind == ItemKind::Room) {
        let mut per = BTreeMap::new();
        for m in c4_webapi::room_menus(&ui, room.id) {
            let menu = match m.kind.as_str() {
                "watch" => Menu::Watch,
                "listen" => Menu::Listen,
                _ => continue,
            };
            let set: &mut BTreeSet<u32> = per.entry(menu).or_default();
            // The built-in sources (near u32::MAX) aren't project items: no column for them.
            set.extend(m.sources.iter().filter_map(|x| u32::try_from(x.id).ok()).filter(|id| p.item(*id).is_some()).map(|id| g.boxed(id)));
        }
        out.insert(room.id, per);
    }
    Some(out)
}

/// Every room against every Watch and Listen source. Read-only.
pub async fn media_grid(app: &Arc<App>, a: MediaGridArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let cat = s.catalog(false).await.ok();
    let live = if a.project_only { None } else { live_menus(app, &s, &snap.project).await };
    let g = grid(&snap.project, cat.as_deref(), live.as_ref());
    Ok(match a.format {
        GridFormat::Json => g,
        GridFormat::Text => json!({ "from": g["from"], "text": text(&g) }),
        GridFormat::Csv => {
            let menu = a.menu.unwrap_or(Menu::Watch);
            json!({ "from": g["from"], "menu": menu, "csv": csv(&g, menu) })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::catalog::{ConnectionDef, DeviceInfo};
    use c4_project::{Binding, Item, RoomListEntry, RoomLists};

    fn item(p: &mut Project, id: u32, name: &str, kind: ItemKind, parent: u32, driver: Option<&str>) {
        p.items.insert(id, Item { id, name: name.into(), kind, parent: Some(parent), children: vec![], driver: driver.map(String::from), properties: Default::default() });
        if let Some(par) = p.items.get_mut(&parent) {
            par.children.push(id);
        }
    }

    fn bind(p: &mut Project, provider: u32, pb: u32, consumer: u32, cb: u32, name: &str, class: &str) {
        p.bindings.push(Binding {
            consumer_device: consumer,
            consumer_binding: cb,
            provider_device: provider,
            provider_binding: pb,
            consumer_name: name.into(),
            classes: vec![class.into()],
        });
    }

    /// Living: TV (video end-point) fed by a matrix fed by a player; receiver for audio.
    /// Den: TV with nothing on it. Kitchen: no end-points. A Blu-ray in the Den, connected to nothing.
    fn house() -> Project {
        let mut p = Project { name: "Test".into(), ..Default::default() };
        p.items.insert(1, Item { id: 1, name: "Test".into(), kind: ItemKind::Project, parent: None, children: vec![], driver: None, properties: Default::default() });
        item(&mut p, 4, "Main", ItemKind::Floor, 1, None);
        item(&mut p, 10, "Living", ItemKind::Room, 4, None);
        item(&mut p, 11, "Den", ItemKind::Room, 4, None);
        item(&mut p, 12, "Kitchen", ItemKind::Room, 4, None);
        // Living TV: device 20, tv proxy 21.
        item(&mut p, 20, "Living TV", ItemKind::Device, 10, Some("samsung.c4z"));
        item(&mut p, 21, "Living TV", ItemKind::Proxy, 20, Some("tv.c4i"));
        // Matrix: device 30, avswitch proxy 31.
        item(&mut p, 30, "Matrix", ItemKind::Device, 10, Some("matrix.c4z"));
        item(&mut p, 31, "Matrix", ItemKind::Proxy, 30, Some("avswitch.c4i"));
        // Player: device 40, media_player proxy 41.
        item(&mut p, 40, "Apple TV", ItemKind::Device, 10, Some("appletv.c4z"));
        item(&mut p, 41, "Apple TV", ItemKind::Proxy, 40, Some("media_player.c4i"));
        // Receiver: device 50, receiver 51 + tuner 52.
        item(&mut p, 50, "Receiver", ItemKind::Device, 10, Some("denon.c4z"));
        item(&mut p, 51, "Receiver", ItemKind::Proxy, 50, Some("receiver.c4i"));
        item(&mut p, 52, "Tuner", ItemKind::Proxy, 50, Some("tuner.c4i"));
        // Den TV and a loose Blu-ray in the Den.
        item(&mut p, 60, "Den TV", ItemKind::Device, 11, Some("lg.c4z"));
        item(&mut p, 61, "Den TV", ItemKind::Proxy, 60, Some("tv.c4i"));
        item(&mut p, 70, "Blu-ray", ItemKind::Device, 11, Some("bluray.c4z"));
        item(&mut p, 71, "Blu-ray", ItemKind::Proxy, 70, Some("dvd.c4i"));

        bind(&mut p, 21, 7000, 10, 7000, "Video End-Point", "VIDEO_SELECTION");
        bind(&mut p, 51, 7000, 10, 7001, "Audio End-Point 1", "AUDIO_SELECTION");
        bind(&mut p, 51, 7000, 10, 7002, "Video's Audio End-Point 1", "AUDIO_SELECTION");
        bind(&mut p, 31, 2000, 21, 1000, "HDMI 1", "HDMI");
        bind(&mut p, 41, 2000, 31, 3000, "HDMI IN 2", "HDMI");
        bind(&mut p, 61, 7000, 11, 7000, "Video End-Point", "VIDEO_SELECTION");
        p
    }

    fn cell<'a>(g: &'a Value, menu: &str, room: u64, source: u64) -> &'a Value {
        let r = g[menu]["rooms"].as_array().unwrap().iter().find(|r| r["id"] == room).unwrap();
        r["cells"].as_array().unwrap().iter().find(|c| c["source"] == source).unwrap()
    }

    #[test]
    fn a_source_through_a_matrix_plays_and_names_its_path() {
        let g = grid(&house(), None, None);
        let c = cell(&g, "watch", 10, 41);
        assert_eq!(c["status"], "plays");
        assert!(c["reason"].as_str().unwrap().contains("Apple TV › Matrix (HDMI IN 2) › Living TV (HDMI 1)"), "{c}");
        // The picture's sound has no path to the receiver.
        assert_eq!(c["silent"], true);
        // Switches and displays pass media on: never a column.
        let ids: Vec<u64> = g["watch"]["sources"].as_array().unwrap().iter().map(|s| s["id"].as_u64().unwrap()).collect();
        assert!(!ids.contains(&31) && !ids.contains(&21));
        assert_eq!(g["from"], "project");
    }

    #[test]
    fn an_end_points_own_source_plays_on_it() {
        let g = grid(&house(), None, None);
        // The receiver is Living's audio end-point: its tuner plays there.
        assert_eq!(cell(&g, "listen", 10, 52)["status"], "plays");
    }

    #[test]
    fn rooms_without_end_points_and_unreached_sources_say_why() {
        let g = grid(&house(), None, None);
        let k = cell(&g, "watch", 12, 41);
        assert_eq!(k["status"], "none");
        assert!(k["reason"].as_str().unwrap().contains("Kitchen has no video end-point"));
        let den = cell(&g, "watch", 11, 41);
        assert_eq!(den["status"], "none");
        let why = den["reason"].as_str().unwrap();
        assert!(why.contains("No path to Den TV") && why.contains("goes as far as Living TV") && why.contains("It plays in Living"), "{why}");
        let kitchen = g["watch"]["rooms"].as_array().unwrap().iter().find(|r| r["id"] == 12).unwrap();
        assert_eq!(kitchen["note"], "No video end-point");
    }

    #[test]
    fn a_loose_source_is_a_column_and_a_gap_in_its_own_room() {
        let p = house();
        let mut cat = Catalog::default();
        cat.devices.insert(70, DeviceInfo {
            id: 70,
            connections: vec![ConnectionDef { id: 2000, name: "HDMI OUT".into(), consumer: false, conn_type: 5, classes: vec!["HDMI".into()] }],
            ..Default::default()
        });
        let g = grid(&p, Some(&cat), None);
        let col = g["watch"]["sources"].as_array().unwrap().iter().find(|s| s["id"] == 71).expect("the Blu-ray is a column");
        assert_eq!(col["connected"], false);
        let c = cell(&g, "watch", 11, 71);
        assert_eq!(c["status"], "no_path");
        assert!(c["reason"].as_str().unwrap().contains("aren't connected to anything"));
        assert_eq!(g["watch"]["counts"]["gaps"], 1);
    }

    #[test]
    fn apps_controllers_and_rack_rooms_read_as_the_controller_does() {
        let mut p = house();
        // An app on the player's App input, a controller passing digital audio to the
        // receiver, and the digital audio source kept in the Kitchen, which has no end-points.
        item(&mut p, 44, "Netflix", ItemKind::Device, 10, Some("um_netflix.c4z"));
        item(&mut p, 45, "Netflix", ItemKind::Proxy, 44, Some("media_player.c4i"));
        bind(&mut p, 45, 2000, 41, 1001, "App", "RF_MINI_APP");
        item(&mut p, 80, "Controller", ItemKind::Device, 12, Some("control4_ea1.c4z"));
        item(&mut p, 81, "Controller", ItemKind::Proxy, 80, Some("controller.c4i"));
        bind(&mut p, 81, 2000, 51, 1000, "HDMI 3", "HDMI");
        item(&mut p, 90, "Digital Media", ItemKind::Device, 12, Some("digitalaudio.c4i"));
        item(&mut p, 91, "Digital Media", ItemKind::Proxy, 90, Some("control4_digitalaudio.c4i"));
        bind(&mut p, 91, 4000, 81, 1001, "Digital Audio Client", "DIGITAL_AUDIO_CLIENT");
        let g = grid(&p, None, None);
        let app = cell(&g, "watch", 10, 45);
        assert_eq!(app["status"], "plays");
        assert!(app["reason"].as_str().unwrap().contains("Netflix › Apple TV (App) › Matrix"), "{app}");
        let ids = |m: &str| -> Vec<u64> { g[m]["sources"].as_array().unwrap().iter().map(|s| s["id"].as_u64().unwrap()).collect() };
        assert!(!ids("listen").contains(&45), "an app is not a Listen source");
        assert!(!ids("watch").contains(&81) && !ids("listen").contains(&81), "the controller is never a source");
        let dm = cell(&g, "listen", 10, 91);
        assert_eq!(dm["status"], "plays");
        assert!(dm["reason"].as_str().unwrap().contains("Controller (Digital Audio Client) › Receiver (HDMI 3)"), "{dm}");
        // Kept in the Kitchen, played elsewhere: not a gap.
        assert_eq!(cell(&g, "listen", 12, 91)["status"], "none");
        assert_eq!(g["listen"]["counts"]["gaps"], 0);
    }

    #[test]
    fn a_room_that_hides_a_source_says_so() {
        let mut p = house();
        p.rooms.insert(10, RoomLists { hidden: false, lists: [("OrderedWatchList".to_string(), vec![RoomListEntry { device: 41, order: u32::MAX, hidden: true }])].into() });
        let g = grid(&p, None, None);
        let c = cell(&g, "watch", 10, 41);
        assert_eq!(c["status"], "hidden");
        assert!(c["reason"].as_str().unwrap().contains("Living hides it from its Watch menu"));
    }

    #[test]
    fn the_controllers_menus_win() {
        let p = house();
        let mut live = LiveMenus::new();
        // Living's controller offers nothing to watch; the Den's offers the Apple TV.
        live.insert(10, [(Menu::Watch, BTreeSet::new())].into());
        live.insert(11, [(Menu::Watch, BTreeSet::from([40]))].into());
        let g = grid(&p, None, Some(&live));
        assert_eq!(g["from"], "project and controller");
        assert_eq!(cell(&g, "watch", 10, 41)["status"], "controller_missing");
        assert_eq!(cell(&g, "watch", 11, 41)["status"], "plays");
    }

    #[test]
    fn media_services_on_the_digital_audio_stream_reach_the_room() {
        let mut p = house();
        item(&mut p, 80, "Controller", ItemKind::Device, 10, Some("controller.c4i"));
        item(&mut p, 81, "Digital Media", ItemKind::Device, 10, Some("digital_audio.c4i"));
        item(&mut p, 82, "My Music", ItemKind::Device, 10, Some("my_music.c4i"));
        bind(&mut p, 80, 4000, 51, 3000, "Analog In 1", "STEREO");
        bind(&mut p, 81, 3000, 80, 3000, "Digital Audio Client", "DIGITAL_AUDIO_CLIENT");
        bind(&mut p, 81, 3000, 82, 3000, "Digital Audio Client", "DIGITAL_AUDIO_CLIENT");
        let g = grid(&p, None, None);
        assert_eq!(cell(&g, "listen", 10, 82)["status"], "plays");
    }

    #[test]
    fn csv_and_text_read_the_same_cells() {
        let g = grid(&house(), None, None);
        let c = csv(&g, Menu::Watch);
        let lines: Vec<&str> = c.lines().collect();
        assert!(lines[0].starts_with("Room,Floor,End-points,"));
        assert!(lines.iter().any(|l| l.starts_with("Living,Main,Living TV,") && l.contains("plays, no sound")), "{c}");
        let t = text(&g);
        assert!(t.contains("Living (Main): on Living TV") && t.contains("plays: Apple TV (no sound)") && t.contains("Kitchen (Main): no video end-point"), "{t}");
    }
}
