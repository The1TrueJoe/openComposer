//! Controller OS updates: Control4's update catalog, and the Update Manager agent that installs
//! a release.
//!
//! Two anonymous SOAP services with one WSDL: `Updates2x` lists releases up to 3.4.3,
//! `Updates2x-experience` 4.0–4.3. `X.Y.Z.B-res` is a controller release, `X.Y.Z.B-res+Composer`
//! the matching Composer and management set. `GetPackagesByVersion` returns every `.deb` of a
//! release for every model (`Device`: `ea1`, `ts-t4-tabletop8`…), and an empty list from the
//! catalog that didn't list it.
//!
//! The agent does the update itself: `START_UPDATE` names a release and its catalog, and the
//! controller fetches and installs it on every device not already on it, then reboots them.
//! It answers in `<updateagent>` events, not in the reply. This module builds the calls and
//! reads the events; `Director` sends them. The agent's other reads and its progress events are
//! in [`manager`]. The Driver Update agent's calls, which make devices pick up a newer driver
//! file, are in [`driver_update`].

pub mod driver_update;
pub mod manager;

use std::collections::BTreeMap;

use serde::Serialize;

use control4_soap::devicecommand::DeviceCommand;
use control4_soap::soap::Call;

use c4_dialect::Version;
use c4_project::Project;

pub const ENDPOINT: &str = "https://services.control4.com/Updates2x/v2_0/Updates.asmx";
pub const ENDPOINT_EXPERIENCE: &str = "https://services.control4.com/Updates2x-experience/v2_0/Updates.asmx";
/// Tried last by the management-set fetcher; never seen answering.
pub const ENDPOINT_BETA: &str = "https://services.control4.com/Updates2x-external/v2_0/Updates.asmx";
pub const NAMESPACE: &str = "http://services.control4.com/updates/v2_0/";

/// The catalogs with controller releases, newest first, with the label a release is shown with.
pub const CONTROLLER_CATALOGS: [(&str, &str); 2] = [("experience", ENDPOINT_EXPERIENCE), ("release", ENDPOINT)];

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("Control4's update catalog unreachable: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Control4's update catalog refused {op}: {message}")]
    Fault { op: String, message: String },
    #[error("Control4's update catalog answered {op} with unreadable XML: {message}")]
    Parse { op: String, message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseKind {
    Controller,
    Composer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// As the catalog lists it; ask for packages by this.
    pub name: String,
    pub version: Version,
    pub kind: ReleaseKind,
}

impl Release {
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        let kind = if name.ends_with("+Composer") { ReleaseKind::Composer } else { ReleaseKind::Controller };
        Some(Self { name: name.to_string(), version: Version::parse(name)?, kind })
    }
}

/// The controller releases in `names`, newest first. The current release stays: devices that
/// lag behind the controller (a touch screen left on 3.4.3) are brought up to it with it.
pub fn controller_releases(names: &[String]) -> Vec<Release> {
    let mut out: Vec<Release> = names.iter().filter_map(|n| Release::parse(n)).filter(|r| r.kind == ReleaseKind::Controller).collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.version));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The newest release of either kind: shows when Control4 lists a version whose controller
/// packages these catalogs don't carry (2026.x appears only as `+Composer`).
pub fn newest(names: &[String]) -> Option<Release> {
    names.iter().filter_map(|n| Release::parse(n)).max_by_key(|r| r.version)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub size: u64,
    /// The model it's for: `ea1`, `core5`…
    pub device: String,
    /// The SoC family: `ce5300`, `imx8mq-core`…
    pub platform: String,
    pub url: String,
    /// MD5, lowercase hex; empty when the catalog gives none.
    pub checksum: String,
}

/// What a release installs on one model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceSummary {
    pub device: String,
    pub platform: String,
    pub packages: usize,
    pub bytes: u64,
}

pub fn summarize(packages: &[Package]) -> Vec<DeviceSummary> {
    let mut by: std::collections::BTreeMap<&str, DeviceSummary> = Default::default();
    for p in packages {
        let s = by.entry(&p.device).or_insert_with(|| DeviceSummary {
            device: p.device.clone(),
            platform: p.platform.clone(),
            packages: 0,
            bytes: 0,
        });
        s.packages += 1;
        s.bytes += p.size;
    }
    by.into_values().collect()
}

pub const AGENT_DRIVER: &str = "control4_agent_updatemanager.c4i";

/// The Update Manager agent in this project, matched by its driver file.
pub fn find_agent(p: &Project) -> Option<u32> {
    p.items.values().find(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(AGENT_DRIVER))).map(|i| i.id)
}

/// Asks the agent for one `device_status` event per device. Async, as Composer sends it.
pub fn status_call(agent: u32) -> Call {
    let data = DeviceCommand::new("GET_DEVICES_STATUS");
    Call::new("SendToDeviceAsync").num("iddevice", agent).xml("data", data)
}

