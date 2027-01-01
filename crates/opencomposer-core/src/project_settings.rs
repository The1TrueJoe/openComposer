//! Project settings: where the house is, who owns it and notes about it.
//!
//! The location is Director's (the root item's data; see [`c4_ops::location`]) and changes
//! through approvals. Director has nowhere for an owner, contact details or notes, nor a call
//! that sets its town name, so openComposer keeps those itself, one file per project
//! (`projects/<project uuid>.json` in its data folder).
//!
//! Postcode lookups use the table built into the app (`data/postcodes.tsv.gz`, from GeoNames,
//! CC BY 4.0; see THIRD-PARTY.md): nothing is asked of any outside service.

use std::io::Read;
use std::sync::{Arc, OnceLock};

use c4_ops::Op;
use c4_ops::location::{LocationField, country_name};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::outcome;
use crate::approvals;
use crate::state::{App, AppError, AppResult};

// ---- postcode table ------------------------------------------------------------------------

static TABLE_GZ: &[u8] = include_bytes!("../data/postcodes.tsv.gz");

struct Table {
    zones: Vec<String>,
    rows: Vec<Row>,
}

struct Row {
    country: String,
    postcode: String,
    place: String,
    region: String,
    latitude: f64,
    longitude: f64,
    zone: usize,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut text = String::new();
        // Built in and checked by the tests: a failure here is a broken build, so show nothing.
        if flate2::read::GzDecoder::new(TABLE_GZ).read_to_string(&mut text).is_err() {
            return Table { zones: vec![], rows: vec![] };
        }
        let mut lines = text.lines();
        let zones = lines.next().unwrap_or_default().split('\t').map(String::from).collect();
        let rows = lines
            .filter_map(|l| {
                let c: Vec<&str> = l.split('\t').collect();
                (c.len() == 7).then(|| Row {
                    country: c[0].into(),
                    postcode: c[1].into(),
                    place: c[2].into(),
                    region: c[3].into(),
                    latitude: c[4].parse().unwrap_or(0.0),
                    longitude: c[5].parse().unwrap_or(0.0),
                    zone: c[6].parse().unwrap_or(0),
                })
            })
            .collect();
        Table { zones, rows }
    })
}

/// One postcode from the table: where it is, and the time zone of the nearest town.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Place {
    pub country: String,
    pub country_name: String,
    /// The code as the table has it: a whole ZIP, or the first part of a UK or Canadian code.
    pub postcode: String,
    pub place: String,
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
    pub time_zone: String,
}

/// The countries the table covers.
pub const POSTCODE_COUNTRIES: &[&str] = &["US", "CA", "GB", "AU", "NZ"];

/// What to look for in one country: the code as typed, then the part the table keeps
/// (ZIP+4 → ZIP; a UK code's outward part; a Canadian code's first three characters).
fn wanted(country: &str, code: &str) -> Vec<String> {
    let code = code.trim().to_uppercase();
    // Every code in the table is ASCII; this also keeps the slicing below on char boundaries.
    if !code.is_ascii() {
        return vec![];
    }
    let squashed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = vec![code.clone(), squashed.clone()];
    match country {
        "US" => out.push(code.chars().take_while(|c| c.is_ascii_digit()).take(5).collect()),
        "CA" => out.push(squashed.chars().take(3).collect()),
        "GB" => {
            // Without the space the inward part is always the last three characters.
            let outward = match code.split_once(' ') {
                Some((o, _)) => o.to_string(),
                None if squashed.len() > 4 => squashed[..squashed.len() - 3].to_string(),
                None => squashed.clone(),
            };
            out.push(outward.clone());
            // Central London's districts split by a letter (SW1X); fall back to SW1 when the table lacks one.
            if outward.ends_with(|c: char| c.is_ascii_alphabetic()) {
                out.push(outward[..outward.len() - 1].to_string());
            }
        }
        _ => {}
    }
    out.retain(|s| !s.is_empty());
    out.dedup();
    out
}

