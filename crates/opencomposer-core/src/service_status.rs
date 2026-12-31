//! Snap One service status: what Snap One's public status page says about the cloud services
//! the driver database, driver downloads and OS updates rely on. When one of those fails, the
//! status page usually says why, so the app shows it next to the failure instead of leaving
//! the person to wonder whether it's their network.
//!
//! Read-only and best effort: fetched on demand, at most every five minutes, with a short
//! timeout. When the page can't be read, nothing is shown. Settings turns it off.

use std::sync::Arc;
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::state::{App, AppError, AppResult};

pub const URL: &str = "https://status.snapone.com/api/v2/summary.json";
pub const PAGE: &str = "https://status.snapone.com";

/// A good answer is reused for five minutes; a failed read is retried after one, so a blip
/// doesn't hide the status for long and a dead page isn't asked on every click.
const FRESH: Duration = Duration::from_secs(300);
const RETRY: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Summary {
    /// none | minor | major | critical, as the page rates itself overall.
    pub indicator: String,
    /// The page's own sentence, e.g. "All Systems Operational".
    pub description: String,
    pub updated_at: String,
    pub url: String,
    /// Only the components that aren't operational.
    pub components: Vec<Component>,
    /// Incidents not yet resolved.
    pub incidents: Vec<Incident>,
    /// Maintenance in progress or scheduled.
    pub maintenances: Vec<Incident>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Component {
    pub name: String,
    pub group: Option<String>,
    /// degraded_performance | partial_outage | major_outage | under_maintenance
    pub status: String,
    /// The same in words: "degraded performance".
    pub status_text: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Incident {
    pub name: String,
    pub status: String,
    pub impact: String,
    pub url: String,
    /// When it began, or for maintenance when it's scheduled to.
    pub since: String,
    pub until: Option<String>,
    pub components: Vec<String>,
}

/// What a feature leans on at Snap One.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// The driver database and driver downloads.
    Drivers,
    /// Controller OS updates.
    Updates,
    /// Remote access to the controller.
    Remote,
    /// Sign-in and the customer and dealer sites.
    Account,
}

impl Area {
    /// Component names on the status page, as Snap One spells them.
    fn components(self) -> &'static [&'static str] {
        match self {
            Area::Drivers => &["Service: Control4 Drivers"],
            Area::Updates => &["OTA Update Server", "Service: Control4 Updates", "Service: Control4 Drivers"],
            Area::Remote => &["Remote Access Services", "Service: Control4 Access Anywhere"],
            Area::Account => &[
                "Service: Control4 APIs",
                "Website: customer.control4.com",
                "Website: dealer.control4.com",
                "Website: my.control4.com",
            ],
        }
    }
}

