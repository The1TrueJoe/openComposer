//! Report only driver measurements from a controller snapshot. Other log data stays local.
//! [`group`] then adds each driver's category and room from the project, and totals per group.
use c4_project::{ItemKind, Project, catalog::Catalog};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

pub fn report(bytes: Vec<u8>) -> Result<Value, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut left = 32 * 1024 * 1024u64;
    let mut points = Vec::new();
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|e| e.to_string())?;
        let path = file.name().map_err(|e| e.to_string())?;
        let name = path.rsplit('/').next().unwrap_or("");
        let Some(extra) = name.strip_prefix("driver_memory.log") else {
            continue;
        };
        let suffix = extra.strip_suffix(".gz").unwrap_or(extra);
        if !suffix.is_empty()
            && !suffix
                .strip_prefix('.')
                .is_some_and(|n| n.parse::<u32>().is_ok())
        {
            continue;
        }
        let reader: Box<dyn Read> = if extra.ends_with(".gz") {
            Box::new(flate2::read::GzDecoder::new(file))
        } else {
            Box::new(file)
        };
        let mut raw = Vec::new();
        reader
            .take(left + 1)
            .read_to_end(&mut raw)
            .map_err(|e| e.to_string())?;
        left = left
            .checked_sub(raw.len() as u64)
            .ok_or("Driver memory history exceeds 32 MiB.")?;
        points.extend(String::from_utf8_lossy(&raw).lines().filter_map(sample));
    }
    if points.is_empty() {
        return Err("No readable driver memory history in this controller’s logs.".into());
    }
    Ok(analyze(points))
}

struct Sample {
    at: i64,
    pid: u32,
    device: u32,
    name: String,
    bytes: u64,
}

fn sample(line: &str) -> Option<Sample> {
    let (prefix, data) = line.split_once("|memory|")?;
    let at = chrono::DateTime::parse_from_str(prefix.get(..29)?, "%F %T%.3f %z")
        .ok()?
        .timestamp();
    let pid = prefix.rsplit_once('[')?.1.split_once(']')?.0.parse().ok()?;
    let (size, rest) = data.split_once('|')?;
    let (name, id) = rest.rsplit_once('|')?;
    Some(Sample {
        at,
        pid,
        device: id.trim().parse().ok()?,
        name: name.chars().take(140).collect(),
        bytes: size.parse().ok()?,
    })
}

// Use consecutive 24-hour lows to reduce the influence of transient allocation spikes.
// A new Director process starts a fresh series, even if an old PID is reused.
fn analyze(mut points: Vec<Sample>) -> Value {
    points.sort_by_key(|p| p.at);
    let latest = points.last().map_or(0, |p| p.at);
    let mut series = BTreeMap::new();
    let mut pid = None;
    for p in points {
        if pid != Some(p.pid) {
            series.clear();
            pid = Some(p.pid);
        }
        series
            .entry(p.device)
            .or_insert_with(BTreeMap::new)
            .insert(p.at, p);
    }
    // The same 14 day windows for every driver, oldest first, so groups can be summed per day.
    let days: Vec<i64> = (0..DAYS).rev().map(|d| latest - 86400 * d).collect();
    let mut drivers = Vec::new();
    for (id, history) in series {
        let last = history.last_key_value().unwrap().1;
        if latest - last.at > 2 * 3600 { continue; }
        let mut baseline = Vec::new();
        for day in 0..14 {
            let end = last.at - 86400 * day;
            let window: Vec<_> = history.range(end - 86399..=end).map(|(_, p)| p).collect();
            if window.len() < 12 || window.last().unwrap().at - window[0].at < 12 * 3600 {
                break;
            }
            baseline.push(window.iter().map(|p| p.bytes).min().unwrap());
        }
        baseline.reverse();
        let daily = (baseline.len() >= 3).then(|| {
            (*baseline.last().unwrap() as f64 - baseline[0] as f64) / (baseline.len() - 1) as f64
        });
        let growing =
            daily.is_some_and(|rate| rate >= 131072.0) && baseline.windows(2).all(|w| w[1] > w[0]);
        let lows: Vec<Option<u64>> = days
            .iter()
            .map(|&end| history.range(end - 86399..=end).map(|(_, p)| p.bytes).min())
            .collect();
        drivers.push(json!({ "id": id, "name": last.name, "last": last.at, "bytes": last.bytes, "baseline": baseline, "daily": daily, "growing": growing, "lows": lows }));
    }
    drivers.sort_by(|a, b| {
        b["daily"]
            .as_f64()
            .partial_cmp(&a["daily"].as_f64())
            .unwrap()
    });
    json!({ "drivers": drivers, "days": days })
}

