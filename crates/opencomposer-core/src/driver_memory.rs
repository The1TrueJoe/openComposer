//! Report only driver measurements from a controller snapshot. Other log data stays local.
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
        drivers.push(json!({ "id": id, "name": last.name, "last": last.at, "bytes": last.bytes, "baseline": baseline, "daily": daily, "growing": growing }));
    }
    drivers.sort_by(|a, b| {
        b["daily"]
            .as_f64()
            .partial_cmp(&a["daily"].as_f64())
            .unwrap()
    });
    json!({ "drivers": drivers })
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