/// Which actions lean on Snap One's cloud, and for what. One list, read by every front end.
pub fn area_of(action: &str) -> Option<Area> {
    match action {
        "search_drivers" | "browse_drivers" | "download_drivers" | "install_driver" | "add_driver" | "update_driver"
        | "check_driver_updates" | "update_drivers" => Some(Area::Drivers),
        "os_updates" | "os_update_check" | "start_os_update" => Some(Area::Updates),
        _ => None,
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn words(status: &str) -> String {
    status.replace('_', " ")
}

/// Read the page's summary. None when it isn't the shape this expects.
pub fn parse(v: &Value) -> Option<Summary> {
    let status = v.get("status")?;
    let all = v.get("components").and_then(Value::as_array).cloned().unwrap_or_default();
    let name_of = |id: &str| all.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(id)).map(|c| s(c, "name"));
    let components = all
        .iter()
        .filter(|c| !c.get("group").and_then(Value::as_bool).unwrap_or(false))
        .filter(|c| !matches!(c.get("status").and_then(Value::as_str), Some("operational") | None))
        .map(|c| Component {
            name: s(c, "name"),
            group: c.get("group_id").and_then(Value::as_str).and_then(name_of),
            status: s(c, "status"),
            status_text: words(&s(c, "status")),
        })
        .collect();
    let incident = |i: &Value, since: &str, until: Option<&str>| Incident {
        name: s(i, "name"),
        status: s(i, "status"),
        impact: s(i, "impact"),
        url: s(i, "shortlink"),
        since: s(i, since),
        until: until.map(|u| s(i, u)).filter(|u| !u.is_empty()),
        components: i
            .get("components")
            .and_then(Value::as_array)
            .map(|cs| cs.iter().map(|c| s(c, "name")).filter(|n| !n.is_empty()).collect())
            .unwrap_or_default(),
    };
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let incidents = list("incidents")
        .iter()
        .filter(|i| !matches!(i.get("status").and_then(Value::as_str), Some("resolved" | "postmortem")))
        .map(|i| incident(i, "started_at", None))
        .collect();
    let maintenances = list("scheduled_maintenances")
        .iter()
        .filter(|i| !matches!(i.get("status").and_then(Value::as_str), Some("completed")))
        .map(|i| incident(i, "scheduled_for", Some("scheduled_until")))
        .collect();
    Some(Summary {
        indicator: s(status, "indicator"),
        description: s(status, "description"),
        updated_at: v.get("page").map(|p| s(p, "updated_at")).unwrap_or_default(),
        url: v.get("page").map(|p| s(p, "url")).filter(|u| !u.is_empty()).unwrap_or_else(|| PAGE.to_string()),
        components,
        incidents,
        maintenances,
    })
}

/// One sentence per thing Snap One reports about what `area` leans on; empty when all is clear.
pub fn notes(sum: &Summary, area: Area) -> Vec<String> {
    let names = area.components();
    let touches = |cs: &[String]| cs.iter().any(|c| names.contains(&c.as_str()));
    let mut out: Vec<String> =
        sum.components.iter().filter(|c| names.contains(&c.name.as_str())).map(|c| format!("Snap One reports {}: {}", c.name, c.status_text)).collect();
    for i in sum.incidents.iter().filter(|i| touches(&i.components[..])) {
        out.push(format!("Snap One reports an incident: {} ({})", i.name, words(&i.status)));
    }
    for m in sum.maintenances.iter().filter(|m| m.status == "in_progress" && touches(&m.components[..])) {
        out.push(format!("Snap One has maintenance under way: {}", m.name));
    }
    out
}

struct Cache {
    at: Instant,
    got: Option<Summary>,
}

/// Held across the fetch, so callers that arrive together share one request.
static CACHE: tokio::sync::Mutex<Option<Cache>> = tokio::sync::Mutex::const_new(None);

fn enabled(app: &App) -> bool {
    app.config().service_status
}

async fn fetch(app: &App) -> Option<Summary> {
    let r = app.http.get(URL).timeout(TIMEOUT).send().await.ok()?.error_for_status().ok()?;
    parse(&r.json::<Value>().await.ok()?)
}

/// The summary, from the cache when it's fresh. None when turned off or unreadable.
pub async fn get(app: &App) -> Option<Summary> {
    if !enabled(app) {
        return None;
    }
    let mut c = CACHE.lock().await;
    if let Some(c) = c.as_ref() {
        let ttl = if c.got.is_some() { FRESH } else { RETRY };
        if c.at.elapsed() < ttl {
            return c.got.clone();
        }
    }
    let got = fetch(app).await;
    *c = Some(Cache { at: Instant::now(), got: got.clone() });
    got
}

/// What's already known, without asking: for a result that worked, where a fetch would only
/// slow it down.
async fn known(app: &App) -> Option<Summary> {
    if !enabled(app) {
        return None;
    }
    CACHE.lock().await.as_ref().filter(|c| c.at.elapsed() < FRESH).and_then(|c| c.got.clone())
}

/// Add Snap One's word to a tool's result, for an assistant that can't see the app's own note
/// (the UI shows `ServiceNote` beside these actions instead): on a failure, at the end of the
/// error, asking the page if need be; on success, as `service_status`, from what's already known.
pub async fn noted(app: &App, action: &str, r: AppResult<Value>) -> AppResult<Value> {
    let Some(area) = area_of(action) else { return r };
    match r {
        Ok(mut v) => {
            if let (Some(sum), Value::Object(m)) = (known(app).await, &mut v) {
                let n = notes(&sum, area);
                if !n.is_empty() {
                    m.insert("service_status".into(), json!(n));
                }
            }
            Ok(v)
        }
        Err(e) => {
            let n = match get(app).await {
                Some(sum) => notes(&sum, area),
                None => vec![],
            };
            if n.is_empty() || matches!(e, AppError::NoIdentity | AppError::NoDirector | AppError::UnknownDirector(_) | AppError::ReadOnly(_)) {
                Err(e)
            } else {
                Err(AppError::Other(format!("{}. {}", e.to_string().trim_end_matches('.'), n.join(". "))))
            }
        }
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StatusArgs {
    /// Only what this area leans on, as sentences in `notes`: drivers, updates, remote or account.
    #[serde(default)]
    pub area: Option<Area>,
}

/// Snap One service status, for Settings, the MCP and the notes beside cloud-backed actions.
pub async fn status(app: &Arc<App>, a: StatusArgs) -> AppResult<Value> {
    if !enabled(app) {
        return Ok(json!({ "enabled": false, "page": PAGE }));
    }
    let Some(sum) = get(app).await else {
        return Ok(json!({ "enabled": true, "available": false, "page": PAGE }));
    };
    let mut out = json!({ "enabled": true, "available": true, "page": PAGE, "summary": sum });
    if let Some(area) = a.area {
        out["notes"] = json!(notes(&sum, area));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written for these tests in the page's shape, not a copy of a real answer.
    const FIXTURE: &str = include_str!("service_status_fixture.json");

    fn fixture() -> Summary {
        parse(&serde_json::from_str(FIXTURE).unwrap()).unwrap()
    }

    #[test]
    fn only_what_isnt_operational_is_kept() {
        let s = fixture();
        assert_eq!(s.indicator, "minor");
        assert_eq!(s.description, "Partially Degraded Service");
        let names: Vec<&str> = s.components.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["OTA Update Server", "Service: Control4 Drivers"]);
        assert_eq!(s.components[0].group.as_deref(), Some("Example Health"));
        assert_eq!(s.components[0].status_text, "degraded performance");
        assert_eq!(s.incidents.len(), 1, "a resolved incident is left out");
        assert_eq!(s.maintenances.len(), 1, "a completed maintenance is left out");
        assert_eq!(s.maintenances[0].until.as_deref(), Some("2026-12-31T06:00:00.000-07:00"));
    }

    #[test]
    fn notes_name_what_an_area_leans_on() {
        let s = fixture();
        assert_eq!(
            notes(&s, Area::Updates),
            [
                "Snap One reports OTA Update Server: degraded performance",
                "Snap One reports Service: Control4 Drivers: partial outage",
                "Snap One reports an incident: Slow driver downloads (investigating)",
            ]
        );
        assert_eq!(
            notes(&s, Area::Drivers),
            ["Snap One reports Service: Control4 Drivers: partial outage", "Snap One reports an incident: Slow driver downloads (investigating)"]
        );
        assert_eq!(notes(&s, Area::Remote), ["Snap One has maintenance under way: Remote access upgrade"]);
        assert!(notes(&s, Area::Account).is_empty());
    }

    #[test]
    fn all_clear_says_nothing() {
        let v = json!({
            "page": { "url": "https://status.example.org", "updated_at": "2026-12-30T10:00:00Z" },
            "status": { "indicator": "none", "description": "All Systems Operational" },
            "components": [{ "id": "a", "name": "OTA Update Server", "status": "operational", "group": false }],
            "incidents": [],
            "scheduled_maintenances": []
        });
        let s = parse(&v).unwrap();
        assert!(s.components.is_empty());
        for a in [Area::Drivers, Area::Updates, Area::Remote, Area::Account] {
            assert!(notes(&s, a).is_empty());
        }
        assert!(parse(&json!({ "nothing": "here" })).is_none(), "another shape isn't read as all clear");
    }

    #[test]
    fn cloud_actions_have_an_area() {
        assert_eq!(area_of("search_drivers"), Some(Area::Drivers));
        assert_eq!(area_of("update_drivers"), Some(Area::Drivers));
        assert_eq!(area_of("start_os_update"), Some(Area::Updates));
        assert_eq!(area_of("project_overview"), None);
    }
}