/// Places for a postcode: in `country` when given, else in every country the table covers.
pub fn find_postcode(country: Option<&str>, code: &str) -> Vec<Place> {
    let t = table();
    let countries: Vec<String> = match country.map(|c| c.trim().to_ascii_uppercase()).filter(|c| !c.is_empty()) {
        Some(c) => vec![c],
        None => POSTCODE_COUNTRIES.iter().map(|c| c.to_string()).collect(),
    };
    let mut out = vec![];
    for cc in &countries {
        // The first form that finds anything wins, so "SW1A 1AA" doesn't also list all of SW1.
        for w in wanted(cc, code) {
            let found: Vec<Place> = t
                .rows
                .iter()
                .filter(|r| &r.country == cc && r.postcode == w)
                .map(|r| Place {
                    country: r.country.clone(),
                    country_name: country_name(&r.country).map(str::to_string).unwrap_or_else(|| r.country.clone()),
                    postcode: r.postcode.clone(),
                    // Canada's areas are long lists of neighbourhoods: keep the first name.
                    place: r.place.split(" (").next().unwrap_or(&r.place).to_string(),
                    region: r.region.clone(),
                    latitude: r.latitude,
                    longitude: r.longitude,
                    time_zone: t.zones.get(r.zone).cloned().unwrap_or_default(),
                })
                .collect();
            if !found.is_empty() {
                out.extend(found);
                break;
            }
        }
    }
    out.truncate(20);
    out
}

// ---- sunrise and sunset --------------------------------------------------------------------

/// Sunrise and sunset on `date` at a place, by the usual sunrise equation (to within a minute
/// or two, which is what the Scheduler's sunrise and sunset events need to be checked against).
/// None near the poles when the sun doesn't rise or set that day.
pub fn sun_times(latitude: f64, longitude: f64, date: NaiveDate) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let rad = f64::to_radians;
    let days = (date - NaiveDate::from_ymd_opt(1970, 1, 1)?).num_days() as f64;
    // Days since noon on 1 January 2000, at the place's mean solar noon.
    let n = days - 10957.0;
    let j_star = n - longitude / 360.0;
    let m = (357.5291 + 0.98560028 * j_star).rem_euclid(360.0);
    let c = 1.9148 * rad(m).sin() + 0.02 * rad(2.0 * m).sin() + 0.0003 * rad(3.0 * m).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0);
    let transit = 2451545.0 + j_star + 0.0053 * rad(m).sin() - 0.0069 * rad(2.0 * lambda).sin();
    let decl = (rad(lambda).sin() * rad(23.4397).sin()).asin();
    let cos_w = (rad(-0.833).sin() - rad(latitude).sin() * decl.sin()) / (rad(latitude).cos() * decl.cos());
    if !(-1.0..=1.0).contains(&cos_w) {
        return None;
    }
    let w = cos_w.acos().to_degrees();
    let at = |jd: f64| Utc.timestamp_opt(((jd - 2440587.5) * 86400.0).round() as i64, 0).single();
    Some((at(transit - w / 360.0)?, at(transit + w / 360.0)?))
}

// ---- openComposer's own part ---------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Owner {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: String,
    /// The house's address, as it would go on a letter.
    #[serde(default)]
    pub address: String,
}

/// What openComposer keeps about a project that Director doesn't.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectNotes {
    #[serde(default)]
    pub owner: Owner,
    /// Free text for whoever works on the project next.
    #[serde(default)]
    pub notes: String,
    /// The town, as the postcode lookup named it (Director's own town name has no setter).
    #[serde(default)]
    pub town: String,
    /// What new dimmers and keypads get (lighting_defaults.rs).
    #[serde(default)]
    pub lighting: crate::lighting_defaults::LightingDefaults,
}

/// A safe file name for the project: its uuid, else the saved Director's id.
pub(crate) fn key(uuid: &str, director: &str) -> String {
    let ok = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok(uuid) {
        uuid.to_string()
    } else {
        let d: String = director.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
        format!("site-{d}")
    }
}

fn notes_path(app: &App, key: &str) -> std::path::PathBuf {
    app.paths.data.join("projects").join(format!("{key}.json"))
}