const DAYS: i64 = 14;

/// Broad groups for the proxy types drivers declare. A type not listed here keeps its own name
/// as its group, so nothing is guessed.
const CATEGORIES: &[(&str, &[&str])] = &[
    ("Controllers", &["controller", "director"]),
    ("Lighting", &["light", "dimmer", "keypad"]),
    ("Comfort", &["thermostat", "hvac", "pool", "fan", "comfort"]),
    ("Shades", &["blind", "shade"]),
    ("Security", &["security", "camera", "lock", "door", "garage", "contact", "motion", "intercom", "alarm", "sensor", "relay"]),
    ("Media and AV", &["tv", "receiver", "avswitch", "amplifier", "media", "audio", "video", "tuner", "dvd", "bluray", "satellite", "cable", "music", "stream", "projector"]),
    ("User interfaces", &["uidevice", "navigator", "remote", "touch", "uibutton"]),
    ("Network", &["network", "wifi", "router", "ethernet"]),
];

/// The category a device's driver belongs to: Agents for agents, else its declared proxy types,
/// then its proxies' and its own driver files.
pub fn category(p: &Project, cat: &Catalog, id: u32) -> String {
    if p.items.get(&id).is_some_and(|i| i.kind == ItemKind::Agent) {
        return "Agents".into();
    }
    let stem = |f: &str| f.trim_end_matches(".c4z").trim_end_matches(".c4i").to_string();
    let mut types: Vec<String> = cat.devices.get(&id).map(|d| d.proxies.clone()).unwrap_or_default();
    let item = p.items.get(&id);
    for child in item.map(|i| i.children.as_slice()).unwrap_or_default() {
        if let Some(f) = p.items.get(child).filter(|c| c.kind == ItemKind::Proxy).and_then(|c| c.driver.as_deref()) {
            types.push(stem(f));
        }
    }
    if let Some(f) = item.and_then(|i| i.driver.as_deref()) {
        types.push(stem(f));
    }
    for t in &types {
        let lower = t.to_ascii_lowercase();
        let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if let Some((name, _)) = CATEGORIES.iter().find(|(_, keys)| keys.iter().any(|k| words.iter().any(|w| w.starts_with(k)))) {
            return (*name).into();
        }
    }
    match types.iter().find(|t| !t.trim().is_empty()) {
        // light_v2 → "Light v2": the driver's own type, readable.
        Some(t) => {
            let words = t.replace('_', " ");
            let mut c = words.trim().chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
        None => "Other".into(),
    }
}

/// Add each driver's category and room, and totals per category and per room (`by`: `category`
/// or `room` for one of them, else both). Shares are of all drivers' memory and, when known, of
/// the controller's RAM. A group's history sums its drivers' daily lows; a day none of them has
/// is null.
pub fn group(report: &mut Value, p: &Project, cat: &Catalog, controller_bytes: Option<u64>, by: Option<&str>) {
    let days = report["days"].as_array().map_or(0, Vec::len);
    let Some(drivers) = report["drivers"].as_array_mut() else { return };
    for d in drivers.iter_mut() {
        let id = d["id"].as_u64().unwrap_or_default() as u32;
        d["category"] = json!(category(p, cat, id));
        d["room"] = match p.room_of(id) {
            Some(r) => json!({ "id": r.id, "name": p.path(r.id) }),
            None => Value::Null,
        };
    }
    let total: u64 = drivers.iter().filter_map(|d| d["bytes"].as_u64()).sum();
    let totals = |key: &dyn Fn(&Value) -> (String, String)| {
        let mut groups: BTreeMap<String, (String, Vec<u64>, u64, Vec<Option<u64>>)> = BTreeMap::new();
        for d in drivers.iter() {
            let (k, name) = key(d);
            let g = groups.entry(k).or_insert_with(|| (name, Vec::new(), 0, vec![None; days]));
            g.1.push(d["id"].as_u64().unwrap_or_default());
            g.2 += d["bytes"].as_u64().unwrap_or_default();
            for (i, low) in d["lows"].as_array().into_iter().flatten().enumerate().take(days) {
                if let Some(v) = low.as_u64() {
                    g.3[i] = Some(g.3[i].unwrap_or_default() + v);
                }
            }
        }
        let mut out: Vec<Value> = groups
            .into_values()
            .map(|(name, ids, bytes, history)| {
                json!({
                    "name": name, "drivers": ids, "bytes": bytes, "history": history,
                    "share_of_drivers": if total > 0 { bytes as f64 / total as f64 } else { 0.0 },
                    "share_of_controller": controller_bytes.filter(|&c| c > 0).map(|c| bytes as f64 / c as f64),
                })
            })
            .collect();
        out.sort_by(|a, b| b["bytes"].as_u64().cmp(&a["bytes"].as_u64()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str())));
        out
    };
    let categories = (by != Some("room")).then(|| totals(&|d: &Value| {
        let c = d["category"].as_str().unwrap_or_default().to_string();
        (c.clone(), c)
    }));
    let rooms = (by != Some("category")).then(|| totals(&|d: &Value| match d["room"]["id"].as_u64() {
        Some(id) => (format!("{id:010}"), d["room"]["name"].as_str().unwrap_or_default().to_string()),
        None => ("~".into(), "No room".into()),
    }));
    report["controller_memory_bytes"] = json!(controller_bytes);
    if let Some(c) = categories {
        report["categories"] = json!(c);
    }
    if let Some(r) = rooms {
        report["rooms"] = json!(r);
    }
}