/// Starts the update. `EMAIL` is sent empty, as Composer does.
pub fn start_call(agent: u32, release: &str, catalog: &str) -> Call {
    let data = DeviceCommand::new("START_UPDATE").param("EMAIL", "STRING", "").param("VERSION", "STRING", release).param("URL", "STRING", catalog);
    Call::new("SendToDeviceAsync").num("iddevice", agent).xml("data", data)
}

/// Asks the agent whether the system can move to `release` (Composer's pre-flight before an
/// update): it answers with one `update_evaluation_result` event. Changes nothing. Untested: no
/// controller has answered it yet.
pub fn evaluate_call(agent: u32, release: &str, catalog: &str) -> Call {
    let data = DeviceCommand::new("EVALUATE_TARGET_VERSION").param("URL", "STRING", catalog).param("TARGET_VERSION", "STRING", release);
    Call::new("SendToDeviceAsync").num("iddevice", agent).xml("data", data)
}

/// Cancels an update that is waiting to start. Untested.
pub fn cancel_call(agent: u32) -> Call {
    let data = DeviceCommand::new("CANCEL_PENDING_UPDATE");
    Call::new("SendToDeviceAsync").num("iddevice", agent).xml("data", data)
}

/// The agent's answer to [`evaluate_call`]: whether the system can update, and each check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Evaluation {
    pub status: String,
    /// `overall_result`: whether the system can move to the release.
    pub can_update: Option<bool>,
    pub total_tests: Option<u32>,
    pub tests: Vec<EvaluationTest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EvaluationTest {
    /// `system-test`, `invalid-zigbee` or `driver`.
    pub kind: String,
    pub title: String,
    pub passed: bool,
    pub message: String,
    /// Drivers the release doesn't allow, which block it.
    pub disallowed_drivers: Vec<DisallowedDriver>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DisallowedDriver {
    pub file: String,
    pub location: String,
    pub name: String,
    pub device: Option<u32>,
}

/// An `update_evaluation_result` event's `<updateagent>` (its `xml` param), read.
pub fn parse_evaluation(xml: &str) -> Option<Evaluation> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.descendants().find(|n| n.has_tag_name("updateagent"))?;
    let text = |n: roxmltree::Node, name: &str| n.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).unwrap_or_default().trim().to_string();
    let truth = |t: String| match t.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    };
    let tests = root
        .children()
        .find(|c| c.has_tag_name("test_results"))
        .map(|r| {
            r.children()
                .filter(|t| t.is_element())
                .map(|t| EvaluationTest {
                    kind: text(t, "type"),
                    title: text(t, "title"),
                    passed: truth(text(t, "result")).unwrap_or(false),
                    message: text(t, "message"),
                    disallowed_drivers: t
                        .descendants()
                        .filter(|d| d.is_element() && d.children().any(|c| c.has_tag_name("device_filename")))
                        .map(|d| DisallowedDriver {
                            file: text(d, "device_filename"),
                            location: text(d, "device_location"),
                            name: text(d, "device_name"),
                            device: text(d, "device_id").parse().ok(),
                        })
                        .collect(),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Evaluation { status: text(root, "status"), can_update: truth(text(root, "overall_result")), total_tests: text(root, "total_tests").parse().ok(), tests })
}

/// One device as the agent reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceStatus {
    pub id: u32,
    /// The catalog's model name: `ca10`, `ts-t4-tabletop8`…
    pub model: String,
    pub address: String,
    pub version: String,
    pub online: bool,
    /// `Idle`, `Downloading`, `Updating`…
    pub state: String,
    /// Why it failed, when `state` is `Failed`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub failed: String,
    /// Packages updated so far of `total`, and bytes fetched of `total_bytes`, while updating.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retrieved_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

impl DeviceStatus {
    /// From a `device_status` event's fields (see the Director client's `ui_events::parse_ui_message`).
    pub fn from_params(p: &BTreeMap<String, String>) -> Option<Self> {
        let get = |k: &str| p.get(k).cloned().unwrap_or_default();
        Some(Self {
            id: get("deviceid").parse().ok()?,
            model: get("devicetype"),
            address: get("address"),
            version: get("version"),
            online: get("online") == "1",
            state: get("devicestate"),
            failed: get("failedinfo"),
            updated: get("updated").parse().ok(),
            total: get("total").parse().ok(),
            retrieved_bytes: get("retrievedsize").parse().ok(),
            total_bytes: get("totalsize").parse().ok(),
        })
    }

    /// Whether installing `release` would change this device.
    pub fn changes_with(&self, release: &Release) -> bool {
        Version::parse(&self.version) != Some(release.version)
    }
}

pub fn envelope(op: &str, fields: &[(&str, &str)]) -> String {
    let inner: String = fields.iter().map(|(k, v)| format!("<{k}>{}</{k}>", control4_soap::xml::escape(v))).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">\
         <soap:Body><{op} xmlns=\"{NAMESPACE}\">{inner}</{op}></soap:Body></soap:Envelope>"
    )
}

fn parse_doc<'a>(op: &str, xml: &'a str) -> Result<roxmltree::Document<'a>, CatalogError> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| CatalogError::Parse { op: op.into(), message: e.to_string() })?;
    if let Some(fault) = doc.descendants().find(|n| n.tag_name().name() == "Fault") {
        let message = fault.descendants().find(|n| n.tag_name().name() == "faultstring").and_then(|n| n.text()).unwrap_or("no reason given");
        return Err(CatalogError::Fault { op: op.into(), message: message.trim().to_string() });
    }
    Ok(doc)
}