pub fn load_notes(app: &App, key: &str) -> ProjectNotes {
    std::fs::read(notes_path(app, key)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub(crate) fn save_notes(app: &App, key: &str, n: &ProjectNotes) -> AppResult<()> {
    let path = notes_path(app, key);
    let io = |e: std::io::Error| AppError::Other(format!("couldn't save the project's notes in {}: {e}", path.display()));
    std::fs::create_dir_all(path.parent().unwrap_or(&app.paths.data)).map_err(io)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(n).unwrap_or_default()).map_err(io)?;
    // Owner contact details: this computer's user only.
    crate::config::restrict(&tmp);
    std::fs::rename(&tmp, &path).map_err(io)
}

// ---- Director's part -----------------------------------------------------------------------

/// The text of `tag` in the project's root item data (the first `<itemdata>` of the project).
pub(crate) fn root_value(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find("<itemdata>")?;
    let end = start + xml[start..].find("</itemdata>")?;
    let data = &xml[start..end];
    let open = format!("<{tag}>");
    let i = data.find(&open)? + open.len();
    let j = i + data[i..].find(&format!("</{tag}>"))?;
    Some(unescape(&data[i..j]))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Director's location fields, as it stores them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct Location {
    pub postcode: String,
    pub latitude: String,
    pub longitude: String,
    pub time_zone: String,
    pub country_code: String,
    pub country_name: String,
    /// Director's own town name (Composer's), shown but not changed.
    pub city_name: String,
}

impl Location {
    pub fn from_xml(xml: &str) -> Self {
        let v = |t: &str| root_value(xml, t).unwrap_or_default();
        Self {
            postcode: v("zipcode"),
            latitude: v("latitude"),
            longitude: v("longitude"),
            time_zone: v("timezone"),
            country_code: v("country_code"),
            country_name: v("country_name"),
            city_name: v("city_name"),
        }
    }

    fn get(&self, f: LocationField) -> &str {
        match f {
            LocationField::Postcode => &self.postcode,
            LocationField::Latitude => &self.latitude,
            LocationField::Longitude => &self.longitude,
            LocationField::TimeZone => &self.time_zone,
            LocationField::Country => &self.country_code,
        }
    }
}

/// Today's sunrise and sunset for a location, in its own time zone.
fn sun_today(l: &Location) -> Value {
    let (Ok(lat), Ok(lon)) = (l.latitude.parse::<f64>(), l.longitude.parse::<f64>()) else { return Value::Null };
    let Ok(tz) = l.time_zone.parse::<chrono_tz::Tz>() else { return Value::Null };
    let today = Utc::now().with_timezone(&tz).date_naive();
    match sun_times(lat, lon, today) {
        Some((rise, set)) => json!({
            "date": today.to_string(),
            "sunrise": rise.with_timezone(&tz).format("%H:%M").to_string(),
            "sunset": set.with_timezone(&tz).format("%H:%M").to_string(),
        }),
        None => json!({ "date": today.to_string(), "sunrise": null, "sunset": null }),
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ProjectSettingsArgs {
    #[serde(default)]
    pub director: Option<String>,
}

/// The project's location (Director's), today's sunrise and sunset there, and the owner,
/// contact details and notes openComposer keeps.
pub async fn project_settings(app: &Arc<App>, a: ProjectSettingsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let location = Location::from_xml(&snap.xml);
    let k = key(&root_value(&snap.xml, "uuid").unwrap_or_default(), &s.id);
    let zone_ok = location.time_zone.parse::<chrono_tz::Tz>().is_ok();
    let sun = sun_today(&location);
    Ok(json!({
        "project": snap.project.name,
        "location": location,
        "sun": sun,
        "time_zone_known": zone_ok,
        "kept": load_notes(app, &k),
        "postcode_countries": POSTCODE_COUNTRIES,
        "countries": c4_ops::location::COUNTRIES.iter().map(|(c, n)| json!({ "code": c, "name": n })).collect::<Vec<_>>(),
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindPostcodeArgs {
    /// The ZIP or postcode, e.g. 29577, SW1A 1AA or M5V 3L9.
    pub postcode: String,
    /// A two-letter country code (US, CA, GB, AU, NZ); omit to look in all of them.
    #[serde(default)]
    pub country: Option<String>,
}

/// Look a postcode up in the built-in table: town, coordinates and a suggested time zone.
pub async fn find_postcode_action(a: FindPostcodeArgs) -> AppResult<Value> {
    let found = find_postcode(a.country.as_deref(), &a.postcode);
    let note = if found.is_empty() {
        format!("No place for “{}” in openComposer's postcode table ({}); enter the coordinates and time zone yourself.", a.postcode.trim(), POSTCODE_COUNTRIES.join(", "))
    } else {
        "The time zone is the nearest town's: near a zone's edge, check it.".into()
    };
    Ok(json!({ "places": found, "note": note }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SetProjectSettingsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Director's: the ZIP or postcode ("" clears it).
    #[serde(default)]
    pub postcode: Option<String>,
    /// Director's: decimal degrees, north positive.
    #[serde(default)]
    pub latitude: Option<String>,
    /// Director's: decimal degrees, east positive (the Americas are negative).
    #[serde(default)]
    pub longitude: Option<String>,
    /// Director's: an IANA zone name, e.g. America/New_York.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Director's: a two-letter country code.
    #[serde(default)]
    pub country: Option<String>,
    /// openComposer's: the town.
    #[serde(default)]
    pub town: Option<String>,
    /// openComposer's: the owner and their contact details (replaces them all).
    #[serde(default)]
    pub owner: Option<Owner>,
    /// openComposer's: notes about the project (replaces them).
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// The ops for the Director fields that change, or why one can't.
fn location_ops(now: &Location, a: &SetProjectSettingsArgs) -> Result<Vec<Op>, String> {
    let wanted = [
        (LocationField::Country, &a.country),
        (LocationField::Postcode, &a.postcode),
        (LocationField::Latitude, &a.latitude),
        (LocationField::Longitude, &a.longitude),
        (LocationField::TimeZone, &a.time_zone),
    ];
    let mut ops = vec![];
    for (field, value) in wanted {
        let Some(v) = value else { continue };
        let v = field.normalize(v)?;
        if field == LocationField::TimeZone && v.parse::<chrono_tz::Tz>().is_err() {
            return Err(format!("“{v}” isn't a time zone openComposer knows; use a name like America/New_York"));
        }
        let before = now.get(field);
        let same = match field {
            LocationField::Latitude | LocationField::Longitude => before.parse::<f64>().ok() == v.parse::<f64>().ok(),
            _ => before.eq_ignore_ascii_case(&v),
        };
        if !same {
            ops.push(Op::SetProjectLocation { field, value: v, before: Some(before.to_string()) });
        }
    }
    Ok(ops)
}

/// Save what openComposer keeps at once; propose the Director changes for approval.
pub async fn set_project_settings(app: &Arc<App>, a: SetProjectSettingsArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(true).await?;
    let now = Location::from_xml(&snap.xml);
    let ops = location_ops(&now, &a).map_err(AppError::Other)?;
    let k = key(&root_value(&snap.xml, "uuid").unwrap_or_default(), &s.id);
    let mut kept = load_notes(app, &k);
    let before = kept.clone();
    if let Some(t) = &a.town {
        kept.town = t.trim().to_string();
    }
    if let Some(o) = &a.owner {
        kept.owner = Owner { name: o.name.trim().into(), phone: o.phone.trim().into(), email: o.email.trim().into(), address: o.address.trim().into() };
    }
    if let Some(n) = &a.notes {
        kept.notes = n.trim_end().to_string();
    }
    let saved = kept != before;
    if saved {
        save_notes(app, &k, &kept)?;
    }
    let mut out = if ops.is_empty() {
        let said = if saved { "Saved on this computer; nothing to change on Director." } else { "Nothing changed." };
        json!({ "status": "unchanged", "message": said, "changes": [] })
    } else {
        outcome(&approvals::propose(app, a.director.as_deref(), ops, a.reason, source).await?)
    };
    out["saved"] = json!(saved);
    out["kept"] = json!(kept);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_finds_postcodes_the_way_people_type_them() {
        let us = find_postcode(Some("us"), "29577-1234");
        assert_eq!(us.len(), 1);
        assert_eq!((us[0].place.as_str(), us[0].region.as_str(), us[0].time_zone.as_str()), ("Myrtle Beach", "SC", "America/New_York"));
        assert!((us[0].latitude - 33.70).abs() < 0.01 && (us[0].longitude + 78.91).abs() < 0.01);
        assert_eq!(find_postcode(Some("US"), "79936")[0].time_zone, "America/Denver", "El Paso keeps mountain time");
        // The table has most lettered districts (SW1A) and the plain one (SW1) to fall back on.
        for (code, district) in [("SW1A 1AA", "SW1A"), ("sw1a1aa", "SW1A"), ("SW1", "SW1"), ("SW1X 7LY", "SW1X"), ("WC2F 9ZZ", "WC2")] {
            let gb = find_postcode(Some("GB"), code);
            assert_eq!(gb.first().map(|p| p.postcode.as_str()), Some(district), "{code}");
            assert_eq!(gb[0].time_zone, "Europe/London");
        }
        let ca = find_postcode(Some("CA"), "M5V 3L9");
        assert_eq!(ca[0].place, "Downtown Toronto");
        assert_eq!(ca[0].time_zone, "America/Toronto");
        assert!(find_postcode(None, "2000").iter().any(|p| p.country == "AU" && p.time_zone == "Australia/Sydney"));
        assert!(find_postcode(None, "ZZZZ9").is_empty());
    }

    #[test]
    fn sunrise_and_sunset_land_within_a_few_minutes() {
        // Myrtle Beach on the June solstice: about 06:07 and 20:30 EDT (10:07 and 00:30 UTC).
        let (rise, set) = sun_times(33.69, -78.89, NaiveDate::from_ymd_opt(2026, 6, 21).unwrap()).unwrap();
        let mins = |t: DateTime<Utc>| t.timestamp().rem_euclid(86400) / 60;
        assert!((mins(rise) - (10 * 60 + 7)).abs() <= 4, "{rise}");
        assert!((mins(set) - 30).abs() <= 4, "{set}");
        assert!(sun_times(78.2, 15.6, NaiveDate::from_ymd_opt(2026, 6, 21).unwrap()).is_none(), "midnight sun");
    }

    #[test]
    fn only_fields_that_change_are_proposed() {
        let now = Location { postcode: "".into(), latitude: "33.7".into(), longitude: "-78.89".into(), time_zone: "America/New_York".into(), country_code: "US".into(), ..Default::default() };
        let a = SetProjectSettingsArgs { postcode: Some("29577".into()), latitude: Some("33.700".into()), longitude: Some("-78.91".into()), time_zone: Some("America/New_York".into()), country: Some("us".into()), ..Default::default() };
        let ops = location_ops(&now, &a).unwrap();
        assert_eq!(ops.len(), 2, "{ops:?}");
        assert!(matches!(&ops[0], Op::SetProjectLocation { field: LocationField::Postcode, value, before: Some(b) } if value == "29577" && b.is_empty()));
        assert!(matches!(&ops[1], Op::SetProjectLocation { field: LocationField::Longitude, value, .. } if value == "-78.91"));
        let bad = SetProjectSettingsArgs { time_zone: Some("Mars/Olympus".into()), ..Default::default() };
        assert!(location_ops(&now, &bad).is_err());
    }

    #[test]
    fn the_root_items_data_is_read_and_unescaped() {
        let xml = "<items><item><id>1</id><itemdata><uuid>f2480717-903e</uuid><zipcode>29577</zipcode><latitude>33.7</latitude>\
            <city_name>Myrtle Beach &amp; Co</city_name></itemdata><subitems><item><itemdata><zipcode>x</zipcode></itemdata></item></subitems></item></items>";
        let l = Location::from_xml(xml);
        assert_eq!((l.postcode.as_str(), l.latitude.as_str(), l.city_name.as_str()), ("29577", "33.7", "Myrtle Beach & Co"));
        assert_eq!(l.time_zone, "", "nothing from a child's data");
        assert_eq!(key("f2480717-903e", "x"), "f2480717-903e");
        assert_eq!(key("../etc", "home/1"), "site-home1");
    }

    #[test]
    fn every_zone_in_the_table_is_one_chrono_knows() {
        let t = table();
        assert!(t.rows.len() > 40_000, "{}", t.rows.len());
        let zones: HashSet<&String> = t.zones.iter().collect();
        for z in zones {
            assert!(z.parse::<chrono_tz::Tz>().is_ok(), "{z}");
        }
    }
}