#[test]
fn growth_and_restarts() {
    let row =
        sample("2026-01-01 00:00:00.000 +0000 test [9] DEBUG: |memory|42|Office-->TV|7").unwrap();
    assert_eq!(row.device, 7);
    let hours = |count: u32| {
        (0..count)
            .map(|h| Sample {
                device: 7,
                pid: if h < 72 { 9 } else { 10 },
                name: "TV".into(),
                bytes: u64::from(h) * 12000,
                at: i64::from(h) * 3600,
            })
            .collect()
    };
    assert_eq!(analyze(hours(72))["drivers"][0]["growing"], true);
    // Daily lows on shared windows: the last one starts just after hour 47.
    let lows = analyze(hours(72));
    assert_eq!(lows["days"].as_array().unwrap().len(), 14);
    assert_eq!(lows["drivers"][0]["lows"][13], 48 * 12000);
    assert!(lows["drivers"][0]["lows"][0].is_null());
    assert!(analyze(hours(73))["drivers"][0]["daily"].is_null());
    let mut spikes: Vec<Sample> = hours(72);
    for p in &mut spikes {
        if p.at % 86400 == 0 {
            p.bytes = 10;
        }
    }
    assert_eq!(analyze(spikes)["drivers"][0]["growing"], false);
}

#[test]
fn archive_only_returns_driver_measurements() {
    use std::io::Write;
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    archive.start_file("log/unrelated.log", options).unwrap();
    archive.write_all(b"unrelated data").unwrap();
    archive
        .start_file("log/driver_memory.log.1.gz", options)
        .unwrap();
    let mut compressed = flate2::write::GzEncoder::new(&mut archive, flate2::Compression::fast());
    compressed
        .write_all(b"2026-01-01 00:00:00.000 +0000 test [9] DEBUG: |memory|42|Office-->TV|7\n")
        .unwrap();
    compressed.finish().unwrap();
    let result = report(archive.finish().unwrap().into_inner()).unwrap();
    assert_eq!(result["drivers"][0]["bytes"], 42);
    assert!(!result.to_string().contains("unrelated"));
}