/// The `<string>` items of `GetVersions`.
pub fn parse_strings(op: &str, xml: &str) -> Result<Vec<String>, CatalogError> {
    let doc = parse_doc(op, xml)?;
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "string")
        .filter_map(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect())
}

pub fn parse_packages(op: &str, xml: &str) -> Result<Vec<Package>, CatalogError> {
    let doc = parse_doc(op, xml)?;
    let field = |n: roxmltree::Node, tag: &str| {
        n.children().find(|c| c.tag_name().name() == tag).and_then(|c| c.text()).unwrap_or_default().trim().to_string()
    };
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "Package")
        .map(|n| Package {
            name: field(n, "Name"),
            size: field(n, "Size").parse().unwrap_or(0),
            device: field(n, "Device"),
            platform: field(n, "Platform"),
            url: https_url(&field(n, "Url")),
            checksum: field(n, "Checksum").to_ascii_lowercase(),
        })
        .collect())
}

/// The catalog lists `http://` URLs; the same host serves HTTPS.
pub fn https_url(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// One catalog endpoint.
#[derive(Clone, Debug)]
pub struct Catalog {
    http: reqwest::Client,
    endpoint: String,
}

impl Catalog {
    pub fn at(http: reqwest::Client, endpoint: &str) -> Self {
        Self { http, endpoint: endpoint.to_string() }
    }

    async fn call(&self, op: &str, fields: &[(&str, &str)]) -> Result<String, CatalogError> {
        let resp = self
            .http
            .post(&self.endpoint)
            .header("Content-Type", "text/xml; charset=utf-8")
            .header("SOAPAction", format!("\"{NAMESPACE}{op}\""))
            .body(envelope(op, fields))
            .send()
            .await?;
        // A SOAP fault comes as HTTP 500 with a readable body.
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() && !body.contains("Fault>") {
            return Err(CatalogError::Fault { op: op.into(), message: format!("HTTP {status}") });
        }
        Ok(body)
    }

    /// Releases offered to a controller on `current`: newer ones and other builds of it.
    pub async fn versions(&self, current: &str) -> Result<Vec<String>, CatalogError> {
        parse_strings("GetVersions", &self.call("GetVersions", &[("currentVersion", current)]).await?)
    }

    pub async fn packages(&self, release: &str) -> Result<Vec<Package>, CatalogError> {
        parse_packages("GetPackagesByVersion", &self.call("GetPackagesByVersion", &[("version", release)]).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: &str = "<?xml version=\"1.0\"?><soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body>";

    #[test]
    fn envelope_is_in_the_services_namespace() {
        let e = envelope("GetVersions", &[("currentVersion", "3.3.3.660628-res")]);
        assert!(e.contains("<GetVersions xmlns=\"http://services.control4.com/updates/v2_0/\"><currentVersion>3.3.3.660628-res</currentVersion>"));
    }

    #[test]
    fn controller_releases_only() {
        // Names as GetVersions returned them for 3.3.3.
        let xml = format!(
            "{ENV}<GetVersionsResponse xmlns=\"{NAMESPACE}\"><GetVersionsResult><string>2026.9.16.642-res+Composer</string>\
             <string>3.4.3.757764-res+Composer</string><string>3.4.3.741643-res</string><string>3.4.2.709259-res</string>\
             <string>3.3.3.660628-res</string></GetVersionsResult></GetVersionsResponse></soap:Body></soap:Envelope>"
        );
        let list = parse_strings("GetVersions", &xml).unwrap();
        let names: Vec<_> = controller_releases(&list).into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["3.4.3.741643-res", "3.4.2.709259-res", "3.3.3.660628-res"]);
        assert_eq!(newest(&list).unwrap().name, "2026.9.16.642-res+Composer");
    }

    #[test]
    fn start_update_as_composer_sends_it() {
        let xml = start_call(100200, "4.2.1.757028-res", ENDPOINT_EXPERIENCE).encode(true);
        assert!(xml.contains(r#"name="SendToDeviceAsync""#) && xml.contains(">100200<"), "{xml}");
        assert!(xml.contains("<command>START_UPDATE</command>"), "{xml}");
        assert!(xml.contains(r#"<name>VERSION</name><value type="STRING"><static>4.2.1.757028-res</static>"#), "{xml}");
        assert!(roxmltree::Document::parse(&xml).is_ok(), "{xml}");
    }

    #[test]
    fn pre_flight_and_cancel_as_composer_sends_them() {
        let xml = evaluate_call(100200, "4.2.1.757028-res", ENDPOINT_EXPERIENCE).encode(true);
        assert!(xml.contains("<command>EVALUATE_TARGET_VERSION</command>"), "{xml}");
        assert!(xml.contains(r#"<name>TARGET_VERSION</name><value type="STRING"><static>4.2.1.757028-res</static>"#), "{xml}");
        assert!(xml.contains("<name>URL</name>"), "{xml}");
        let c = cancel_call(100200).encode(true);
        assert!(c.contains("<command>CANCEL_PENDING_UPDATE</command>") && c.contains(r#"name="SendToDeviceAsync""#), "{c}");
    }

    #[test]
    fn reads_an_evaluation() {
        let xml = "<updateagent><status>update_evaluation_result</status><overall_result>false</overall_result><total_tests>2</total_tests><test_results><test><type>system-test</type><title>Disk space</title><result>true</result><message/></test><test><type>driver</type><title>Drivers</title><result>false</result><message>Some drivers aren't allowed</message><test_data><disallowed_drivers><disallowed_drivers_element><device_filename>old.c4i</device_filename><device_location>Living Room</device_location><device_name>Old TV</device_name><device_id>209</device_id></disallowed_drivers_element></disallowed_drivers></test_data></test></test_results></updateagent>";
        let e = parse_evaluation(xml).unwrap();
        assert_eq!((e.can_update, e.total_tests, e.tests.len()), (Some(false), Some(2), 2));
        assert!(e.tests[0].passed && !e.tests[1].passed);
        assert_eq!(e.tests[1].disallowed_drivers, vec![DisallowedDriver { file: "old.c4i".into(), location: "Living Room".into(), name: "Old TV".into(), device: Some(209) }]);
        assert!(e.tests[0].disallowed_drivers.is_empty());
    }

    #[test]
    fn device_status_and_what_a_release_changes() {
        // A touch screen left behind the controller.
        let p: BTreeMap<String, String> = [
            ("deviceid", "52"),
            ("devicetype", "ts-t4-tabletop8"),
            ("address", "192.168.1.60"),
            ("version", "3.4.3.727848-res"),
            ("online", "1"),
            ("devicestate", "Idle"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let d = DeviceStatus::from_params(&p).unwrap();
        assert_eq!((d.id, d.model.as_str(), d.online), (52, "ts-t4-tabletop8", true));
        assert!(d.changes_with(&Release::parse("4.2.1.757028-res").unwrap()));
        assert!(!d.changes_with(&Release::parse("3.4.3.727848-res").unwrap()));
    }

    #[test]
    fn packages_by_model() {
        let pkg = |dev: &str, size: u32| {
            format!("<Package><Name>glibc</Name><Size>{size}</Size><Device>{dev}</Device><Url>http://update2.control4.com/x.deb</Url><Checksum>6AFD</Checksum><Platform>ce5300</Platform></Package>")
        };
        let xml = format!("{ENV}<GetPackagesByVersionResponse xmlns=\"{NAMESPACE}\"><GetPackagesByVersionResult>{}{}{}</GetPackagesByVersionResult></GetPackagesByVersionResponse></soap:Body></soap:Envelope>", pkg("ea1", 10), pkg("ea1", 5), pkg("ea5", 1));
        let p = parse_packages("GetPackagesByVersion", &xml).unwrap();
        assert_eq!((p[0].url.as_str(), p[0].checksum.as_str()), ("https://update2.control4.com/x.deb", "6afd"));
        let s = summarize(&p);
        assert_eq!((s[0].device.as_str(), s[0].packages, s[0].bytes), ("ea1", 2, 15));
        assert_eq!(s[1].device, "ea5");
    }

    #[test]
    fn faults_are_errors() {
        let fault = format!("{ENV}<soap:Fault><faultstring>Server did not recognize the value of HTTP Header SOAPAction.</faultstring></soap:Fault></soap:Body></soap:Envelope>");
        assert!(matches!(parse_strings("GetVersions", &fault), Err(CatalogError::Fault { .. })));
        assert!(matches!(parse_strings("GetVersions", "not xml"), Err(CatalogError::Parse { .. })));
    }
}