#[cfg(test)]
fn project_for_groups() -> (Project, Catalog) {
    use c4_project::Item;
    let mut p = Project::default();
    let item = |id, parent, kind, name: &str, driver: Option<&str>| Item {
        id, parent, kind, name: name.into(), driver: driver.map(String::from), children: vec![], properties: Default::default(),
    };
    p.items.insert(1, item(1, None, ItemKind::Room, "Den", None));
    p.items.insert(2, item(2, None, ItemKind::Room, "Kitchen", None));
    p.items.insert(10, item(10, Some(1), ItemKind::Device, "Lamp", Some("acme_lamp.c4z")));
    p.items.insert(11, item(11, Some(1), ItemKind::Proxy, "Lamp", Some("light_v2.c4i")));
    p.items.get_mut(&10).unwrap().children.push(11);
    p.items.insert(20, item(20, Some(2), ItemKind::Device, "Fridge", Some("acme_fridge.c4z")));
    p.items.insert(30, item(30, None, ItemKind::Agent, "Scheduler", Some("control4_agent_scheduler.c4i")));
    let mut cat = Catalog::default();
    cat.devices.insert(20, c4_project::catalog::DeviceInfo { proxies: vec!["kitchen_appliance".into()], ..Default::default() });
    (p, cat)
}

#[test]
fn categories_come_from_the_declared_types() {
    let (p, cat) = project_for_groups();
    assert_eq!(category(&p, &cat, 10), "Lighting");
    assert_eq!(category(&p, &cat, 30), "Agents");
    // Not one of the broad groups: the driver's own type, readable.
    assert_eq!(category(&p, &cat, 20), "Kitchen appliance");
    assert_eq!(category(&p, &cat, 99), "Other");
}

#[test]
fn groups_total_memory_share_and_history() {
    let (p, cat) = project_for_groups();
    let mut report = json!({
        "days": [1, 2],
        "drivers": [
            { "id": 10, "bytes": 300, "lows": [100, 200] },
            { "id": 20, "bytes": 100, "lows": [null, 50] },
            { "id": 30, "bytes": 600, "lows": [null, null] },
        ],
    });
    group(&mut report, &p, &cat, Some(10_000), None);
    assert_eq!(report["drivers"][0]["category"], "Lighting");
    assert_eq!(report["drivers"][0]["room"]["name"], "Den");
    let cats = report["categories"].as_array().unwrap();
    assert_eq!(cats[0]["name"], "Agents");
    assert_eq!(cats[0]["share_of_drivers"], 0.6);
    assert_eq!(cats[0]["share_of_controller"], 0.06);
    assert_eq!(cats[0]["history"], json!([null, null]));
    let rooms = report["rooms"].as_array().unwrap();
    assert_eq!(rooms.iter().map(|r| r["name"].as_str().unwrap()).collect::<Vec<_>>(), ["No room", "Den", "Kitchen"]);
    assert_eq!(rooms[1]["history"], json!([100, 200]));

    let mut only = json!({ "days": [1], "drivers": [{ "id": 10, "bytes": 1, "lows": [1] }] });
    group(&mut only, &p, &cat, None, Some("room"));
    assert!(only.get("categories").is_none());
    assert!(only["rooms"][0]["share_of_controller"].is_null());
}
