//! What can be done to a Director, as typed async functions.
//!
//! Both the MCP server (`mcp.rs`) and the UI (`commands.rs`) call these, so a change
//! proposed from Claude Code, the in-app agent or a button in the app takes the same
//! path. Writes never touch the Director directly: they build [`Op`]s and hand them to
//! [`approvals::propose`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use c4_ops::diff::{DiffOptions, diff};
use c4_director::ZigbeeQuery;
use c4_ops::Op;
use c4_project::Project;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::approvals::{self, Approval, Status};
use crate::backups;
use crate::state::{App, AppError, AppResult};
use crate::views;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DirectorArg {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Text to match against item names, driver file names and room names.
    pub query: String,
    /// Restrict to one kind: site, building, floor, room, device, proxy, agent.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ItemArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Item id (from the overview or find_items).
    pub id: u32,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ConnectionsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only this device (and its proxies).
    #[serde(default)]
    pub device: Option<u32>,
    /// Only connections of this class, e.g. HDMI, IR_OUT, STEREO, AUDIO_SELECTION.
    #[serde(default)]
    pub class: Option<String>,
    /// Only connections that are not connected to anything.
    #[serde(default)]
    pub unconnected_only: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ProgrammingArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only events of this device or agent.
    #[serde(default)]
    pub device: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct VariablesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only this item's variables (100001 is the project's own, the Variables agent).
    #[serde(default)]
    pub device: Option<u32>,
    /// Include variables drivers mark hidden.
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SddpArgs {
    /// How long to listen, 1–15 seconds (default 4).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// SDDP type pattern to search for (default `*`, everything).
    #[serde(default)]
    pub pattern: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RelayInitArgs {
    /// Where enrolled controllers will dial the relay: its public host name or address, with
    /// `:port` if not 1194 (TCP).
    pub public_host: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RelayDirectorArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Why, shown on the approval card.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ReachArgs {
    /// An address to check, `host` or `host:port` as a Director's address is written (5021 when
    /// no port is given). Omit to check a saved Director instead.
    #[serde(default)]
    pub host: Option<String>,
    /// Where that controller's web API is, when it isn't on the same host at 443 (a forwarded
    /// Director). Only with `host`.
    #[serde(default)]
    pub web_api_addr: Option<String>,
    /// A saved Director (id, name or host) to check at its saved addresses; omit both this and
    /// `host` for the active one.
    #[serde(default)]
    pub director: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ZigbeeArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// server, mesh, nodes or zaps
    pub query: ZigbeeQuery,
    /// The controller (device id) whose mesh to ask; omit for the Director's own. Each
    /// controller running a Zigbee server has its own mesh; zigbee_overview lists them.
    #[serde(default)]
    pub server: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ZigbeeOverviewArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only this controller's mesh (device id); omit for every mesh in the project.
    #[serde(default)]
    pub server: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DriverSearchArgs {
    /// Free text: manufacturer, model, driver name…
    #[serde(default)]
    pub text: String,
    /// Exact SDDP search type (from a discovered device) instead of text.
    #[serde(default)]
    pub search_type: Option<String>,
    /// Maximum results (default 20, max 100).
    #[serde(default)]
    pub rows: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RegistryDriverArgs {
    /// The open-registry driver id, from a search result's `id` (e.g. AirGradient_LocalAPI).
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CompareArgs {
    /// `live`, `live:<director>`, or `backup:<file name in the library>`.
    pub from: String,
    /// Same forms as `from`.
    pub to: String,
    /// Include runtime churn (variable values, online status, discovered IPs).
    #[serde(default)]
    pub runtime: bool,
    /// Return only the counts and possible matches across changed IDs.
    #[serde(default)]
    pub summary_only: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A read-only c4soap method (must start with Get or Is), e.g. GetVariablesByDevice.
    pub method: String,
    /// Parameters by name; numbers are sent as number, booleans as bool, rest as string.
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProposeArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The changes, applied in order as one approval.
    pub ops: Vec<Op>,
    /// One sentence shown to the person approving: why these changes.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DriverArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Driver file name, e.g. roku.c4z
    pub filename: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InstallDriverArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Driver file name to install, e.g. sony_strdn840.c4z
    pub filename: String,
    /// Where to take the file from: `path:<absolute path on this computer>`,
    /// `backup:<file in the library>`, `director:<another Director>`, or `online`
    /// (Control4's driver database, checked against its md5).
    pub from: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IdentifyArgs {
    /// For an SDDP device: its **USN** — the `uuid` of the matching entry under `network_status`
    /// → `discovered` (format `<Type>-<Host>`, e.g. `openhc:speakerpoint-speakerpoint-000fff18b81b`).
    /// The Director resolves the USN to the dial address. Do NOT pass a bare IP here — the Director
    /// can't resolve it and the device stays offline (it's rejected before it reaches the Director).
    pub address: String,
    /// SDDP search type, e.g. Denon:AVR-X2100W (the discovered entry's `device_type`).
    pub search_type: String,
    /// 1 = IP/SDDP (default), 3 = Zigbee.
    #[serde(default)]
    pub address_type: Option<u32>,
    /// Network binding id; defaults to the driver's declared one (usually 6001).
    #[serde(default)]
    pub binding: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddDriverArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Room to put the device in.
    pub room: u32,
    /// Driver file name, e.g. receiver_Denon_AVR-X2100W_serial_ip.c4i
    pub filename: String,
    /// Name for the new device (defaults to the driver's name).
    #[serde(default)]
    pub name: Option<String>,
    /// Also identify it on the network in the same approval.
    #[serde(default)]
    pub identify: Option<IdentifyArgs>,
    /// Where to take the file from when the controller lacks it, as search_drivers'
    /// `install_from` gives it: `registry:<id>` (Open C4 Drivers) or `online` (Control4). Omit
    /// to look in the library, other Directors, then Control4's database.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportDriverArgs {
    /// Absolute path of a .c4z or .c4i on this computer.
    pub path: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema, serde::Serialize)]
pub struct UiShowArgs {
    /// home, design, programming, drivers, system, network, cameras, backups, agent, reports,
    /// history or settings. Old names still work (activity opens history).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// Select this item in the project tree (opens Design).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    /// With `item`, the inspector tab: properties, navigator (rooms), channels (tuners), connections,
    /// network, variables, events, documentation (the driver's own) or lua (its output and console).
    /// With `view`, a page tab: programming (editor, live), drivers (mine, search, library, updates,
    /// develop), system (overview, processes, maintenance, services, logs, network, software, kernel,
    /// doctor, project, update, files, terminal), network (project, sddp, scan, speed, wifi, mqtt, zigbee, zwave,
    /// terminal), history (changes, calls) or settings (directors, setup, takeover, appearance,
    /// shortcuts, agent, mcp, updates, service-status, speed-test, server, help).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    /// Open the approvals drawer.
    #[serde(default)]
    pub approvals: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadBackupArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// File name in the backup library (see list_backups) or an absolute path.
    pub backup: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub fn list_directors(app: &App, connected: &[String]) -> Value {
    let c = app.config();
    json!({
        "active": c.active_director,
        "directors": c.directors.iter().map(|d| json!({
            "id": d.id, "name": d.name, "host": d.host, "mode": d.mode,
            "connected": connected.contains(&d.id),
        })).collect::<Vec<_>>(),
    })
}

pub async fn director_info(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let saved = app.resolve_director(Some(&s.id))?;
    Ok(json!({ "id": s.id, "mode": saved.mode, "info": s.director.info }))
}

pub async fn overview(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    Ok(views::overview(&s.snapshot(false).await?.project))
}

pub async fn tree(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    Ok(json!({ "tree": views::tree(&snap.project), "project": snap.project.name }))
}

pub async fn find_items(app: &Arc<App>, a: FindArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    Ok(views::find(&s.snapshot(false).await?.project, &a.query, a.kind.as_deref()))
}

pub async fn get_item(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, mut cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    cat = s.with_live_events(cat, &snap.project, [a.id]).await;
    // Connections its driver adds at runtime aren't in the catalog; Director lists them.
    if let Ok(live) = s.director.live_connections(a.id).await {
        if live.iter().any(|c| !cat.devices.get(&a.id).is_some_and(|d| d.connections.iter().any(|k| k.id == c.id))) {
            let mut merged = (*cat).clone();
            merged.add_runtime_connections(a.id, live);
            cat = Arc::new(merged);
        }
    }
    // DYNAMIC_LIST choices ("Driver Actions" and the like) aren't in the catalog; when a property
    // declares one with no static items, ask the driver to publish them, as Composer does.
    let runtime_lists = if cat
        .devices
        .get(&a.id)
        .is_some_and(|d| d.properties.iter().any(|p| p.prop_type.eq_ignore_ascii_case("DYNAMIC_LIST") && p.items.is_empty()))
    {
        s.director.property_lists(a.id).await
    } else {
        Default::default()
    };
    // Its driver's own variables aren't in the project file either; Director lists them.
    let mut p = snap.project.clone();
    if let Ok(live) = s.director.live_variables(a.id).await {
        p.add_runtime_variables(live);
    }
    let mut item = views::item(&p, &cat, a.id, &runtime_lists).ok_or_else(|| AppError::Other(format!("no item #{} in this project", a.id)))?;
    if p.item(a.id).and_then(|it| it.driver.as_deref()).is_some_and(|s| s.starts_with("routine-")) {
        item["routine"] = json!(c4_ops::routine::fields(&snap, a.id));
    }
    // An older keypad's LEDs are in its saved state, which changes without a project change.
    if crate::keypad_leds::is_keypad(&p, a.id) {
        let state = s.director.item_state(a.id).await.ok().flatten();
        item["keypad_leds"] = json!(state.as_deref().and_then(c4_ops::keypad::parse_button_leds));
    }
    Ok(item)
}

pub async fn connections(app: &Arc<App>, a: ConnectionsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    Ok(views::connections(&snap.project, &cat, a.device, a.class.as_deref(), a.unconnected_only))
}

pub async fn programming(app: &Arc<App>, a: ProgrammingArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    // Ask only devices with scripts on unlisted events. The same lines can refer to
    // variables created at runtime, whose names are also missing from the project.
    let mut owners = Vec::new();
    let mut shown = Vec::new();
    for (key, lines) in &snap.project.programming {
        let Some((d, e)) = key.split_once(':') else { continue };
        let (Ok(d), Ok(e)) = (d.parse::<u32>(), e.parse::<u32>()) else { continue };
        if a.device.is_some_and(|id| id != d) {
            continue;
        }
        if cat.devices.get(&d).is_none_or(|info| !info.events.contains_key(&e)) {
            owners.push(d);
        }
        shown.extend_from_slice(lines);
    }
    let cat = s.with_live_events(cat, &snap.project, owners).await;
    let mut p = snap.project.clone();
    for d in c4_ops::program::variable_devices_in(&shown) {
        if let Ok(live) = s.director.live_variables(d).await {
            p.add_runtime_variables(live);
        }
    }
    Ok(views::programming(&p, &cat, a.device))
}

pub async fn variables(app: &Arc<App>, a: VariablesArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    // A device's own variables (the ones its driver creates while running) aren't in the
    // project file; read them live when one device is asked for.
    let Some(device) = a.device else { return Ok(views::variables(&snap.project, None, a.hidden)) };
    let mut p = snap.project.clone();
    p.add_runtime_variables(s.director.live_variables(device).await?);
    Ok(views::variables(&p, Some(device), a.hidden))
}

/// What Director knows about the network: identified devices and everything it has
/// discovered, with discovered-but-unidentified devices called out.
pub async fn network(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(true).await?;
    let p = &snap.project;
    let found = s.director.physical_devices().await?;
    let identified: Vec<Value> = p
        .network_bindings
        .iter()
        .map(|n| json!({ "device": { "id": n.device, "name": p.name_of(n.device), "path": p.path(n.device) },
            "address_type": n.address_type, "address": n.address, "uuid": n.uuid,
            "search_type": n.search_type, "status": n.status }))
        .collect();
    // Identified means bound to a device in the project — by its discovered id or, since some
    // devices report a different id to discovery than to their binding, by IP address.
    let bound: std::collections::HashSet<&str> = p
        .network_bindings
        .iter()
        .flat_map(|n| [n.uuid.as_str(), n.address.as_str()])
        .filter(|s| !s.is_empty())
        .collect();
    let unidentified: Vec<_> = found
        .iter()
        .filter(|d| !bound.contains(d.uuid.as_str()) && !bound.contains(d.address.as_str()))
        .filter(|d| !d.device_type.starts_with("c4:director"))
        .collect();
    let ignored = c4_ops::diagnostics_ignored(p).1;
    Ok(json!({ "diagnostics": project_findings(p, &found), "identified": identified, "discovered": found, "discovered_not_in_project": unidentified, "diagnostics_ignored": ignored }))
}

pub(crate) fn project_findings(p: &Project, found: &[c4_director::PhysicalDevice]) -> Vec<Value> {
    let ignored = c4_ops::diagnostics_ignored(p).1;
    let mut results = network_findings(&p.network_bindings, found);
    results.retain(|row| !ignored.contains(&(row["device"].as_u64().unwrap_or_default() as u32)));
    for row in &mut results {
        if c4_migrate::is_controller(p, row["device"].as_u64().unwrap_or_default() as u32) {
            row["repair"] = Value::Null;
        }
    }
    results
}

fn network_findings(bindings: &[c4_project::NetworkBinding], found: &[c4_director::PhysicalDevice]) -> Vec<Value> {
    use std::net::Ipv4Addr;
    let mut findings = Vec::new();
    for b in bindings.iter().filter(|b| b.address_type == 1) {
        let Ok(old) = b.address.parse::<Ipv4Addr>() else {
            if b.status == "offline" {
                findings.push(json!({ "device": b.device, "binding": b.binding, "previous": b.address, "detected": null, "issue": "Director reports offline", "repair": null }));
            }
            continue;
        };
        if old.is_loopback() || old.is_unspecified() { continue; }
        let same: Vec<_> = found.iter().filter(|d| !b.uuid.is_empty() && d.uuid.eq_ignore_ascii_case(&b.uuid)).collect();
        let occupied = found.iter().any(|d| d.address == b.address && !d.uuid.eq_ignore_ascii_case(&b.uuid));
        let mut repair = None;
        let mut detected = None;
        let issue = match same.as_slice() {
            [d] if d.address != b.address => {
                detected = Some(&d.address);
                let unique = bindings.iter().filter(|x| x.uuid.eq_ignore_ascii_case(&b.uuid)).count() == 1
                    && !bindings.iter().any(|x| x.address == d.address)
                    && found.iter().filter(|x| x.address == d.address).count() == 1;
                if b.device != 0 && d.address_type == 1 && !occupied && unique && d.address.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_private())
                    && b.search_type.contains(':') && b.search_type.eq_ignore_ascii_case(&d.device_type)
                    && d.uuid.to_ascii_lowercase().starts_with(&format!("{}-", d.device_type.to_ascii_lowercase()))
                    && !d.device_type.to_ascii_lowercase().starts_with("c4:director") && !d.device_type.to_ascii_lowercase().starts_with("c4:control4_") && b.binding != 0 {
                    repair = Some(Op::RepairNetworkBinding { device: b.device, binding: b.binding, previous: b.address.clone(), detected: d.address.clone(),
                        address: d.uuid.clone(), search_type: b.search_type.clone() });
                }
                if occupied { "Address changed and old IP occupied" } else { "Address changed" }
            }
            [_, _, ..] => "Multiple discovery records for this ID",
            [] if occupied && !b.uuid.is_empty() => "Different identity at this address",
            _ if b.status == "offline" => "Director reports offline",
            _ => continue,
        };
        findings.push(json!({ "device": b.device, "binding": b.binding, "previous": b.address, "detected": detected, "issue": issue, "repair": repair }));
    }
    findings
}

#[test]
fn repair_requires_unique_identity_and_preserves_the_binding() {
    let b = c4_project::NetworkBinding { device: 42, binding: 6003, address_type: 1, address: "192.168.1.2".into(),
        uuid: "vendor:tv-den".into(), search_type: "vendor:tv".into(), status: "offline".into() };
    let device = |ip: &str| c4_director::PhysicalDevice { address: ip.into(), uuid: b.uuid.clone(), address_type: 1, device_type: b.search_type.clone() };
    let check = |items: &[c4_director::PhysicalDevice]| network_findings(std::slice::from_ref(&b), items)[0]["repair"].clone();
    let op = check(&[device("192.168.1.3")]);
    let repair: Op = serde_json::from_value(op.clone()).unwrap();
    let mut project = Project::default();
    project.network_bindings.push(b.clone());
    let mut agents = Default::default();
    repair.predict(&mut project, &mut agents).unwrap();
    assert_eq!(project.network_bindings[0].address, "192.168.1.3");
    // Replaying a stale operation must never replace a new binding.
    assert!(repair.predict(&mut project, &mut agents).is_err());
    let mut unresolved = b.clone();
    unresolved.address.clear();
    assert_eq!(network_findings(&[unresolved], &[])[0]["issue"], "Director reports offline");
    assert_eq!(op["binding"], 6003);
    assert_eq!(op["address"], b.uuid);
    assert!(check(&[device("192.168.1.3"), device("192.168.1.4")]).is_null());
    assert!(check(&[]).is_null());
}

pub async fn discover_sddp(a: SddpArgs) -> AppResult<Value> {
    let secs = a.seconds.unwrap_or(4).clamp(1, 15);
    let found = c4_director::discovery::discover(a.pattern.as_deref().unwrap_or("*"), Duration::from_secs(secs))
        .await
        .map_err(|e| AppError::Other(format!("SDDP discovery failed: {e}")))?;
    Ok(json!({ "devices": found }))
}

/// Look for a Composer Pro remote-support session on this computer and report the local
/// address its controller is reachable at through the relay. Read-only and side-effect-free:
/// it inspects this machine's own network interfaces for Composer's 10.123.x.y virtual adapter
/// and makes a plain TCP connection (no TLS handshake, no certificate) to see whether a
/// Director is listening. Add a reported `director_addr` as a Director to connect through it —
/// openComposer then talks to the controller as a standard client, exactly as Composer does.
pub async fn detect_sidecar() -> AppResult<Value> {
    let ifaces = if_addrs::get_if_addrs()
        .map_err(|e| AppError::Other(format!("couldn't read this computer's network interfaces: {e}")))?;
    let v4: Vec<(String, std::net::Ipv4Addr)> = ifaces
        .iter()
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(ip) => Some((i.name.clone(), ip)),
            std::net::IpAddr::V6(_) => None,
        })
        .collect();
    let candidates = c4_director::sidecar::candidates_from_ifaces(v4.iter().map(|(n, ip)| (n.as_str(), *ip)));
    // Probe each in parallel with a short timeout: a plain connect to the Director port.
    let mut set = tokio::task::JoinSet::new();
    for c in candidates {
        set.spawn(async move {
            let reachable = c4_director::sidecar::director_listening(&c.director_addr, Duration::from_millis(600)).await;
            let mut v = serde_json::to_value(&c).unwrap_or_default();
            v["reachable"] = json!(reachable);
            v
        });
    }
    let mut sessions = Vec::new();
    while let Some(Ok(v)) = set.join_next().await {
        sessions.push(v);
    }
    sessions.sort_by(|a, b| a["adapter_ip"].as_str().cmp(&b["adapter_ip"].as_str()));
    let any_reachable = sessions.iter().any(|s| s["reachable"] == json!(true));
    let note = if sessions.is_empty() {
        "No Composer remote-support relay found on this computer. Start a remote session in \
         Composer Pro on this PC, or forward the PC's 10.123.x.y:5021 to a local port here and \
         add 127.0.0.1:<port> as a Director."
    } else if any_reachable {
        "Add the director_addr of a reachable session as a Director (approve-each-write or \
         read-only as you like) and connect; its web API is derived from the same host."
    } else {
        "A Composer relay adapter is present but no Director answered on 5021. The remote \
         session may be starting up or already closed."
    };
    Ok(json!({ "detected": !sessions.is_empty(), "any_reachable": any_reachable, "sessions": sessions, "note": note }))
}

/// Set up openComposer's own relay in the relay folder: its CA, the server's keys and config.
/// Local files only; nothing is sent anywhere. See `crate::relay`.
pub fn relay_init(app: &Arc<App>, a: RelayInitArgs) -> AppResult<Value> {
    let endpoint = c4_relay::Endpoint::parse(&a.public_host).map_err(|e| AppError::Other(e.to_string()))?;
    crate::relay::init(&crate::relay::dir(app), &endpoint)
}

/// openComposer's relay: where it is, which Directors are enrolled, who is connected and at
/// what tunnel address. Reads the relay folder only.
pub fn relay_status(app: &Arc<App>) -> AppResult<Value> {
    crate::relay::status(app)
}

/// Propose enrolling a controller in openComposer's relay (one approval): a separate OpenVPN
/// client installed over openComposer's SSH key, dialing the dealer's relay. Never Control4's
/// remote access.
pub async fn relay_enrol(app: &Arc<App>, a: RelayDirectorArgs, source: &str) -> AppResult<Value> {
    let endpoint = crate::relay::endpoint(app)?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::RelayEnrol { relay: endpoint.to_string() }], a.reason, source).await?;
    let mut out = outcome(&r);
    out["notes"] = json!(r.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    Ok(out)
}

/// Propose taking a controller out of openComposer's relay (one approval).
pub async fn relay_unenrol(app: &Arc<App>, a: RelayDirectorArgs, source: &str) -> AppResult<Value> {
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::RelayUnenrol], a.reason, source).await?;
    let mut out = outcome(&r);
    out["notes"] = json!(r.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    Ok(out)
}

/// Which of a controller's services answer from this computer over the current network path:
/// Director, the web API and the system manager. For a controller reached over a path to its
/// site (site VPN, WireGuard or Tailscale route, SSH or port forward, Composer remote session),
/// to tell a path that's down from one that forwards only some ports. Plain TCP connects: no
/// TLS, no certificate, nothing written, no session opened.
pub async fn check_reach(app: &Arc<App>, a: ReachArgs) -> AppResult<Value> {
    let (host, web_api_addr, name, route) = match a.host.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => (h.to_string(), a.web_api_addr.clone(), None, app.route_to(h)?),
        None => {
            let d = app.resolve_director(a.director.as_deref())?;
            (d.host.clone(), d.web_api_addr.clone(), Some(d.name.clone()), crate::state::route_of(&d)?)
        }
    };
    let probes = c4_director::reach::probe(&route, c4_director::reach::targets(&host, web_api_addr.as_deref()), Duration::from_secs(3)).await;
    let director_up = probes.iter().any(|p| p.target.service == "director" && p.reachable);
    Ok(json!({
        "host": host,
        "director": name,
        "director_reachable": director_up,
        "services": probes,
        "note": c4_director::reach::verdict(&probes),
    }))
}

pub async fn zigbee(app: &Arc<App>, a: ZigbeeArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    Ok(s.director.zigbee(a.server, a.query).await?)
}

/// Every Zigbee mesh in the project, as Composer's Zigbee Network view and Zigbee Health page
/// show them: each controller's server, its access points, and its nodes with the project
/// device bound to each, signal, counters and a health verdict. Reads only; the mesh keys are
/// never included.
pub async fn zigbee_overview(app: &Arc<App>, a: ZigbeeOverviewArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let overview = zigbee_overview_of(&s, &snap.project, a.server).await;
    let mut v = serde_json::to_value(overview).map_err(|e| AppError::Other(e.to_string()))?;
    // Composer's Zigbee Health page leaves these out; say which, don't hide them.
    v["diagnostics_ignored"] = json!(c4_ops::diagnostics_ignored(&snap.project).1);
    Ok(v)
}

/// The meshes of every Zigbee server (or just `server`), with the project's devices named.
pub async fn zigbee_overview_of(s: &crate::state::Session, p: &Project, server: Option<u32>) -> crate::zigbee_status::Overview {
    let servers = match server {
        Some(id) => vec![id],
        None => s.director.zigbee_servers().await,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // One server at a time: each answer is a broadcast event, and a controller's zserver
    // answers its four reads in turn anyway.
    let mut meshes = Vec::with_capacity(servers.len());
    for id in servers {
        meshes.push(s.director.zigbee_mesh(id, now).await);
    }
    let o = crate::zigbee_status::overview(meshes, p);
    s.events.zigbee(&s.id, &o);
    o
}

pub async fn search_drivers(app: &Arc<App>, a: DriverSearchArgs) -> AppResult<Value> {
    let rows = a.rows.unwrap_or(20).clamp(1, 100);
    // Control4's own database and the open registry are queried together; a result's `source` and
    // `install_from` say which it is and how to install it. The open registry has no SDDP search
    // type, so a search_type query is Control4-only.
    let c4 = c4_drivers::search(&app.http, &a.text, a.search_type.as_deref(), rows).await;
    let reg = if a.search_type.is_some() {
        Ok(c4_drivers::registry::RegistrySearch::default())
    } else {
        c4_drivers::registry::search(&app.http, &a.text, rows).await
    };

    let mut merged: Vec<Value> = Vec::new();
    let mut sources = serde_json::Map::new();
    match &c4 {
        Ok(r) => {
            for d in &r.drivers {
                let mut v = serde_json::to_value(d).unwrap_or_default();
                if let Value::Object(m) = &mut v {
                    m.insert("source".into(), json!("control4"));
                    m.insert("install_from".into(), json!("online"));
                }
                merged.push(v);
            }
            sources.insert("control4".into(), json!({ "total": r.total, "shown": r.drivers.len() }));
        }
        Err(e) => {
            sources.insert("control4".into(), json!({ "error": format!("driver database unreachable: {e}") }));
        }
    }
    match &reg {
        Ok(r) => {
            for d in &r.drivers {
                let mut v = serde_json::to_value(d).unwrap_or_default();
                if let Value::Object(m) = &mut v {
                    m.insert("source".into(), json!("openc4drivers"));
                    m.insert("install_from".into(), json!(format!("registry:{}", d.id)));
                    if let Some(l) = d.links() {
                        m.insert("repo_url".into(), json!(l.repo_url));
                        m.insert("issues_url".into(), json!(l.issues_url));
                        m.insert("releases_url".into(), json!(l.releases_url));
                    }
                }
                merged.push(v);
            }
            sources.insert("openc4drivers".into(), json!({ "total": r.total, "shown": r.drivers.len() }));
        }
        Err(e) => {
            sources.insert("openc4drivers".into(), json!({ "error": e.to_string() }));
        }
    }
    // If neither source answered, surface that as an error rather than an empty list.
    if c4.is_err() && reg.is_err() {
        return Err(AppError::Other(format!(
            "no driver source reachable: Control4 ({}), registry ({})",
            c4.err().map(|e| e.to_string()).unwrap_or_default(),
            reg.err().map(|e| e.to_string()).unwrap_or_default(),
        )));
    }
    // `total` is every match across both sources, so "showing N of M" is right.
    let total = c4.as_ref().map(|r| r.total as usize).unwrap_or(0) + reg.as_ref().map(|r| r.total).unwrap_or(0);
    Ok(json!({ "total": total, "sources": sources, "drivers": merged }))
}

/// One open-registry driver's full record: version history, what it works with, bundled docs and
/// the GitHub repository it comes from. Read-only.
pub async fn registry_driver(app: &Arc<App>, a: RegistryDriverArgs) -> AppResult<Value> {
    let det = c4_drivers::registry::detail(&app.http, &a.id).await.map_err(|e| AppError::Other(e.to_string()))?;
    let mut v = serde_json::to_value(&det).unwrap_or_default();
    if let Value::Object(m) = &mut v {
        if let Some(l) = det.links() {
            m.insert("repo_url".into(), json!(l.repo_url));
            m.insert("issues_url".into(), json!(l.issues_url));
            m.insert("releases_url".into(), json!(l.releases_url));
        }
        m.insert("install_from".into(), json!(format!("registry:{}", det.id)));
    }
    Ok(v)
}

pub fn list_backups(app: &App) -> Value {
    json!({ "backups": backups::list(app) })
}

/// Save the live project to the library, with the driver files it uses and the custom
/// wallpapers when the web API is available, and the media and identity databases and the
/// image and announcement folders when openComposer's SSH key logs in. Only reads.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct BackupArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Also have the controller save its Z-Wave memory (the mesh) first, as Composer's full
    /// backup does: one approval. The memory stays on the controller. Untested.
    #[serde(default)]
    pub zwave_memory: bool,
}

fn driver_name_warnings(p: &Project) -> Vec<String> {
    p.invalid_driver_items.iter()
        .map(|id| format!("The driver for item #{id} was left out because the project supplied no valid filename."))
        .collect()
}

#[test]
fn backups_report_rejected_paths_without_showing_them_or_flagging_empty_items() {
    let p = Project::parse(r#"<currentstate><systemitems>
        <item><id>1</id><c4i>folder/tv.c4i</c4i><itemdata><config_data_file>tv.c4i</config_data_file></itemdata></item>
        <item><id>2</id><c4i>..\amp.c4z</c4i><itemdata><config_data_file> </config_data_file></itemdata></item>
        <item><id>3</id><c4i> </c4i></item>
        <item><id>4</id><c4i>C:light.c4z</c4i><itemdata><config_data_file>..</config_data_file></itemdata></item>
        <item><id>5</id></item>
    </systemitems></currentstate>"#).unwrap();
    assert_eq!(p.drivers(), ["tv.c4i"]);
    let notes = driver_name_warnings(&p);
    assert_eq!(notes.len(), 2);
    assert!(notes[0].contains("#2") && notes[1].contains("#4"));
    assert!(!notes.join(" ").contains(".c4z"));
}

pub async fn backup_now(app: &Arc<App>, a: BackupArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let saved = app.resolve_director(Some(&s.id))?;
    let zwave_note = if a.zwave_memory { Some(save_zwave_memory(app, &s, source).await?) } else { None };
    let snap = s.snapshot(true).await?;
    let mut drivers = std::collections::BTreeMap::new();
    let mut extras = std::collections::BTreeMap::new();
    let mut missing = Vec::new();
    let mut note = None;
    let mut extras_notes = driver_name_warnings(&snap.project);
    match app.broker(&s).await {
        Ok(b) => {
            let mut files = snap.project.driver_counts(|_| true);
            files.retain(|d, _| !c4_project::c4p::is_builtin_driver(d));
            if let Err(e) = backups::resolve_driver_case(&mut files, None, Some(&b)).await {
                extras_notes.push(format!("Couldn't check driver filename capitalization. Using project spellings ({e})."));
            }
            for name in files.into_keys() {
                match b.download_driver(&name).await {
                    Ok(Some(bytes)) => {
                        // Every backup also stocks the driver library for later installs.
                        let _ = crate::library::store(app, &name, &bytes);
                        drivers.insert(name, bytes);
                    }
                    _ => missing.push(name),
                }
            }
            match b.wallpapers("custom").await {
                Ok(names) => {
                    for name in names {
                        match b.get_file(&format!("/wallpaper/onscreen/custom/{name}"), "the wallpaper").await {
                            Ok((_, bytes)) => {
                                extras.insert(format!("{}{name}", c4_project::c4p::CUSTOM_WALLPAPERS), bytes);
                            }
                            Err(e) => extras_notes.push(format!("wallpaper {name} left out: {e}")),
                        }
                    }
                }
                Err(e) => extras_notes.push(format!("custom wallpapers left out: {e}")),
            }
        }
        Err(e) => note = Some(format!("project only, no driver files: {e}")),
    }
    let (host, port) = c4_soap::soap::split_addr(&saved.host, 0);
    if port != 0 {
        extras_notes.push(format!(
            "the media and identity databases and images were left out: {} is reached through a forwarded port, and they are copied over SSH",
            saved.name
        ));
    } else {
        match crate::takeover::read_login(app, &host, s.director.dialect.takeover_era()).await {
            Ok(ssh) => match tokio::task::spawn_blocking(move || c4_takeover::controller_files::fetch(&ssh)).await {
                Ok(Ok(f)) => {
                    extras.extend(f.files);
                    extras_notes.extend(f.notes);
                }
                Ok(Err(e)) => extras_notes.push(format!("the media and identity databases and images were left out: {e}")),
                Err(e) => extras_notes.push(format!("the media and identity databases and images were left out: {e}")),
            },
            Err(why) => extras_notes.push(format!("the media and identity databases and images were left out: {why}")),
        }
    }
    // Up to a gigabyte of file: written off the async runtime.
    let (app2, version) = (app.clone(), s.director.info.version.clone());
    let info = crate::scope::blocking(move || -> anyhow::Result<backups::BackupInfo> {
        let path = backups::save(&app2, &saved, &version, &snap, "backup", drivers, extras)?;
        backups::info(&path)
    })
    .await?;
    let mut v = serde_json::to_value(info).unwrap_or_default();
    v["drivers_missing"] = json!(missing);
    v["note"] = json!(note);
    extras_notes.extend(zwave_note);
    v["extras_notes"] = json!(extras_notes);
    Ok(v)
}

/// Have the controller save its Z-Wave memory (approved), and wait for it to finish. Says how
/// it went; an error only when there's no Z-Wave agent or the change wasn't approved.
async fn save_zwave_memory(app: &Arc<App>, s: &Arc<crate::state::Session>, source: &str) -> AppResult<String> {
    let snap = s.snapshot(false).await?;
    let agent = zwave_agent(&snap.project)
        .ok_or_else(|| AppError::Other("this project has no Z-Wave agent, so there's no Z-Wave memory to save".into()))?;
    let op = Op::ZwaveControl { agent, action: c4_zwave::ZwaveAction::ManageNvm { operation: c4_zwave::Nvm::Save } };
    let mark = s.director.ui.mark();
    let r = approvals::propose(app, Some(&s.id), vec![op], Some("Save the Z-Wave memory before the backup".into()), source).await?;
    if r.status != Status::Applied {
        return Err(AppError::Other(format!("the Z-Wave memory save wasn't applied, so no backup was taken: {}", outcome(&r)["message"].as_str().unwrap_or_default())));
    }
    let done = |m: &c4_director::ui_events::UiMessage| {
        m.command == "ManageNvmMsg" && m.params.get("operation").is_some_and(|o| o == "save") && m.params.get("result").is_some_and(|r| r != "inProgress")
            || m.command == "MANAGE_NVM" && m.params.get("result").is_some_and(|r| r != "success" && r != "inProgress")
    };
    let pushes = wait_for_ui(s, agent, mark, Duration::from_secs(120), &done).await;
    Ok(match pushes.iter().rev().find(|m| done(m)).and_then(|m| c4_zwave::parse_push(m.params.get("xml")?)) {
        Some(p) => format!("Z-Wave memory: {} (kept on the controller)", c4_zwave::explain(&p).unwrap_or_else(|| p.result.clone())),
        None => "Z-Wave memory: the agent didn't say it finished within 2 minutes (untested on a controller)".into(),
    })
}

pub async fn driver_status(app: &Arc<App>, a: DriverArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let info = b.driver_info(&a.filename).await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "filename": a.filename, "installed": info.is_some(), "info": info }))
}

pub(crate) async fn driver_bytes(app: &Arc<App>, filename: &str, from: &str) -> AppResult<(Vec<u8>, String)> {
    if let Some(path) = from.strip_prefix("path:") {
        let p = std::path::PathBuf::from(path);
        if !p.is_absolute() {
            return Err(AppError::Other("path: needs an absolute path".into()));
        }
        let bytes = std::fs::read(&p).map_err(|e| AppError::Other(format!("can't read {path}: {e}")))?;
        return Ok((bytes, format!("file {path}")));
    }
    if let Some(file) = from.strip_prefix("backup:") {
        let path = backups::resolve(app, file)?;
        let mut b = c4_project::c4p::Backup::open(std::fs::File::open(&path).map_err(|e| AppError::Other(e.to_string()))?)
            .map_err(|e| AppError::Other(e.to_string()))?;
        let bytes = b
            .read(&format!("drivers/{filename}"))
            .map_err(|_| AppError::Other(format!("backup {file} doesn't contain {filename}")))?;
        return Ok((bytes, format!("backup {file}")));
    }
    if let Some(other) = from.strip_prefix("director:") {
        let s = app.session(Some(other)).await?;
        let b = app.broker(&s).await?;
        let bytes = b
            .download_driver(filename)
            .await
            .map_err(|e| AppError::Other(e.to_string()))?
            .ok_or_else(|| AppError::Other(format!("{other} doesn't have {filename}")))?;
        return Ok((bytes, format!("Director {}", s.director.info.name)));
    }
    if from == "online" {
        return online_driver(app, filename).await;
    }
    if let Some(spec) = from.strip_prefix("registry:") {
        return registry_driver_bytes(app, filename, spec).await;
    }
    Err(AppError::Other(
        "from must be path:<file>, backup:<file>, director:<name>, online or registry:<id>".into(),
    ))
}

/// A driver file from the open registry (`registry:<id>`, or `registry:<id>@<tag>` for a specific
/// release). The download is checked against the version's sha256 and kept in the library under the
/// name it is being installed as.
async fn registry_driver_bytes(app: &Arc<App>, filename: &str, spec: &str) -> AppResult<(Vec<u8>, String)> {
    let (id, tag) = match spec.split_once('@') {
        Some((id, tag)) => (id, Some(tag)),
        None => (spec, None),
    };
    let (bytes, ver) = c4_drivers::registry::download(&app.http, id, tag).await.map_err(|e| AppError::Other(e.to_string()))?;
    let _ = crate::library::store(app, filename, &bytes);
    Ok((bytes, format!("the open registry ({id} {}, checksum verified)", ver.tag)))
}

/// A driver file from Control4's driver database, as Composer downloads one it doesn't have.
/// `c4_drivers::download` checks it against the database's md5; the library keeps a copy so a
/// later install doesn't download it again.
pub(crate) async fn online_driver(app: &Arc<App>, filename: &str) -> AppResult<(Vec<u8>, String)> {
    let bytes = c4_drivers::download(&app.http, filename).await.map_err(|e| AppError::Other(e.to_string()))?;
    let _ = crate::library::store(app, filename, &bytes);
    Ok((bytes, "Control4's driver database (checksum verified)".to_string()))
}

pub async fn install_driver(app: &Arc<App>, a: InstallDriverArgs, source: &str) -> AppResult<Value> {
    let (bytes, from) = driver_bytes(app, &a.filename, &a.from).await?;
    let op = Op::InstallDriver { filename: a.filename, source: from, bytes };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateDriverArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Driver file name already on the controller, e.g. daylight_lighting_scheduler.c4z
    pub filename: String,
    /// Where to take the new file from: `path:<absolute path on this computer>`,
    /// `backup:<file in the library>`, `director:<another Director>`, or `online`
    /// (Control4's driver database, checked against its md5).
    pub from: String,
    /// Update even when the versions are equal or the new one is older. Default false.
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub reason: Option<String>,
    /// Seconds to wait, through any Director restart, until every device running the file
    /// (and the `also` files) reports the new version, up to 1800. 0 (default) returns after a few seconds.
    #[serde(default)]
    pub wait_secs: u64,
    /// Other driver files this update also moves to the same version — a driver that updates
    /// its own child drivers, say. Their devices are waited for too.
    #[serde(default)]
    pub also: Vec<String>,
}

/// The project's Driver Update agent, or why there is none.
async fn driver_update_agent(s: &crate::state::Session) -> AppResult<u32> {
    c4_updates::driver_update::find_agent(&s.snapshot(false).await?.project).ok_or_else(|| {
        AppError::Other(format!(
            "this project has no Driver Update agent ({}), so devices can't be moved to the new file in place",
            c4_updates::driver_update::AGENT_DRIVER
        ))
    })
}

/// Fetch one new driver file and ask the Driver Update agent about it (no change): the op to
/// propose, the agent's answer, the new `<version>` and the `<minimum_os_version>` it asks for,
/// or the answer to give instead when the agent refuses or the new file isn't newer (and `force`
/// is off).
async fn prepare_update(
    app: &Arc<App>,
    s: &crate::state::Session,
    agent: u32,
    filename: &str,
    from: &str,
    force: bool,
) -> AppResult<Result<(Op, c4_updates::driver_update::Evaluation, String, Option<String>), Value>> {
    let (bytes, from) = driver_bytes(app, filename, from).await?;
    let new_xml = c4_updates::driver_update::driver_xml(&bytes)
        .ok_or_else(|| AppError::Other(format!("{filename} has no driver.xml inside; update_driver needs a .c4z package")))?;
    let ev = s.director.evaluate_driver(agent, filename, &new_xml).await?;
    if !ev.can_update_driver {
        return Ok(Err(json!({ "status": "refused", "filename": filename, "message": format!("The Driver Update agent says {filename} can't be updated ({}).", ev.update_code), "evaluation": ev })));
    }
    if ev.prompt_overwrite && !force {
        return Ok(Err(json!({
            "status": "not_updated",
            "filename": filename,
            "message": format!("{} Nothing was changed; pass force=true to update anyway.", ev.prompt_overwrite_message),
            "evaluation": ev,
        })));
    }
    let version = xml_tag(&new_xml, "version").unwrap_or_default();
    let min_os = xml_tag(&new_xml, "minimum_os_version").filter(|v| !v.is_empty());
    let op = Op::UpdateDriver { filename: filename.to_string(), source: from, agent, restart: ev.requires_restart, bytes };
    Ok(Ok((op, ev, version, min_os)))
}

/// The text of the first `<tag>` in a driver.xml, trimmed.
fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let (_, rest) = xml.split_once(&format!("<{tag}>"))?;
    let (v, _) = rest.split_once(&format!("</{tag}>"))?;
    Some(v.trim().to_string())
}

/// Replace a driver that devices already run, as Composer's "Update Driver" does: ask the
/// controller's Driver Update agent first (no change), refuse on its say-so, then upload the
/// file and tell the agent to apply it, as one approved change with a restore point.
pub async fn update_driver(app: &Arc<App>, a: UpdateDriverArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let agent = driver_update_agent(&s).await?;
    let (op, ev, version, _) = match prepare_update(app, &s, agent, &a.filename, &a.from, a.force).await? {
        Ok(p) => p,
        Err(answer) => return Ok(answer),
    };
    // A forced update replaces an equal or newer version: say so on the card being approved.
    let reason = match (ev.prompt_overwrite, a.reason) {
        (true, r) => Some(format!("Forced: {}{}", ev.prompt_overwrite_message.trim(), r.map(|r| format!(" ({r})")).unwrap_or_default())),
        (false, r) => r,
    };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], reason, source).await?;
    let mut out = outcome(&r);
    out["evaluation"] = json!(ev);
    if r.status == Status::Applied && a.wait_secs > 0 {
        let mut files = vec![a.filename.clone()];
        files.extend(a.also.iter().cloned());
        let wait = a.wait_secs.min(1800);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait);
        let (mut last, mut done, mut unreachable) = (json!(null), false, false);
        while !done && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(5)).await;
            // A Director restart closes the connection; a new session reconnects once it is back.
            match instances(app, a.director.as_deref(), &files, &[]).await {
                Ok(rows) => {
                    done = !version.is_empty()
                        && rows.as_array().is_some_and(|r| r.iter().all(|d| d["version"].as_str() == Some(version.as_str())));
                    last = rows;
                }
                Err(_) => unreachable = true,
            }
        }
        out["devices"] = last;
        out["all_updated"] = json!(done);
        out["director_unreachable_during_wait"] = json!(unreachable);
        if !done {
            out["note"] = json!(format!("Not every device reported version {version} within {wait} s; call driver_instances to check again."));
        }
        return Ok(out);
    }
    if r.status == Status::Applied {
        // The agent applies it asynchronously; give it a moment, then read what the controller has.
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let installed = match app.broker(&s).await {
            Ok(b) => b.driver_info(&a.filename).await.ok().flatten(),
            Err(_) => None,
        };
        out["installed"] = json!(installed);
        out["note"] = json!("The update runs on the controller after the request; if installed.version hasn't changed yet, call driver_status again in a few seconds.");
    }
    Ok(out)
}

/// Each driver file the project's devices run (Control4's built-in ones left out), with the
/// oldest version any of its devices reports and the devices.
fn installed_drivers(p: &Project, cat: &c4_project::catalog::Catalog) -> Vec<c4_drivers::updates::Installed> {
    let mut by_file: std::collections::BTreeMap<String, c4_drivers::updates::Installed> = Default::default();
    for it in p.items.values() {
        let Some(driver) = it.driver.as_deref().filter(|d| !c4_project::c4p::is_builtin_driver(d)) else { continue };
        let info = cat.devices.get(&it.id);
        let e = by_file.entry(driver.to_ascii_lowercase()).or_insert_with(|| c4_drivers::updates::Installed {
            filename: driver.to_string(),
            name: info
                .map(|d| [d.manufacturer.as_str(), d.model.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" "))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| driver.to_string()),
            version: None,
            devices: vec![],
        });
        e.devices.push(it.id);
        if let Some(v) = info.and_then(|d| d.version.trim().parse::<i64>().ok()) {
            e.version = Some(e.version.map_or(v, |old| old.min(v)));
        }
    }
    by_file.into_values().collect()
}

/// Look up every driver the project's devices run in Control4's database and the Open C4
/// Drivers registry, and list the ones with a newer version. Changes nothing.
pub async fn check_driver_updates(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let installed = installed_drivers(&snap.project, &cat);
    let files: Vec<String> = installed.iter().map(|i| i.filename.clone()).collect();
    let (c4r, regr) = tokio::join!(c4_drivers::latest_versions(&app.http, &files), c4_drivers::registry::latest_versions(&app.http, &files));
    let mut offers = Vec::new();
    let mut sources = serde_json::Map::new();
    match c4r {
        Ok(o) => {
            sources.insert("control4".into(), json!({ "ok": true }));
            offers.extend(o);
        }
        Err(e) => {
            sources.insert("control4".into(), json!({ "error": format!("driver database unreachable: {e}") }));
        }
    }
    let mut ambiguous = Vec::new();
    match regr {
        Ok((o, amb)) => {
            sources.insert("openc4drivers".into(), json!({ "ok": true }));
            offers.extend(o);
            ambiguous = amb;
        }
        Err(e) => {
            sources.insert("openc4drivers".into(), json!({ "error": e.to_string() }));
        }
    }
    let check = c4_drivers::updates::compare(&installed, &offers);
    Ok(json!({
        "updates": check.updates,
        "up_to_date": check.up_to_date,
        "unknown": check.unknown.len(),
        "ambiguous": ambiguous,
        "checked": installed.len(),
        "sources": sources,
    }))
}

#[derive(Debug, Deserialize, JsonSchema, serde::Serialize, Clone)]
pub struct DriverPick {
    /// Driver file name on the controller.
    pub filename: String,
    /// Where the new file comes from, as check_driver_updates' `from` gives it (`online` or
    /// `registry:<id>@<tag>`); `path:`, `backup:` and `director:` work too.
    pub from: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdateDriversArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The drivers to update. Empty: every update check_driver_updates finds that can be made in place.
    #[serde(default)]
    pub drivers: Vec<DriverPick>,
    /// Update even when the agent says the new file isn't newer. Default false.
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub reason: Option<String>,
    /// Only show the batch: each driver's current and new version, the devices it moves, and
    /// what is flagged (a Director restart, a newer controller OS needed, a forced overwrite).
    /// Fetches and checks the files; changes nothing and asks no one.
    #[serde(default)]
    pub preview: bool,
    /// Seconds to wait after the change, through any Director restart, for each driver's devices
    /// to report the new version before the per-driver report is made (max 1800). 0 (default):
    /// one look a few seconds after.
    #[serde(default)]
    pub wait_secs: u64,
}

/// Something about one driver in a batch the person should see before approving.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct BatchFlag {
    /// `restart`, `newer_os`, `forced` or `unknown_version`.
    pub kind: &'static str,
    pub message: String,
    /// Could leave devices not working: the batch preview leaves these unticked.
    pub risky: bool,
}

/// One driver in a batch update.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BatchRow {
    pub filename: String,
    pub name: String,
    /// The oldest version a device runs now.
    pub current: Option<i64>,
    /// The new file's `<version>`.
    pub new_version: String,
    pub from: String,
    /// Where the file came from, as the approval card says it.
    pub source: String,
    /// `{id, name, room}` of each device running it.
    pub devices: Vec<Value>,
    pub restart: bool,
    pub flags: Vec<BatchFlag>,
}

/// What to flag about one driver: a Director restart, an OS newer than the controller's, a
/// forced overwrite, or no device saying which version it runs.
pub fn batch_flags(ev: &c4_updates::driver_update::Evaluation, current: Option<i64>, os: &str, min_os: Option<&str>) -> Vec<BatchFlag> {
    let mut f = Vec::new();
    if ev.requires_restart {
        f.push(BatchFlag { kind: "restart", message: "Director restarts to load it; every device drops off for a minute or so".into(), risky: false });
    }
    if let Some(min) = min_os.filter(|m| c4_drivers::updates::os_older_than(os, m)) {
        f.push(BatchFlag { kind: "newer_os", message: format!("needs OS {min} or later; this controller runs {}", os.split('-').next().unwrap_or(os)), risky: true });
    }
    if ev.prompt_overwrite {
        let m = ev.prompt_overwrite_message.trim();
        f.push(BatchFlag { kind: "forced", message: if m.is_empty() { "the new file isn't newer; updating anyway".into() } else { format!("forced: {m}") }, risky: true });
    }
    if current.is_none() {
        f.push(BatchFlag { kind: "unknown_version", message: "no device says which version it runs, so how far it moves can't be shown".into(), risky: false });
    }
    f
}

/// The note `approvals::apply_all` leaves for a file in a batch that couldn't be uploaded.
pub(crate) fn not_updated_note(filename: &str, why: &str) -> String {
    format!("{filename} wasn't updated: it couldn't be uploaded ({why})")
}

/// Per driver, what went and what didn't, from the approval's outcome and the versions the
/// devices report afterwards (`versions`: lowercase file name → each device's version).
pub fn batch_report(rows: &[BatchRow], status: Status, notes: &[String], error: Option<&str>, versions: &std::collections::BTreeMap<String, Vec<String>>) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            let line = |status: &str, message: String, updated: usize| {
                json!({ "filename": r.filename, "name": r.name, "from_version": r.current, "to_version": r.new_version,
                    "status": status, "message": message, "devices": r.devices.len(), "devices_updated": updated })
            };
            if !matches!(status, Status::Applied | Status::Failed) {
                return line("not_sent", "The change wasn't approved, so nothing was sent.".into(), 0);
            }
            if let Some(n) = notes.iter().find(|n| n.starts_with(&format!("{} wasn't updated", r.filename))) {
                return line("failed", n.clone(), 0);
            }
            let have = versions.get(&r.filename.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or(&[]);
            let on_new = have.iter().filter(|v| !r.new_version.is_empty() && v.trim() == r.new_version).count();
            if !have.is_empty() && on_new == have.len() {
                return line("updated", format!("every device runs version {}", r.new_version), on_new);
            }
            if status == Status::Failed {
                return line("failed", error.unwrap_or("the change failed").to_string(), on_new);
            }
            if on_new > 0 {
                return line("waiting", format!("{on_new} of {} devices report version {} so far", have.len(), r.new_version), on_new);
            }
            line("waiting", format!("handed to the Driver Update agent; no device reports version {} yet", r.new_version), 0)
        })
        .collect()
}

/// Update several drivers in one approval: each new file is fetched and put to the Driver
/// Update agent (no change), the ones it accepts go on one card with what is flagged about them,
/// and the agent applies them in one call after a restore point is saved. Files it refuses, or
/// that can't be updated in place, are listed and left alone; one that won't upload is left out
/// and the rest carry on. With `preview` it stops before the card and only lists the batch.
pub async fn update_drivers(app: &Arc<App>, a: UpdateDriversArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    if !a.preview {
        app.ensure_writable(&app.resolve_director(Some(&s.id))?)?;
    }
    let mut skipped: Vec<Value> = Vec::new();
    // What the check said about each file (its source's minimum OS), when it ran.
    let mut offered: std::collections::BTreeMap<String, c4_drivers::updates::Available> = Default::default();
    let picks = if a.drivers.is_empty() {
        let check = check_driver_updates(app, DirectorArg { director: Some(s.id.clone()) }).await?;
        let updates: Vec<c4_drivers::updates::Available> = serde_json::from_value(check["updates"].clone()).unwrap_or_default();
        let mut picks = Vec::new();
        for u in updates {
            if u.in_place {
                picks.push(DriverPick { filename: u.filename.clone(), from: u.from.clone() });
            } else {
                skipped.push(json!({ "filename": u.filename, "status": "not_in_place", "message": format!("version {} is out, but a .c4i driver can't be updated in place; add the new version and swap it in", u.latest) }));
            }
            offered.insert(u.filename.to_ascii_lowercase(), u);
        }
        picks
    } else {
        a.drivers.clone()
    };
    if picks.is_empty() {
        return Ok(json!({ "status": "nothing_to_update", "message": "Every driver is up to date.", "skipped": skipped, "drivers": [], "report": [] }));
    }
    let agent = driver_update_agent(&s).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let installed: std::collections::BTreeMap<String, c4_drivers::updates::Installed> =
        installed_drivers(&snap.project, &cat).into_iter().map(|i| (i.filename.to_ascii_lowercase(), i)).collect();
    let os = s.director.info.version.clone();
    let mut ops = Vec::new();
    let mut rows: Vec<BatchRow> = Vec::new();
    let mut evaluations = Vec::new();
    for p in &picks {
        match prepare_update(app, &s, agent, &p.filename, &p.from, a.force).await {
            Ok(Ok((op, ev, version, min_os))) => {
                let key = p.filename.to_ascii_lowercase();
                let inst = installed.get(&key);
                let current = inst.and_then(|i| i.version);
                // The file's own minimum OS, else what its source lists.
                let min_os = min_os.or_else(|| offered.get(&key).and_then(|o| o.min_os.clone()));
                let devices = inst
                    .map(|i| i.devices.iter().map(|d| json!({ "id": d, "name": snap.project.name_of(*d), "room": snap.project.room_of(*d).map(|r| r.name.clone()) })).collect::<Vec<Value>>())
                    .unwrap_or_default();
                let name = inst.map(|i| i.name.clone()).or_else(|| offered.get(&key).map(|o| o.name.clone())).unwrap_or_else(|| p.filename.clone());
                let from_text = match &op {
                    Op::UpdateDriver { source, .. } => source.clone(),
                    _ => String::new(),
                };
                rows.push(BatchRow {
                    filename: p.filename.clone(),
                    name,
                    current,
                    new_version: version.clone(),
                    from: p.from.clone(),
                    source: from_text,
                    devices,
                    restart: ev.requires_restart,
                    flags: batch_flags(&ev, current, &os, min_os.as_deref()),
                });
                evaluations.push(json!({ "filename": p.filename, "from": p.from, "version": version, "evaluation": ev }));
                ops.push(op);
            }
            Ok(Err(answer)) => skipped.push(answer),
            Err(e) => skipped.push(json!({ "filename": p.filename, "status": "error", "message": e.to_string() })),
        }
    }
    let risky: Vec<&BatchRow> = rows.iter().filter(|r| r.flags.iter().any(|f| f.risky)).collect();
    let restart = rows.iter().any(|r| r.restart);
    if a.preview {
        let n = rows.len();
        return Ok(json!({
            "status": "preview",
            "message": format!("{n} driver{} can be updated; nothing was changed. Call again without preview to propose them.", if n == 1 { "" } else { "s" }),
            "controller_os": os,
            "drivers": rows,
            "restart": restart,
            "risky": risky.len(),
            "skipped": skipped,
        }));
    }
    if ops.is_empty() {
        return Ok(json!({ "status": "nothing_to_update", "message": "None of the drivers could be updated; see skipped.", "skipped": skipped, "drivers": rows, "report": [] }));
    }
    let n = ops.len();
    // The card says what is flagged, so the batch is approved knowing it.
    let mut why = a.reason.unwrap_or_else(|| format!("Update {n} driver{} to the newest version.", if n == 1 { "" } else { "s" }));
    if restart {
        why.push_str(" Director restarts to load some of them.");
    }
    for r in &risky {
        let flagged: Vec<&str> = r.flags.iter().filter(|f| f.risky).map(|f| f.message.as_str()).collect();
        why.push_str(&format!(" {}: {}.", r.name, flagged.join("; ")));
    }
    let r = approvals::propose(app, Some(&s.id), ops, Some(why), source).await?;
    let mut out = outcome(&r);
    let notes: Vec<String> = r.applied.iter().flat_map(|x| x.notes.clone()).collect();
    let files: Vec<String> = rows.iter().map(|r| r.filename.clone()).collect();
    let mut versions: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    if matches!(r.status, Status::Applied | Status::Failed) {
        // The agent applies them after the call returns; look at what the devices report.
        let wait = a.wait_secs.min(1800);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait.max(5));
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            // A Director restart closes the connection; a new session reconnects once it is back.
            if let Ok(found) = instances(app, Some(s.id.as_str()), &files, &[]).await {
                versions.clear();
                for d in found.as_array().into_iter().flatten() {
                    let (Some(f), v) = (d["driver"].as_str(), d["version"].as_str().unwrap_or_default()) else { continue };
                    versions.entry(f.to_ascii_lowercase()).or_default().push(v.to_string());
                }
            }
            let report = batch_report(&rows, r.status, &notes, r.error.as_deref(), &versions);
            let settled = report.iter().all(|x| x["status"] != "waiting");
            if settled || tokio::time::Instant::now() >= deadline {
                break;
            }
        }
    }
    let mut report = batch_report(&rows, r.status, &notes, r.error.as_deref(), &versions);
    for k in &skipped {
        report.push(json!({ "filename": k["filename"], "status": "skipped", "message": k["message"], "skipped_because": k["status"] }));
    }
    out["updates"] = json!(evaluations);
    out["drivers"] = json!(rows);
    out["skipped"] = json!(skipped);
    out["report"] = json!(report);
    if report.iter().any(|x| x["status"] == "waiting") {
        out["note"] = json!("Some drivers were handed to the Driver Update agent but their devices don't report the new version yet; check again with driver_instances or check_driver_updates in a minute.");
    }
    Ok(out)
}

/// Each device running one of `files` (all devices with a driver when empty): its name, room,
/// driver file, the version Director reports, and the named properties' values. Reads fresh.
async fn instances(app: &Arc<App>, director: Option<&str>, files: &[String], properties: &[String]) -> AppResult<Value> {
    let s = app.session(director).await?;
    let (snap, cat) = (s.snapshot(true).await?, s.catalog(true).await?);
    Ok(views::instances(&snap.project, &cat, files, properties))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InstancesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Driver files, e.g. ["my_driver.c4z"]. Empty lists every device that runs a driver.
    #[serde(default)]
    pub filenames: Vec<String>,
    /// Property names to include for each device, e.g. ["Driver Status"].
    #[serde(default)]
    pub properties: Vec<String>,
}

pub async fn driver_instances(app: &Arc<App>, a: InstancesArgs) -> AppResult<Value> {
    let rows = instances(app, a.director.as_deref(), &a.filenames, &a.properties).await?;
    Ok(json!({ "devices": rows }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UiRequestArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The driver's device id.
    pub device: u32,
    /// The command its UI page sends, e.g. a setup page's request command.
    pub command: String,
    /// Params as `{name, type, value}`, exactly as the page sends them.
    #[serde(default)]
    pub params: Vec<c4_ops::CodeParam>,
    /// The command the driver answers with; the call returns once it arrives.
    #[serde(default)]
    pub reply: Option<String>,
    /// Only a reply with a param containing this text counts (a request id, say).
    #[serde(default)]
    pub until: Option<String>,
    /// Seconds to wait for the reply. Default 30, at most 300.
    #[serde(default)]
    pub wait_secs: Option<u64>,
    /// The page's request as a JSON object, for pages that send their arguments as base64 JSON
    /// in one param (`data_param`). A `request` id is added when it has none, and the call
    /// waits for, and returns as `reply`, the answer that carries it.
    #[serde(default)]
    pub data: Option<serde_json::Map<String, Value>>,
    /// The param `data` is sent in. Default `DATA`.
    #[serde(default)]
    pub data_param: Option<String>,
}

/// `data` as the page sends it: `(the param, its request id)`.
fn page_data(mut data: serde_json::Map<String, Value>, param: Option<String>) -> (c4_ops::CodeParam, String) {
    use base64::Engine;
    let request = match data.get("request").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            let id = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
            data.insert("request".into(), json!(id));
            id
        }
    };
    let value = base64::engine::general_purpose::STANDARD.encode(Value::Object(data).to_string());
    (c4_ops::CodeParam { name: param.unwrap_or_else(|| "DATA".into()), r#type: "STRING".into(), value }, request)
}

/// Drive a driver's own UI the way its page does: send the command, return what the driver
/// pushed back (replies and progress). Like `send_command`, it runs at once: a page's command
/// operates the driver, and a read-only Director refuses it.
pub async fn ui_request(app: &Arc<App>, mut a: UiRequestArgs) -> AppResult<Value> {
    let request = a.data.take().map(|data| {
        let (param, id) = page_data(data, a.data_param.take());
        a.params.push(param);
        id
    });
    if a.until.is_none() {
        a.until = request.clone();
    }
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    let s = app.session(Some(&saved.id)).await?;
    let wait = Duration::from_secs(a.wait_secs.unwrap_or(30).min(300));
    // Marked before sending, so a reply that arrives while the command is sent still counts.
    let mark = s.director.ui.mark();
    let op = Op::SendCommand { device: a.device, command: a.command.clone(), params: a.params };
    op.apply(&s.director, None).await?;
    let (messages, answered) =
        s.director.ui_replies(a.device, mark, a.reply.as_deref(), a.until.as_deref(), wait).await;
    // A JSON param is returned parsed, so the caller reads the driver's answer directly.
    let messages: Vec<Value> = messages
        .into_iter()
        .map(|m| {
            let params: serde_json::Map<String, Value> = m
                .params
                .into_iter()
                .map(|(k, v)| {
                    let parsed = serde_json::from_str::<Value>(&v).ok().filter(|p| p.is_object() || p.is_array());
                    (k, parsed.unwrap_or(Value::String(v)))
                })
                .collect();
            json!({ "seq": m.seq, "command": m.command, "params": params })
        })
        .collect();
    let mut out = json!({ "status": "sent", "device": a.device, "command": a.command, "answered": answered });
    // The answer to a `data` request: the reply's JSON object that carries its id.
    if let (Some(id), Some(reply)) = (&request, &a.reply) {
        let answer = messages
            .iter()
            .filter(|m| m["command"] == json!(reply))
            .flat_map(|m| m["params"].as_object().into_iter().flat_map(|p| p.values()))
            .find(|v| v["request"] == json!(id));
        out["reply"] = answer.cloned().unwrap_or(Value::Null);
    }
    out["messages"] = json!(messages);
    Ok(out)
}

#[cfg(test)]
mod page_data_tests {
    use super::*;

    #[test]
    fn sends_the_page_json_as_base64_with_a_request_id() {
        use base64::Engine;
        let data = json!({"setup": "fan"}).as_object().unwrap().clone();
        let (param, id) = page_data(data, None);
        assert_eq!((param.name.as_str(), id.len()), ("DATA", 16));
        let sent: Value = serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(param.value).unwrap()).unwrap();
        assert_eq!(sent, json!({"setup": "fan", "request": id}));
        let given = json!({"request": "r1"}).as_object().unwrap().clone();
        assert_eq!(page_data(given, Some("ARGS".into())).1, "r1");
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PropertyFromFileArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub device: u32,
    /// The property's name, as in get_item.
    pub name: String,
    /// An absolute path to a file only you can read (mode 0600 or tighter), at most 64 KiB.
    pub path: String,
    /// Take this top-level string field of the file's JSON instead of the whole file.
    #[serde(default)]
    pub json_key: Option<String>,
}

/// A secret (a token, a password) read from a private file, so it is never typed into a
/// tool call or shown in a reply.
fn read_private_value(path: &str, json_key: Option<&str>) -> AppResult<String> {
    use std::io::Read;
    let bad = |why: &str| AppError::Other(format!("{path}: {why}"));
    if !std::path::Path::new(path).is_absolute() {
        return Err(bad("give an absolute path"));
    }
    let file = open_private(path).map_err(|e| bad(&e))?;
    let mut text = String::new();
    file.take(64 * 1024 + 1).read_to_string(&mut text).map_err(|e| bad(&e.to_string()))?;
    if text.len() > 64 * 1024 {
        return Err(bad("is larger than 64 KiB"));
    }
    let value = match json_key {
        Some(k) => serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get(k).and_then(Value::as_str).map(String::from))
            .ok_or_else(|| bad(&format!("has no string field “{k}”")))?,
        None => text.trim_end_matches(['\r', '\n']).to_string(),
    };
    if value.is_empty() {
        return Err(bad("is empty"));
    }
    Ok(value)
}

/// The file itself (not where a link points), when it is a regular file only you can read.
#[cfg(unix)]
fn open_private(path: &str) -> Result<std::fs::File, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    // SAFETY: getuid has no preconditions and cannot fail.
    if !meta.is_file() || meta.uid() != unsafe { libc::getuid() } || meta.mode() & 0o077 != 0 {
        return Err("must be a regular file you own that no one else can read (chmod 600)".into());
    }
    Ok(file)
}

// ponytail: Windows has no mode bits, so only "a regular file, not a link" is checked, not who
// else may read it. Upgrade path: check that the file's DACL grants access to the current user only.
#[cfg(not(unix))]
fn open_private(path: &str) -> Result<std::fs::File, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("must be a regular file".into());
    }
    std::fs::File::open(path).map_err(|e| e.to_string())
}

/// Set a property to a value read from a private file. The value never appears in the result.
pub async fn set_property_from_file(app: &Arc<App>, a: PropertyFromFileArgs, source: &str) -> AppResult<Value> {
    let value = read_private_value(&a.path, a.json_key.as_deref())?;
    let op = Op::SetProperty { device: a.device, name: a.name.clone(), value: value.clone() };
    let why = format!("Set “{}” from {}", a.name, a.path);
    let r = approvals::propose(app, a.director.as_deref(), vec![op], Some(why), source).await?;
    let shown = outcome(&r).to_string().replace(&value, c4_project::REDACTED);
    Ok(serde_json::from_str(&shown).unwrap_or(Value::Null))
}

#[cfg(all(test, unix))]
mod private_value_tests {
    use super::*;

    #[test]
    fn reads_a_secret_only_from_a_private_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oc-secret-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("token.json");
        std::fs::write(&path, r#"{"token":"abc"}"#).unwrap();
        let p = path.to_str().unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_private_value(p, Some("token")).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_private_value(p, Some("token")).unwrap(), "abc");
        assert!(read_private_value(p, Some("missing")).is_err());
        assert!(read_private_value("token.json", None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KeypadButtonsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The keypad's proxy (get_item on the keypad → children; its driver is keypad_proxy.c4i).
    pub keypad: u32,
}

/// A keypad's buttons as its proxy reports them (Composer's Assembled Keypad), top first, each
/// with the connection other drivers' button links are wired to.
pub async fn keypad_buttons(app: &Arc<App>, a: KeypadButtonsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let reply = s.director.agent_read(a.keypad, "GET_PROPERTIES", &[]).await?;
    let buttons = c4_ops::keypad::parse_buttons(&reply).ok_or_else(|| {
        AppError::Other(format!("#{} reports no keypad buttons; give the keypad's proxy (get_item on the keypad → children)", a.keypad))
    })?;
    // Each button's connection is named after it; match by name rather than by a numbering rule.
    let links = s.director.live_connections(a.keypad).await.unwrap_or_default();
    let link = |name: &str| {
        let want = format!("{name} Button Link");
        links.iter().find(|c| c.name == want && c.classes.iter().any(|k| k == "BUTTON_LINK")).map(|c| c.id)
    };
    let out: Vec<Value> = buttons
        .iter()
        .map(|b| {
            json!({
                "button": b.id,
                "name": b.name,
                "slots": b.slots,
                "led_behavior": c4_ops::keypad::LedBehavior::name_of(b.led_behavior),
                "on_color": b.on_color,
                "off_color": b.off_color,
                "current_color": b.current_color,
                "engraving": b.engraving,
                "connection": link(&b.name),
            })
        })
        .collect();
    Ok(json!({
        "keypad": a.keypad,
        "buttons": out,
        "hint": "Change buttons with propose_changes op keypad_button {keypad, change: {action: add | set | remove, button, ...}}; \
            wire one with add_connection on its connection (class BUTTON_LINK); press one with send_command \
            KEYPAD_BUTTON_ACTION {BUTTON_ID, ACTION: 0 release, 1 push, 2 click}. current_color is what the keypad \
            last confirmed, so it doesn't change on a keypad with no hardware.",
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LuaOutputArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The driver's device id (as in project_overview).
    pub iddevice: u32,
    /// How long to wait for new lines before answering (default 0: answer at once; at most 60).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// Only lines containing this text (any case).
    #[serde(default)]
    pub contains: Option<String>,
    /// Only lines after this `seq` (the `last_seq` of an earlier answer), to follow the output.
    #[serde(default)]
    pub after: Option<u64>,
}

/// What a driver printed (the Lua tab in Composer): lines buffered since openComposer connected
/// to this Director (up to 500 per device) plus any that arrive during the wait.
pub async fn lua_output(app: &Arc<App>, a: LuaOutputArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    // Waiting is opt-in: a long default blocks the UI and outlasts some MCP clients' timeouts.
    let secs = a.seconds.unwrap_or(0).min(60);
    // Marked before reading: a line that lands after the read is newer than this and than every
    // line returned, so following with `after: last_seq` never skips it.
    let before = s.director.lua.mark();
    let mut lines = s.director.lua_output(a.iddevice, std::time::Duration::from_secs(secs), a.contains.as_deref()).await;
    if let Some(after) = a.after {
        lines.retain(|(l, _)| l.seq > after);
    }
    let last_seq = lines.iter().map(|(l, _)| l.seq).max().unwrap_or(0).max(before);
    let new = lines.iter().filter(|(_, n)| *n).count();
    let out: Vec<Value> = lines.iter().map(|(l, n)| json!({ "seq": l.seq, "time": l.time, "text": l.text, "new": n })).collect();
    let mut r = json!({ "iddevice": a.iddevice, "waited_seconds": secs, "new_lines": new, "last_seq": last_seq, "lines": out });
    if out.is_empty() && a.after.is_none() {
        // The usual reason: most drivers only print with their debug property on.
        r["hint"] = json!("Nothing printed since openComposer connected. Most drivers only print with their Debug Mode \
            (or Debug Level) property turned on; set it, make the driver do something, then ask again.");
    }
    Ok(r)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchVariablesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Devices whose variables to report (device, proxy or room ids). Empty reports every
    /// device's changes, without names.
    #[serde(default)]
    pub devices: Vec<u32>,
    /// How long to wait for new changes before answering (default 0: answer at once; at most 60).
    #[serde(default)]
    pub seconds: Option<u64>,
    /// Only variables whose name contains this text (any case). Needs `devices`.
    #[serde(default)]
    pub variable: Option<String>,
    /// Only changes newer than this `seq` (from an earlier answer's `last_seq`), so a caller can
    /// mark a point, act, and read just what followed.
    #[serde(default)]
    pub after: Option<u64>,
}

/// Names of a device's variables by id, from Director's current list.
async fn variable_names(s: &crate::state::Session, device: u32) -> std::collections::BTreeMap<u32, String> {
    let Ok(v) = s.director.read("GetVariablesByDevice", &[("iddevice".into(), json!(device))]).await else {
        return Default::default();
    };
    let list = &v["variables"]["variable"];
    let items: Vec<&Value> = match list {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![list],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|i| Some((i["@variableid"].as_str()?.parse().ok()?, i["@name"].as_str()?.to_string())))
        .collect()
}

/// Variable changes in the order Director reported them: what is buffered since openComposer
/// connected (up to 500 per device) plus what arrives during the wait. Answers "what did this
/// command change, and in what order", which a current-value read can't.
pub async fn watch_variables(app: &Arc<App>, a: WatchVariablesArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    if a.variable.is_some() && a.devices.is_empty() {
        return Err(AppError::Other("`variable` filters by name, which needs `devices`: name the devices to watch.".into()));
    }
    let secs = a.seconds.unwrap_or(0).min(60);
    let (changes, last_seq) = s.director.variable_changes(&a.devices, std::time::Duration::from_secs(secs)).await;
    let after = a.after.unwrap_or(0);
    let mut names = std::collections::BTreeMap::new();
    for d in &a.devices {
        names.insert(*d, variable_names(&s, *d).await);
    }
    let want = a.variable.as_deref().map(str::to_lowercase);
    let out: Vec<Value> = changes
        .into_iter()
        .filter(|(c, _)| c.seq > after)
        .filter_map(|(c, new)| {
            let name = names.get(&c.device).and_then(|n| n.get(&c.variable)).cloned();
            if let Some(w) = &want {
                if !name.as_deref().is_some_and(|n| n.to_lowercase().contains(w.as_str())) {
                    return None;
                }
            }
            Some(json!({ "seq": c.seq, "device": c.device, "variable": c.variable, "name": name, "value": c.value, "new": new }))
        })
        .collect();
    let new = out.iter().filter(|c| c["new"] == json!(true)).count();
    let mut r = json!({ "waited_seconds": secs, "new_changes": new, "last_seq": last_seq, "changes": out });
    if r["changes"].as_array().is_some_and(Vec::is_empty) {
        r["hint"] = json!("No variable changes for these devices since openComposer connected (or since `after`). \
            Make the device do something, then ask again with `seconds` to wait for it.");
    }
    Ok(r)
}

async fn load_source(app: &Arc<App>, src: &str) -> AppResult<(String, Project, c4_ops::agents::AgentState, c4_project::Names)> {
    if let Some(file) = src.strip_prefix("backup:") {
        let path = backups::resolve(app, file)?;
        let (xml, p) = backups::read_project(&path)?;
        return Ok((format!("backup {file}"), p, c4_ops::agents::AgentState::parse(&xml), c4_project::Names::default()));
    }
    let which = src.strip_prefix("live").map(|r| r.trim_start_matches(':')).filter(|r| !r.is_empty());
    let s = app.session(which).await?;
    let snap = s.snapshot(false).await?;
    Ok((format!("live {}", s.director.info.name), snap.project.clone(), snap.agents.clone(), s.names().await?))
}

pub async fn compare(app: &Arc<App>, a: CompareArgs) -> AppResult<Value> {
    let (la, pa, aga, na) = load_source(app, &a.from).await?;
    let (lb, pb, agb, nb) = load_source(app, &a.to).await?;
    let mut names = na;
    names.connections.extend(nb.connections);
    names.events.extend(nb.events);
    let d = approvals::redact(diff(&pa, &pb, &aga, &agb, &names, DiffOptions { runtime: a.runtime }));
    let mut result = json!({ "from": la, "to": lb, "investigation": investigation(&d, &pa, &pb) });
    if !a.summary_only {
        result["diff"] = json!(d);
    }
    Ok(result)
}

// Suggest rebuilt items only when the match is unique on both sides. Preserve the actual
// additions/removals: sharing a room, name and driver does not prove physical identity.
fn investigation(d: &c4_ops::diff::Diff, before: &Project, after: &Project) -> Value {
    use std::collections::BTreeMap;
    let mut counts = BTreeMap::new();
    for change in &d.changes {
        let kind = json!(change)["kind"].as_str().unwrap_or("other").to_owned();
        *counts.entry(kind).or_insert(0usize) += 1;
    }
    // The diff collapses whole rooms. Match their children from the projects themselves.
    let mut pairs = BTreeMap::new();
    for (side, p) in [before, after].into_iter().enumerate() {
        for item in p.items.values().filter(|i| i.kind == c4_project::ItemKind::Device) {
            let location: Vec<_> = p.ancestors(item.id).iter().map(|i| &i.name).collect();
            pairs.entry((location, &item.name, &item.driver)).or_insert_with(|| [Vec::new(), Vec::new()])[side].push(item.id);
        }
    }
    let mut matches = Vec::new();
    for ((location, name, _), [old, new]) in pairs {
        if let ([from], [to]) = (old.as_slice(), new.as_slice()) {
            if !after.items.contains_key(from) && !before.items.contains_key(to) {
                matches.push(json!({ "location": location, "name": name, "from": from, "to": to }));
            }
        }
    }
    json!({ "counts": counts, "possible_matches": matches })
}

#[test]
fn rebuilt_rooms_match_unique_devices_even_when_diff_collapses_children() {
    use c4_project::{Item, ItemKind};
    let item = |id, parent, kind, name: &str| Item { id, parent, kind, name: name.into(), driver: None, children: vec![], properties: Default::default() };
    let house = |id| {
        let mut p = Project::default();
        p.items.insert(id, item(id, None, ItemKind::Room, "Den"));
        p.items.insert(id+1, item(id+1, Some(id), ItemKind::Device, "TV"));
        p
    };
    let d = c4_ops::diff::Diff::default();
    let mut after = house(3);
    assert_eq!(investigation(&d, &house(1), &after)["possible_matches"][0]["to"], 4);
    after.items.insert(5, item(5, Some(3), ItemKind::Device, "TV"));
    assert_eq!(investigation(&d, &house(1), &after)["possible_matches"], json!([]));
}

pub async fn director_read(app: &Arc<App>, a: ReadArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let params: Vec<(String, Value)> = a.params.into_iter().collect();
    Ok(s.director.read(&a.method, &params).await?)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ClearProjectArgs {
    #[serde(default)]
    pub director: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Empty the project, as Composer's Clear Project does. One approval, always shown as a card; a
/// restore point is taken first, and loading it puts everything back.
pub async fn clear_project(app: &Arc<App>, a: ClearProjectArgs, source: &str) -> AppResult<Value> {
    let r = approvals::propose_reviewed(app, a.director.as_deref(), vec![Op::ClearProject], a.reason, source).await?;
    Ok(outcome(&r))
}

/// What a caller learns about its proposal.
/// The project's Z-Wave agent.
pub fn zwave_agent(p: &Project) -> Option<u32> {
    p.items.values().find(|i| i.driver.as_deref().is_some_and(|d| d.to_ascii_lowercase().contains(c4_zwave::AGENT_DRIVER))).map(|i| i.id)
}

/// A device's UI pushes from `mark` on, until one passes `done` or `wait` runs out.
async fn wait_for_ui(
    s: &crate::state::Session,
    device: u32,
    mark: u64,
    wait: Duration,
    done: impl Fn(&c4_director::ui_events::UiMessage) -> bool,
) -> Vec<c4_director::ui_events::UiMessage> {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let got = s.director.ui.since(device, mark);
        if got.iter().any(&done) || tokio::time::Instant::now() >= deadline {
            return got;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// The Z-Wave agent's controllers, asked fresh (it answers within a few seconds).
async fn zwave_controllers(s: &crate::state::Session, agent: u32) -> AppResult<Vec<c4_zwave::Controller>> {
    let mark = s.director.ui.mark();
    s.director.zwave_status(agent).await?;
    let got = wait_for_ui(s, agent, mark, Duration::from_secs(8), |m| m.command == "GET_CONTROLLER_STATUS").await;
    let Some(p) = got.iter().rev().find(|m| m.command == "GET_CONTROLLER_STATUS").and_then(|m| c4_zwave::parse_push(m.params.get("xml")?)) else {
        return Err(AppError::Other("the Z-Wave agent didn't answer; this controller may have no Z-Wave module".into()));
    };
    if !p.ok() {
        return Err(AppError::Other(format!("the Z-Wave agent couldn't list its controllers ({})", p.result)));
    }
    Ok(p.controllers.unwrap_or_default())
}

/// What the agent pushed lately, newest last, each with what it means.
fn zwave_log(messages: &[c4_director::ui_events::UiMessage]) -> Vec<Value> {
    messages
        .iter()
        .filter_map(|m| c4_zwave::parse_push(m.params.get("xml")?))
        .map(|p| json!({ "command": p.command, "result": p.result, "operation": p.operation, "actor": p.actor,
            "node": p.fields.get("uuid"), "says": c4_zwave::explain(&p) }))
        .collect()
}

/// What the agent is waiting for an answer to: the S2 PIN, or whether to restore a saved network.
fn zwave_prompt(messages: &[c4_director::ui_events::UiMessage]) -> Option<Value> {
    let last = messages.iter().rev().filter_map(|m| c4_zwave::parse_push(m.params.get("xml")?)).find(|p| {
        p.command == "AddRemoveNodeMsg" || p.command == "ADD_DSK" || p.command == "ManageNvmMsg" || p.command == "MANAGE_NVM" || p.command == "ConfigurationMsg"
    })?;
    match (last.command.as_str(), last.operation.as_str()) {
        ("AddRemoveNodeMsg", "input_dsk") if last.ok() => Some(json!({
            "kind": "s2_pin", "node": last.field("uuid"), "remainder": c4_zwave::dsk_remainder(last.field("display_dsk")), "timeout": last.field("timeout"),
        })),
        ("ManageNvmMsg", "authorize") if last.actor != "daemon" => Some(json!({ "kind": "restore_network" })),
        _ => None,
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ZwaveArgs {
    #[serde(default)]
    pub director: Option<String>,
}

/// The Z-Wave picture, as Composer's Z-Wave view shows it: the agent's controllers (status,
/// whether Z-Wave is on, the mesh id, node count), whether the mesh can be changed and why
/// not, the nodes bound to project devices, what the agent pushed lately, and anything it is
/// waiting for. Changes nothing. Untested: no controller with Z-Wave has answered it.
pub async fn zwave(app: &Arc<App>, a: ZwaveArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let untested = "Z-Wave matches what Composer sends but is untested: no controller with Z-Wave has answered it yet.";
    let Some(agent) = zwave_agent(p) else {
        return Ok(json!({ "agent": null, "controllers": [], "nodes": [], "note": "This project has no Z-Wave agent." }));
    };
    let (controllers, error) = match zwave_controllers(&s, agent).await {
        Ok(c) => (c, None),
        Err(e) => (vec![], Some(e.to_string())),
    };
    let ready = c4_zwave::ready(&controllers).map(|c| c.device);
    let nodes: Vec<Value> = p
        .network_bindings
        .iter()
        .filter(|b| b.address_type == c4_zwave::ADDRESS_TYPE)
        .map(|b| json!({ "device": b.device, "name": p.name_of(b.device), "room": p.room_of(b.device).map(|r| r.name.clone()), "binding": b.binding,
            "node": b.address, "label": c4_zwave::NodeAddress::parse(&b.address).map(|n| n.label()), "status": b.status }))
        .collect();
    let log = s.director.ui.since(agent, 0);
    Ok(json!({
        "agent": agent,
        "controllers": controllers.iter().map(|c| json!({
            "device": c.device, "name": p.name_of(c.device), "status": c.status, "detail": c.detail, "enabled": c.selected,
            "home_id": c.home_id(), "roles": c.roles, "nodes": c.node_count, "s2": c.s2(),
        })).collect::<Vec<_>>(),
        "error": error,
        "can_change_mesh": ready.is_ok(),
        "why_not": ready.err(),
        "nodes": nodes,
        "waiting_for": zwave_prompt(&log),
        "recent": zwave_log(&log[log.len().saturating_sub(30)..]),
        "note": untested,
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ZwaveControlArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub action: c4_zwave::ZwaveAction,
    #[serde(default)]
    pub reason: Option<String>,
    /// Seconds to collect the agent's answers after it's applied, up to 60. Default 5.
    #[serde(default = "five")]
    pub wait_secs: u64,
}

fn five() -> u64 {
    5
}

/// Change the Z-Wave mesh: one approval, then the agent's answers as they arrive. Composer's
/// checks come first: add, remove, remove failed and neighbour update need a selected, secure,
/// primary controller; the S2 PIN only goes while the agent is asking for it.
pub async fn zwave_control(app: &Arc<App>, a: ZwaveControlArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let agent = zwave_agent(p).ok_or_else(|| AppError::Other("this project has no Z-Wave agent".into()))?;
    a.action.validate().map_err(AppError::Other)?;
    if a.action.needs_ready_controller() {
        let controllers = zwave_controllers(&s, agent).await?;
        c4_zwave::ready(&controllers).map_err(AppError::Other)?;
    }
    let log = s.director.ui.since(agent, 0);
    let prompt = zwave_prompt(&log);
    let kind = prompt.as_ref().and_then(|w| w["kind"].as_str());
    match &a.action {
        c4_zwave::ZwaveAction::AddDsk { .. } if kind != Some("s2_pin") => {
            return Err(AppError::Other("the Z-Wave agent isn't asking for an S2 PIN; open add mode first".into()));
        }
        c4_zwave::ZwaveAction::AuthorizeNvm { .. } if kind != Some("restore_network") => {
            return Err(AppError::Other("the Z-Wave agent isn't asking whether to restore a saved network".into()));
        }
        c4_zwave::ZwaveAction::RemoveFailed { node } if p.network_bindings.iter().any(|b| b.address_type == c4_zwave::ADDRESS_TYPE && b.address.eq_ignore_ascii_case(node.trim())) => {
            return Err(AppError::Other("that node is bound to a project device; Composer only removes failed nodes no device uses".into()));
        }
        _ => {}
    }
    let mark = s.director.ui.mark();
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::ZwaveControl { agent, action: a.action }], a.reason, source).await?;
    let mut out = outcome(&r);
    if r.status == Status::Applied {
        let got = wait_for_ui(&s, agent, mark, Duration::from_secs(a.wait_secs.min(60)), |_| false).await;
        out["answers"] = json!(zwave_log(&got));
        out["waiting_for"] = json!(zwave_prompt(&s.director.ui.since(agent, 0)));
        out["note"] = json!("Untested on a controller with Z-Wave; zwave shows what the agent says next.");
    }
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ZwaveBindArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The project device to bind the node to.
    pub device: u32,
    /// The node's address (`prefix:home id:node id`), as the agent reports it.
    pub node: String,
    /// The device's network connection to bind on, when it has more than one.
    #[serde(default)]
    pub binding: Option<u32>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Bind a Z-Wave node to a project device (Composer's identify): a network binding with
/// address type 8 and the node's address. One approval. A node already bound is refused.
pub async fn zwave_bind(app: &Arc<App>, a: ZwaveBindArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let p = &snap.project;
    let node = a.node.trim().to_ascii_lowercase();
    c4_zwave::NodeAddress::parse(&node).ok_or_else(|| AppError::Other(format!("“{}” isn't a Z-Wave node address (prefix:home id:node id)", a.node)))?;
    if let Some(b) = p.network_bindings.iter().find(|b| b.address_type == c4_zwave::ADDRESS_TYPE && b.address.eq_ignore_ascii_case(&node)) {
        return Err(AppError::Other(format!("that node is already identified in this project as {}", p.path(b.device))));
    }
    let info = cat.devices.get(&a.device).ok_or_else(|| AppError::Other(format!("#{} has no driver definition to bind a node to", a.device)))?;
    let network: Vec<u32> = info.connections.iter().filter(|c| c.conn_type == 4).map(|c| c.id).collect();
    let binding = match (a.binding, network.as_slice()) {
        (Some(b), _) if network.contains(&b) => b,
        (Some(b), _) => return Err(AppError::Other(format!("“{}” has no network connection #{b}", p.name_of(a.device)))),
        (None, [one]) => *one,
        (None, []) => return Err(AppError::Other(format!("“{}” has no network connection to bind a Z-Wave node to", p.name_of(a.device)))),
        (None, _) => return Err(AppError::Other(format!("“{}” has several network connections ({network:?}); say which with binding", p.name_of(a.device)))),
    };
    let op = Op::AddNetworkBinding { device: a.device, binding, address_type: c4_zwave::ADDRESS_TYPE, address: node, search_type: info.search_type.clone() };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DiagnosticsIgnoreArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub devices: Vec<u32>,
    /// true leaves them out of diagnostics; false puts them back.
    pub ignore: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Leave devices out of Composer's diagnostics pages (Network and Zigbee Health), or put them
/// back: the list Composer keeps in a project variable. One approval.
pub async fn diagnostics_ignore(app: &Arc<App>, a: DiagnosticsIgnoreArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let snap = s.snapshot(false).await?;
    let (variable, mut devices) = c4_ops::diagnostics_ignored(&snap.project);
    let before = devices.clone();
    if a.ignore {
        devices.extend(a.devices.iter().copied().filter(|d| !before.contains(d)));
    } else {
        devices.retain(|d| !a.devices.contains(d));
    }
    if devices == before {
        return Ok(json!({ "status": "not_changed", "ignored": before }));
    }
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::SetDiagnosticsIgnored { devices, variable }], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ResetZigbeeCountersArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The Zigbee server (zigbee_overview's server); defaults to the controller's own.
    #[serde(default)]
    pub server: Option<u32>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Zero the node health counters (reboots, route failures) on a Zigbee server, as Composer's
/// Zigbee Health page does. One approval. Untested on a controller.
pub async fn reset_zigbee_counters(app: &Arc<App>, a: ResetZigbeeCountersArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let server = a.server.unwrap_or(s.director.info.device_id);
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::ResetZigbeeCounters { server }], a.reason, source).await?;
    Ok(outcome(&r))
}

pub fn outcome(a: &Approval) -> Value {
    let created: Vec<u32> = a.applied.iter().flat_map(|x| x.created.iter().copied()).collect();
    let verification = a.verification.as_ref().map(|v| json!({
        "predicted_changes_seen": v.matched,
        "predicted_but_missing": v.missing,
        "other_changes_director_made": v.side_effects.changes.len(),
    }));
    let message = match a.status {
        Status::Applied => "Approved and applied.".to_string(),
        Status::Denied => match &a.note {
            Some(n) => format!("The user declined this change: {n}"),
            None => "The user declined this change. Ask what they want instead.".into(),
        },
        Status::Expired => "No one approved this within 15 minutes; nothing was changed.".into(),
        Status::Failed if !a.applied.is_empty() => format!("Approved. Some changes may have applied. {}", a.error.clone().unwrap_or_default()),
        Status::Failed => format!("Approved, but Director refused: {}", a.error.clone().unwrap_or_default()),
        Status::Pending | Status::Applying => "Still in progress.".into(),
    };
    let mut out = json!({
        "status": a.status, "message": message, "approval_id": a.id, "changes": a.descriptions,
        "created_item_ids": created, "restore_point": a.restore_point, "verification": verification,
    });
    // What writes that make no project change said back (a new channel's id, say).
    if a.ops.iter().any(|o| matches!(o, Op::MediaChannel { .. } | Op::MediaScan { .. } | Op::CancelOsUpdate { .. } | Op::MqttPublish { .. } | Op::BrokerTrust { .. })) {
        out["notes"] = json!(a.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    }
    out
}

pub async fn propose(app: &Arc<App>, a: ProposeArgs, source: &str) -> AppResult<Value> {
    if a.ops.iter().any(|o| matches!(o, Op::LoadProject { .. })) {
        return Err(AppError::Other("use load_backup to replace a whole project".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::ClearProject)) {
        return Err(AppError::Other("use clear_project to empty a project".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::UpdateDriver { .. })) {
        return Err(AppError::Other("use update_driver to replace a driver devices already use".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::InstallDriver { .. })) {
        return Err(AppError::Other("use install_driver to put a driver file on a controller".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::AddWallpaper { .. })) {
        return Err(AppError::Other("use add_wallpaper to put a wallpaper image on a controller".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::MqttPublish { .. })) {
        return Err(AppError::Other("use mqtt_publish to send a message on the controller's MQTT broker".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::BrokerTrust { .. })) {
        return Err(AppError::Other("the MQTT broker's trust changes from Settings › Takeover, not a batch of changes".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::RelayEnrol { .. } | Op::RelayUnenrol)) {
        return Err(AppError::Other("use relay_enrol or relay_unenrol to change a controller's relay enrolment".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::StartOsUpdate { .. })) {
        return Err(AppError::Other("use start_os_update to update controllers and touch screens".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::ControllerFile { .. } | Op::ControllerShell { .. })) {
        return Err(AppError::Other("use change_controller_file or controller_shell for the controller's files and shell".into()));
    }
    if a.ops.iter().any(|o| matches!(o, Op::RunScript { .. })) {
        return Err(AppError::Other("use run_programming to run an event's programming now".into()));
    }
    let r = approvals::propose(app, a.director.as_deref(), a.ops, a.reason, source).await?;
    Ok(outcome(&r))
}

/// Load a backup's project, and put back the custom wallpapers it holds that the controller
/// lacks, in one approval. The media and identity databases, images and announcements stay
/// in the file: putting them back on a controller isn't done yet, and the answer says so.
pub async fn load_backup(app: &Arc<App>, a: LoadBackupArgs, source: &str) -> AppResult<Value> {
    let path = backups::resolve(app, &a.backup)?;
    let (xml, _) = backups::read_project(&path)?;
    let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut ops = vec![Op::LoadProject { label, xml }];
    let mut b = c4_project::c4p::Backup::open(std::fs::File::open(&path).map_err(|e| AppError::Other(e.to_string()))?)
        .map_err(|e| AppError::Other(e.to_string()))?;
    let extras = b.extras();
    let mut not_restored = Vec::new();
    if extras.wallpapers > 0 {
        let names: Vec<String> = b
            .entries()
            .into_iter()
            .filter_map(|e| e.strip_prefix(c4_project::c4p::CUSTOM_WALLPAPERS).map(String::from))
            .filter(|n| c4_ops::is_wallpaper_name(n))
            .collect();
        let s = app.session(a.director.as_deref()).await?;
        let have = match app.broker(&s).await {
            Ok(br) => br.wallpapers("custom").await.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match have {
            Ok(have) => {
                for n in names.into_iter().filter(|n| !have.contains(n)) {
                    if let Ok(bytes) = b.read(&format!("{}{n}", c4_project::c4p::CUSTOM_WALLPAPERS)) {
                        ops.push(Op::AddWallpaper { name: n, bytes });
                    }
                }
            }
            Err(e) => not_restored.push(format!("{} custom wallpapers (the web API answered: {e})", extras.wallpapers)),
        }
    }
    if extras.media_database {
        not_restored.push("the media database (mm.db)".into());
    }
    if extras.identity_database {
        not_restored.push("the identity database (identity.db)".into());
    }
    if extras.images > 0 {
        not_restored.push(format!("{} images", extras.images));
    }
    if extras.announcements > 0 {
        not_restored.push(format!("{} announcement files", extras.announcements));
    }
    let r = approvals::propose(app, a.director.as_deref(), ops, a.reason, source).await?;
    let mut out = outcome(&r);
    if !not_restored.is_empty() {
        out["not_restored"] = json!(not_restored);
        out["not_restored_note"] = json!("openComposer doesn't put these back on a controller yet; they stay in the backup file.");
    }
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UndoArgs {
    /// The applied change to undo (`approval_id` from its result).
    pub approval_id: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Propose the undo of an applied change; approved like any change.
pub async fn undo_change(app: &Arc<App>, a: UndoArgs, source: &str) -> AppResult<Value> {
    let r = approvals::undo(app, &a.approval_id, a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ExportScenesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Scene names to export; all when empty.
    #[serde(default)]
    pub scenes: Vec<String>,
    /// Write the file here as well as returning it (the app's Save dialog).
    #[serde(default)]
    #[schemars(skip)]
    pub path: Option<String>,
}

/// Advanced Lighting scenes as a file another project can import.
pub async fn export_scenes(app: &Arc<App>, a: ExportScenesArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let agent = c4_ops::scenes::lighting_agent(&snap.project).ok_or_else(|| AppError::Other("this project has no Advanced Lighting agent".into()))?;
    let file = c4_ops::scenes::export(&snap.project, &snap.agents, agent, &a.scenes).map_err(AppError::Other)?;
    if let Some(path) = &a.path {
        let json = serde_json::to_vec_pretty(&file).map_err(|e| AppError::Other(e.to_string()))?;
        std::fs::write(path, json).map_err(|e| AppError::Other(format!("couldn't write {path}: {e}")))?;
    }
    Ok(json!({ "file": file, "path": a.path, "scenes": file.scenes.len() }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ImportScenesArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The scenes file, as export_scenes returns it.
    #[serde(default)]
    pub file: Option<c4_ops::scenes::SceneFile>,
    /// Or a scenes file on disk (the app's Open dialog).
    #[serde(default)]
    #[schemars(skip)]
    pub path: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Bring scenes from a file into this project, as one approval: new scenes are added, ones
/// that exist by name get the file's lights. Lights are matched by room and name.
pub async fn import_scenes(app: &Arc<App>, a: ImportScenesArgs, source: &str) -> AppResult<Value> {
    let file = match (a.file, &a.path) {
        (Some(f), _) => f,
        (None, Some(path)) => {
            let bytes = std::fs::read(path).map_err(|e| AppError::Other(format!("couldn't read {path}: {e}")))?;
            serde_json::from_slice(&bytes).map_err(|e| AppError::Other(format!("{path} isn't a scenes file: {e}")))?
        }
        (None, None) => return Err(AppError::Other("give the scenes file (or its path)".into())),
    };
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(true).await?;
    let agent = c4_ops::scenes::lighting_agent(&snap.project).ok_or_else(|| AppError::Other("this project has no Advanced Lighting agent".into()))?;
    let plan = c4_ops::scenes::import(&file, &snap.project, &snap.agents, agent).map_err(AppError::Other)?;
    if plan.ops.is_empty() {
        return Err(AppError::Other(match plan.unmatched.is_empty() {
            true => "the file has no scenes".into(),
            false => format!("none of the file's lights are in this project: {}", plan.unmatched.join("; ")),
        }));
    }
    let mut why = format!("Import {} from {}", plural(file.scenes.len(), "lighting scene"), if file.project.is_empty() { "a file" } else { &file.project });
    if !plan.unmatched.is_empty() {
        why.push_str(&format!(". Not found here: {}", plan.unmatched.join("; ")));
    }
    if let Some(r) = a.reason {
        why = format!("{why}. {r}");
    }
    let r = approvals::propose_reviewed(app, a.director.as_deref(), plan.ops.clone(), Some(why), source).await?;
    let mut out = outcome(&r);
    out["added"] = json!(plan.added);
    out["updated"] = json!(plan.updated);
    out["unmatched"] = json!(plan.unmatched);
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DriverSwapArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The device being replaced.
    pub old: u32,
    /// The device replacing it, already added (add_driver) in the same room.
    pub new: u32,
    /// Corrections to the plan: each old connection (its owner item and connection id) to a
    /// new one, or to nothing to leave that wiring on the old device.
    #[serde(default)]
    pub overrides: Vec<SwapOverride>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SwapOverride {
    pub from_owner: u32,
    pub from_id: u32,
    /// Leave both out to keep this wiring on the old device.
    #[serde(default)]
    pub to_owner: Option<u32>,
    #[serde(default)]
    pub to_id: Option<u32>,
}

fn swap_plan_for(snap: &c4_ops::snapshot::Snapshot, cat: &c4_project::catalog::Catalog, a: &DriverSwapArgs) -> AppResult<c4_ops::swap::SwapPlan> {
    let overrides = a
        .overrides
        .iter()
        .map(|o| ((o.from_owner, o.from_id), o.to_owner.zip(o.to_id)))
        .collect();
    c4_ops::swap::plan(&snap.project, cat, a.old, a.new, &overrides).map_err(AppError::Other)
}

/// How one device's wiring, settings and name would move onto another: read-only.
pub async fn plan_driver_swap(app: &Arc<App>, a: DriverSwapArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    // Fresh: the new device was usually added a moment ago.
    let (snap, cat) = (s.snapshot(true).await?, s.catalog(true).await?);
    let plan = swap_plan_for(&snap, &cat, &a)?;
    let ops = c4_ops::swap::ops(&plan);
    let mut out = json!(plan);
    out["old_name"] = json!(snap.project.name_of(a.old));
    out["new_name"] = json!(snap.project.name_of(a.new));
    out["changes"] = json!(ops.len());
    Ok(out)
}

/// Propose the swap's rewiring as one approval. The old device stays, unwired and renamed.
pub async fn apply_driver_swap(app: &Arc<App>, a: DriverSwapArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(true).await?, s.catalog(true).await?);
    let plan = swap_plan_for(&snap, &cat, &a)?;
    let ops = c4_ops::swap::ops(&plan);
    if ops.is_empty() {
        return Err(AppError::Other("nothing to move: the old device has no wiring, settings or name the new one lacks".into()));
    }
    let mut why = format!("Swap “{}” onto “{}”", snap.project.name_of(a.old), snap.project.name_of(a.new));
    let left = c4_ops::swap::left_behind(&plan).count();
    if left > 0 {
        why.push_str(&format!("; {} stay on the old device", plural(left, "connection")));
    }
    if !plan.code.is_empty() {
        why.push_str(&format!("; {} to redo by hand", plural(plan.code.len(), "programming line")));
    }
    if let Some(r) = a.reason {
        why = format!("{why}. {r}");
    }
    let r = approvals::propose_reviewed(app, a.director.as_deref(), ops, Some(why), source).await?;
    let mut out = outcome(&r);
    out["notes"] = json!(plan.notes);
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RepointArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The device whose programming lines move (a device or one of its proxies).
    pub from: u32,
    /// The device they move to: the same type (same driver or proxy), so the commands fit.
    /// Leave it out of a plan to list the devices that could take them (`candidates`).
    #[serde(default)]
    pub to: Option<u32>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// The project with both devices' live variables, then the plan.
async fn repoint_plan_for(s: &crate::state::Session, a: &RepointArgs, to: u32) -> AppResult<c4_ops::repoint::RepointPlan> {
    let (snap, cat) = (s.snapshot(true).await?, s.catalog(false).await?);
    let mut p = snap.project.clone();
    let mut devices = vec![a.from, to];
    for id in [a.from, to] {
        if let Some(it) = p.item(id) {
            devices.extend(it.children.iter().copied());
        }
    }
    for d in devices {
        if let Ok(live) = s.director.live_variables(d).await {
            p.add_runtime_variables(live);
        }
    }
    c4_ops::repoint::plan(&p, &cat, a.from, to).map_err(AppError::Other)
}

/// Every programming line that acts on one device, and what it becomes on another of the same
/// type: read-only.
pub async fn plan_repoint_programming(app: &Arc<App>, a: RepointArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let Some(to) = a.to else {
        let snap = s.snapshot(false).await?;
        let candidates = c4_ops::repoint::candidates(&snap.project, a.from);
        return Ok(json!({ "from": a.from, "from_name": snap.project.name_of(a.from), "candidates": candidates }));
    };
    Ok(json!(repoint_plan_for(&s, &a, to).await?))
}

/// Propose re-pointing those lines as one approval; each line keeps its place.
pub async fn repoint_programming(app: &Arc<App>, a: RepointArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let to = a.to.ok_or_else(|| AppError::Other("say which device the lines move to (`to`); plan_repoint_programming without it lists the ones that fit".into()))?;
    let plan = repoint_plan_for(&s, &a, to).await?;
    let ops = c4_ops::repoint::ops(&plan);
    if ops.is_empty() {
        let why = if plan.lines.is_empty() {
            format!("no programming acts on “{}”: nothing to re-point", plan.from_name)
        } else {
            format!("none of the {} lines on “{}” can move to “{}”; see the plan for why", plan.lines.len(), plan.from_name, plan.to_name)
        };
        return Err(AppError::Other(why));
    }
    let mut why = format!("Re-point {} from “{}” to “{}”", plural(ops.len(), "programming line"), plan.from_name, plan.to_name);
    if plan.skipped > 0 {
        why.push_str(&format!("; {} stay as they are", plural(plan.skipped, "line")));
    }
    if let Some(r) = a.reason {
        why = format!("{why}. {r}");
    }
    let r = approvals::propose_reviewed(app, a.director.as_deref(), ops, Some(why), source).await?;
    let mut out = outcome(&r);
    out["moved"] = json!(plan.moved);
    out["skipped"] = json!(plan.lines.iter().filter(|l| l.skipped.is_some()).collect::<Vec<_>>());
    out["notes"] = json!(plan.notes);
    Ok(out)
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

pub async fn controller_drivers(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let list = b.list_drivers().await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "drivers": list }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DownloadLogsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Another device's logs (a touch screen, a secondary controller), by device id from
    /// log_sources. Omit for the controller's own.
    #[serde(default)]
    pub device: Option<u32>,
    /// Save it here instead of under `logs/` (the app's Save dialog).
    #[serde(default)]
    #[schemars(skip)]
    pub path: Option<String>,
}

/// A device the controller can fetch logs from (Composer's Tools › Device Logs).
#[derive(Clone, Debug, serde::Serialize)]
pub struct LogSource {
    pub device: u32,
    pub name: String,
    pub room: Option<String>,
    /// Its IP address and system-manager id (`c4:<model>-<mac>`), from its network identity.
    pub address: String,
    pub uuid: String,
    pub online: bool,
    /// The controller openComposer is connected to (its own snapshot).
    pub controller: bool,
}

/// Every device whose logs the controller can fetch: the controller itself, and each device
/// identified as Control4 hardware that runs a system manager (other controllers, touch
/// screens). Composer lists the devices with a connection on the system manager's port 5810;
/// the project's network identities name the same devices, with the address and id it sends.
pub fn log_sources(p: &Project, info: &c4_director::DirectorInfo) -> Vec<LogSource> {
    let mut out = vec![LogSource {
        device: info.device_id,
        name: p.name_of(info.device_id),
        room: p.room_of(info.device_id).map(|r| r.name.clone()),
        address: String::new(),
        uuid: info.uuid.clone(),
        online: true,
        controller: true,
    }];
    for b in &p.network_bindings {
        let st = b.search_type.to_ascii_lowercase();
        let c4_hardware = b.uuid.starts_with("c4:") && (st.contains(":control4_") || st.contains(":uidevice_"));
        if b.address_type != 1 || !c4_hardware || b.device == info.device_id || b.uuid == info.uuid || out.iter().any(|o| o.device == b.device) {
            continue;
        }
        out.push(LogSource {
            device: b.device,
            name: p.name_of(b.device),
            room: p.room_of(b.device).map(|r| r.name.clone()),
            address: b.address.clone(),
            uuid: b.uuid.clone(),
            online: b.status.eq_ignore_ascii_case("online") && !b.address.is_empty(),
            controller: false,
        });
    }
    out
}

/// The devices download_logs can fetch logs from.
pub async fn device_log_sources(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    Ok(json!({ "sources": log_sources(&snap.project, &s.director.info) }))
}

/// Download a controller snapshot (its logs), as Composer's Device Logs › Download does, to
/// `path` or under `logs/` in openComposer's data folder: the controller's own, or another
/// device's, which the controller fetches from that device and passes on. Changes nothing.
pub async fn download_logs(app: &Arc<App>, a: DownloadLogsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let source = match a.device {
        Some(id) => {
            let snap = s.snapshot(false).await?;
            let p = &snap.project;
            // A proxy stands for its device here, as in the tree.
            let parent = p.item(id).and_then(|i| i.parent).filter(|_| p.item(id).is_some_and(|i| i.kind == c4_project::ItemKind::Proxy));
            let found = log_sources(p, &s.director.info).into_iter().find(|r| r.device == id || Some(r.device) == parent);
            Some(found.ok_or_else(|| {
                AppError::Other(format!("#{id} isn't a device the controller can fetch logs from (a controller or touch screen identified in the project); log_sources lists them"))
            })?)
        }
        None => None,
    };
    let b = app.broker(&s).await?;
    let (name, bytes) = match &source {
        Some(src) if !src.controller => {
            if !src.online {
                return Err(AppError::Other(format!("{} is offline, so the controller can't fetch its logs", src.name)));
            }
            b.device_snapshot(Some(&src.address), &src.uuid).await
        }
        _ => b.snapshot().await,
    }
    .map_err(|e| AppError::Other(e.to_string()))?;
    let files = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| AppError::Other(format!("the controller's snapshot isn't a readable zip: {e}")))?
        .len();
    let path = match a.path {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            let dir = app.paths.data.join("logs");
            std::fs::create_dir_all(&dir).map_err(|e| AppError::Other(format!("can't create {}: {e}", dir.display())))?;
            dir.join(&name)
        }
    };
    std::fs::write(&path, &bytes).map_err(|e| AppError::Other(format!("can't save {}: {e}", path.display())))?;
    let device = source.map(|s| s.name);
    Ok(json!({ "path": path.display().to_string(), "name": name, "kb": (bytes.len() as u64).div_ceil(1024), "files": files, "device": device }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct OsUpdatesArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// A release from `available` to describe instead of the newest.
    #[serde(default)]
    pub release: Option<String>,
}

type Offered = (&'static str, &'static str, c4_updates::Release);

/// The controller's OS as Composer asks the catalog about it: the agent's full string
/// (`4.2.1.757028-res`) when it reported the controller. Without the suffix the catalog also
/// lists `+Composer` builds.
fn os_version(d: &c4_director::Director, devices: &[c4_updates::DeviceStatus]) -> String {
    devices.iter().find(|s| s.id == d.info.device_id).map(|s| s.version.clone()).unwrap_or_else(|| d.info.version.clone())
}

/// The controller releases each catalog offers for the controller's OS, as Composer's Update
/// Manager lists them (one catalog per its dropdown), newest first. Composer looks the list up
/// with the controller's identity and Control4 may hold some releases back; this asks
/// anonymously, so the controller has the last word when it fetches one.
async fn offered(app: &Arc<App>, version: &str) -> AppResult<(Vec<Offered>, Vec<String>)> {
    use c4_updates::{CONTROLLER_CATALOGS, Catalog, controller_releases};
    // One catalog being down shouldn't hide what the other offers.
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    for (label, endpoint) in CONTROLLER_CATALOGS {
        match Catalog::at(app.http.clone(), endpoint).versions(version).await {
            Ok(names) => out.extend(controller_releases(&names).into_iter().map(|r| (label, endpoint, r))),
            Err(e) => errors.push(format!("{label}: {e}")),
        }
    }
    if out.is_empty() && !errors.is_empty() {
        return Err(AppError::Other(errors.join("; ")));
    }
    out.sort_by_key(|(_, _, r)| std::cmp::Reverse(r.version));
    Ok((out, errors))
}

/// Every device the Update Manager agent updates (controllers, touch screens), as it reports them.
async fn os_devices(d: &c4_director::Director, agent: u32) -> AppResult<Vec<c4_updates::DeviceStatus>> {
    let mark = d.ui.mark();
    d.os_update_status(agent).await?;
    // One `device_status` per device, all within a moment of the first.
    let (_, came) = d.ui_replies(agent, mark, Some("device_status"), None, Duration::from_secs(10)).await;
    if !came {
        return Err(AppError::Other("the Update Manager agent didn't report its devices within 10 s; try again".into()));
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut out: Vec<c4_updates::DeviceStatus> = Vec::new();
    for m in d.ui.since(agent, mark).iter().filter(|m| m.command == "device_status") {
        if let Some(s) = c4_updates::DeviceStatus::from_params(&m.params) {
            out.retain(|o| o.id != s.id);
            out.push(s);
        }
    }
    Ok(out)
}

/// The controller OS releases Control4's update catalogs offer this system, which of its devices
/// each would update, and what the newest (or `release`) installs on each. Read-only.
pub async fn os_updates(app: &Arc<App>, a: OsUpdatesArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let info = &s.director.info;
    // Without the agent (a Virtual Director) only the controller's own version is known.
    let devices = match c4_updates::find_agent(p) {
        Some(agent) => os_devices(&s.director, agent).await?,
        None => vec![],
    };
    let (available, errors) = offered(app, &os_version(&s.director, &devices)).await?;
    let name = |d: &c4_updates::DeviceStatus| p.name_of(d.id);
    let updates = |r: &c4_updates::Release| devices.iter().filter(|d| d.changes_with(r)).map(name).collect::<Vec<_>>();

    let chosen = match &a.release {
        Some(want) => Some(
            available
                .iter()
                .find(|(_, _, r)| &r.name == want)
                .ok_or_else(|| AppError::Other(format!("{want} isn't offered for this controller; pick one from `available`")))?,
        ),
        None => available.first(),
    };
    let target = match chosen {
        Some((label, endpoint, r)) => {
            let catalog = c4_updates::Catalog::at(app.http.clone(), endpoint);
            let models = c4_updates::summarize(&catalog.packages(&r.name).await.map_err(|e| AppError::Other(e.to_string()))?);
            // `packages` null: the release has nothing for that model, so the agent can't update it.
            let rows: Vec<Value> = devices
                .iter()
                .filter(|d| d.changes_with(r))
                .map(|d| json!({ "device": name(d), "from": d.version, "packages": models.iter().find(|m| m.device == d.model) }))
                .collect();
            json!({ "release": r.name, "catalog": label, "updates": rows })
        }
        None => Value::Null,
    };
    let devices_json: Vec<Value> = devices
        .iter()
        .map(|d| json!({ "id": d.id, "name": name(d), "model": d.model, "address": d.address, "version": d.version, "online": d.online, "state": d.state }))
        .collect();
    Ok(json!({
        "controller": { "version": info.version },
        "devices": devices_json,
        "available": available.iter().map(|(label, _, r)| json!({ "release": r.name, "catalog": label, "updates": updates(r) })).collect::<Vec<_>>(),
        "target": target,
        "catalog_errors": errors,
    }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartOsUpdateArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A release from os_updates' `available`, e.g. 4.2.1.757028-res.
    pub release: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// Seconds to wait for the agent to accept or refuse it, up to 120. Default 30.
    #[serde(default = "thirty")]
    pub wait_secs: u64,
}

fn thirty() -> u64 {
    30
}

/// Install a controller OS release on the system's devices, as Composer's Update Manager does:
/// the release must be one a catalog offers, from that catalog. Devices already on it are left
/// alone. One approved change; the controller downloads and installs it and reboots the devices.
pub async fn start_os_update(app: &Arc<App>, a: StartOsUpdateArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let agent = c4_updates::find_agent(p).ok_or_else(|| {
        AppError::Other(format!("this project has no Update Manager agent ({}), so it can't be updated from here", c4_updates::AGENT_DRIVER))
    })?;
    let devices = os_devices(&s.director, agent).await?;
    let (available, _) = offered(app, &os_version(&s.director, &devices)).await?;
    let (_, catalog, release) = available
        .iter()
        .find(|(_, _, r)| r.name == a.release)
        .ok_or_else(|| AppError::Other(format!("{} isn't offered for this controller; call os_updates for what is", a.release)))?;
    if let Some(busy) = devices.iter().find(|d| d.state != "Idle") {
        return Err(AppError::Other(format!("{} is {}; wait until it's idle", p.name_of(busy.id), busy.state.to_lowercase())));
    }
    let changes: Vec<String> = devices
        .iter()
        .filter(|d| d.changes_with(release))
        .map(|d| format!("{} ({})", p.name_of(d.id), d.version.trim_end_matches("-res")))
        .collect();
    if changes.is_empty() {
        return Ok(json!({ "status": "not_updated", "message": format!("Every device is already on {}.", release.name) }));
    }
    let op = Op::StartOsUpdate { agent, release: release.name.clone(), catalog: catalog.to_string(), changes };
    let mark = s.director.ui.mark();
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    let mut out = outcome(&r);
    if r.status != Status::Applied || a.wait_secs == 0 {
        return Ok(out);
    }
    // The agent refuses at once with an `ERROR:` message, or says what it will fetch (`update_info`).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(a.wait_secs.min(120));
    let (messages, error, started) = loop {
        let got = s.director.ui.since(agent, mark);
        let messages: Vec<String> = got.iter().filter(|m| m.command == "info_message").filter_map(|m| m.params.get("message").cloned()).collect();
        let error = messages.iter().find(|m| m.starts_with("ERROR")).cloned();
        let started = got.iter().any(|m| m.command == "update_info");
        if error.is_some() || started || tokio::time::Instant::now() >= deadline {
            break (messages, error, started);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    out["messages"] = json!(messages);
    out["started"] = json!(started);
    out["note"] = json!(match (&error, started) {
        (Some(e), _) => format!("The Update Manager agent refused it: {e}"),
        (None, true) => "Updating. Devices restart when done; call os_updates to see their state.".to_string(),
        (None, false) => "The agent hasn't answered yet; call os_updates to see whether devices are updating.".to_string(),
    });
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OsUpdateCheckArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A release from os_updates' `available`, e.g. 4.2.1.757028-res.
    pub release: String,
    /// Seconds to wait for the agent's answer, up to 120 (Composer waits 2 minutes). Default 120.
    #[serde(default = "two_minutes")]
    pub wait_secs: u64,
}

fn two_minutes() -> u64 {
    120
}

/// Ask the Update Manager agent whether the system can move to `release` before updating, as
/// Composer's Update Manager does: its checks, and the drivers the release doesn't allow.
/// Changes nothing. Untested: no controller has answered this question yet.
pub async fn os_update_check(app: &Arc<App>, a: OsUpdateCheckArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let agent = c4_updates::find_agent(p).ok_or_else(|| {
        AppError::Other(format!("this project has no Update Manager agent ({}), so it can't be asked", c4_updates::AGENT_DRIVER))
    })?;
    let devices = os_devices(&s.director, agent).await?;
    let (available, _) = offered(app, &os_version(&s.director, &devices)).await?;
    let (_, catalog, release) = available
        .iter()
        .find(|(_, _, r)| r.name == a.release)
        .ok_or_else(|| AppError::Other(format!("{} isn't offered for this controller; call os_updates for what is", a.release)))?;
    let mark = s.director.ui.mark();
    s.director.evaluate_os_update(agent, &release.name, catalog).await?;
    let wait = a.wait_secs.clamp(1, 120);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait);
    let answer = loop {
        let got = s.director.ui.since(agent, mark);
        if let Some(m) = got.into_iter().rev().find(|m| m.command == "update_evaluation_result") {
            break Some(m);
        }
        if tokio::time::Instant::now() >= deadline {
            break None;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let untested = "This check matches what Composer sends but hasn't been seen answering on a controller yet.";
    let Some(e) = answer.and_then(|m| c4_updates::parse_evaluation(m.params.get("xml")?)) else {
        return Ok(json!({ "release": release.name, "answered": false,
            "note": format!("The Update Manager agent didn't answer within {wait} s. {untested}") }));
    };
    let blocked: Vec<Value> = e
        .tests
        .iter()
        .flat_map(|t| &t.disallowed_drivers)
        .map(|d| json!({ "device": d.device, "name": d.device.map(|id| p.name_of(id)).unwrap_or_else(|| d.name.clone()), "room": d.location, "driver": d.file }))
        .collect();
    Ok(json!({
        "release": release.name, "answered": true, "can_update": e.can_update, "status": e.status,
        "tests": e.tests, "disallowed_drivers": blocked, "note": untested,
    }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CancelOsUpdateArgs {
    #[serde(default)]
    pub director: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Cancel an OS update that is waiting to start, as Composer's Update Manager does. One
/// approved change. Untested: no controller has answered it yet.
pub async fn cancel_os_update(app: &Arc<App>, a: CancelOsUpdateArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let snap = s.snapshot(false).await?;
    let agent = c4_updates::find_agent(&snap.project).ok_or_else(|| {
        AppError::Other(format!("this project has no Update Manager agent ({})", c4_updates::AGENT_DRIVER))
    })?;
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::CancelOsUpdate { agent }], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MediaChannelsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The tuner (an AM/FM, cable, satellite or UHF/VHF device), or a device whose only proxy is one.
    pub device: u32,
}

/// A tuner's channel list, as Composer's Media › Channels shows it: every station and channel
/// Director's media database holds for it, sorted by number.
pub async fn media_channels(app: &Arc<App>, a: MediaChannelsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    let p = &snap.project;
    let (device, search, kind) = views::tuner(p, &cat, a.device).ok_or_else(|| {
        AppError::Other(format!("“{}” keeps no channel list: its driver declares no broadcast search type (tuners do)", p.name_of(a.device)))
    })?;
    let channels = s.director.channels(device).await?;
    // The project's other tuners, to copy a list from (Channels › Copy from).
    let mut others: Vec<(String, Value)> = p
        .items
        .keys()
        .filter_map(|&id| views::tuner(p, &cat, id).filter(|(t, _, _)| *t == id && id != device))
        .map(|(t, search, kind)| {
            let name = p.name_of(t);
            let room = p.room_of(t).map(|r| r.name.clone());
            (name.to_lowercase(), json!({ "device": t, "name": name, "room": room, "search_type": search, "kind": kind }))
        })
        .collect();
    others.sort_by(|a, b| a.0.cmp(&b.0));
    let others: Vec<Value> = others.into_iter().map(|(_, v)| v).collect();
    Ok(json!({ "device": device, "name": p.name_of(device), "search_type": search, "default_kind": kind, "channels": channels, "others": others }))
}

/// The controller's digital-media scan settings (Composer's Media › Scanning), and the storage
/// devices it could scan. Untested on a controller: the Virtual Director doesn't serve them.
pub async fn media_scan_settings(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let schedule = s.director.media_scan_schedule().await?;
    // Network shares, USB and eSATA disks are storage devices of their own; the controller has
    // its own storage too.
    let mut storage: Vec<Value> = vec![json!({ "id": s.director.info.device_id, "name": p.name_of(s.director.info.device_id) })];
    storage.extend(
        p.items
            .values()
            .filter(|i| i.driver.as_deref().is_some_and(|d| d.to_ascii_lowercase().contains("mediastorage")))
            .map(|i| json!({ "id": i.id, "name": p.name_of(i.id), "room": p.room_of(i.id).map(|r| r.name.clone()) })),
    );
    Ok(json!({ "schedule": schedule, "storage": storage, "note": "Media scanning matches what Composer sends but is untested on a controller." }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LogLevelArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// A logger, e.g. `director`, or `driver_debug_nl` for drivers' debug output. Omit to list
    /// every logger.
    #[serde(default)]
    pub logger: Option<String>,
    /// Set `logger` to this level: fatal, emerg, alert, crit, error, warning, notice, info,
    /// debug, trace, or default (back to the global default). Omit to read.
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// The controller's log levels, as Composer's controller Logging tab shows them, or one
/// logger set to `level` (one approved change; no restore point, as no project data changes).
pub async fn log_level(app: &Arc<App>, a: LogLevelArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let Some(level) = a.level else {
        return Ok(json!({ "loggers": app.loggers(&s, a.logger.as_deref()).await? }));
    };
    let logger = a.logger.ok_or_else(|| AppError::Other("name the logger to set, e.g. director".into()))?;
    app.ensure_writable(&app.resolve_director(a.director.as_deref())?)?;
    let r = approvals::propose(app, a.director.as_deref(), vec![Op::SetLogLevel { logger, level }], a.reason, source).await?;
    let mut out = outcome(&r);
    // The readback the change was checked against.
    out["notes"] = json!(r.applied.iter().flat_map(|x| x.notes.clone()).collect::<Vec<_>>());
    Ok(out)
}

pub fn library_drivers(app: &App) -> Value {
    json!({ "drivers": crate::library::list(app) })
}

pub fn import_driver(app: &App, a: ImportDriverArgs) -> AppResult<Value> {
    let d = crate::library::import(app, std::path::Path::new(&a.path))?;
    Ok(serde_json::to_value(d).unwrap_or_default())
}

// A file installed directly on the controller need not exist in the local library.
fn device_label(a: &AddDriverArgs, installed: Option<&Value>, local: Option<&str>) -> String {
    let controller = installed.and_then(|info| info.get("name")?.as_str());
    [a.name.as_deref(), controller, local].into_iter().flatten()
        .find(|name| !name.trim().is_empty()).unwrap_or(&a.filename).to_owned()
}

#[cfg(test)]
mod device_label_tests {
    use super::*;

    #[test]
    fn installed_driver_uses_its_display_name_without_a_library_entry() {
        let mut args: AddDriverArgs = serde_json::from_value(json!({"room": 1, "filename": "sample.c4z"})).unwrap();
        let info = json!({"name": "Sample Device"});
        assert_eq!(device_label(&args, Some(&info), None), "Sample Device");
        assert_eq!(device_label(&args, Some(&Value::Null), Some("Local")), "Local");
        assert_eq!(device_label(&args, None, None), "sample.c4z");
        args.name = Some("Custom".into());
        assert_eq!(device_label(&args, Some(&info), Some("Local")), "Custom");
    }
}

/// Add a device for a driver file, installing the file first if the controller lacks it
/// (from the library or another connected Director), optionally identifying it on the
/// network — one approval for all of it.
pub async fn add_driver(app: &Arc<App>, a: AddDriverArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let mut ops = Vec::new();
    let installed = match app.broker(&s).await {
        Ok(b) => b.driver_info(&a.filename).await.map_err(|e| AppError::Other(e.to_string()))?,
        // Without the web API we can't install; Director will say if the file is missing.
        Err(_) => Some(Value::Null),
    };
    if installed.as_ref().is_some_and(|info| info["isAgent"] == true) {
        return Err(crate::driver_agents::in_room(&a.filename));
    }
    let meta = if installed.is_none() {
        let named = match a.from.as_deref() {
            Some(from) => Some(driver_bytes(app, &a.filename, from).await?),
            None => None,
        };
        let (bytes, from) = match named.or_else(|| crate::library::find(app, &a.filename).map(|(bytes, d)| (bytes, d.source_label().into()))) {
            Some(found) => found,
            None => match from_other_director(app, &s.id, &a.filename).await {
                Some(found) => found,
                None => online_driver(app, &a.filename).await.map_err(|e| {
                    AppError::Other(format!(
                        "{e}. It isn't on this controller, in the driver library or on another connected \
                         Director either; import the file into the library first."
                    ))
                })?,
            },
        };
        let parsed = c4_drivers::LocalDriver::read(&a.filename, &bytes);
        ops.push(Op::InstallDriver { filename: a.filename.clone(), source: from, bytes });
        parsed
    } else {
        crate::library::index(app).remove(&a.filename.to_ascii_lowercase()).map(|d| d.meta)
    };
    if meta.as_ref().is_some_and(|d| d.is_agent) && installed.as_ref().is_none_or(Value::is_null) {
        return Err(crate::driver_agents::in_room(&a.filename));
    }
    let name = device_label(&a, installed.as_ref(), meta.as_ref().map(|m| m.name.as_str()));
    ops.push(Op::AddDevice { room: a.room, name, driver: a.filename.clone() });
    if let Some(id) = a.identify {
        let binding = id.binding.or_else(|| meta.as_ref().and_then(|m| m.network_bindings.first().copied())).unwrap_or(6001);
        ops.push(Op::AddNetworkBinding {
            device: 0,
            binding,
            address_type: id.address_type.unwrap_or(1),
            address: id.address,
            search_type: id.search_type,
        });
    }
    let r = approvals::propose(app, Some(&s.id), ops, a.reason, source).await?;
    let mut out = outcome(&r);
    let created: Vec<u32> = r.applied.iter().flat_map(|x| x.created.iter().copied()).collect();
    if !created.is_empty() {
        // A second card, after the first: the device has to exist before it can take colours.
        if let Some(l) = Box::pin(crate::lighting_defaults::after_add(app, &s.id, &created, source)).await {
            out["lighting_defaults"] = l;
        }
    }
    Ok(out)
}

pub(crate) async fn from_other_director(app: &Arc<App>, except: &str, filename: &str) -> Option<(Vec<u8>, String)> {
    for id in app.connected().await.into_iter().filter(|id| id != except) {
        let Ok(s) = app.session(Some(&id)).await else { continue };
        let Ok(b) = app.broker(&s).await else { continue };
        if let Ok(Some(bytes)) = b.download_driver(filename).await {
            let _ = crate::library::store(app, filename, &bytes);
            return Some((bytes, format!("Director {}", s.director.info.name)));
        }
    }
    None
}

pub fn ui_context(app: &App) -> Value {
    let ctx = app.ui.read().unwrap().clone();
    if ctx.is_null() {
        json!({ "note": "the openComposer window hasn't reported what it shows (is it open?)" })
    } else {
        ctx
    }
}

pub fn ui_show(app: &App, a: UiShowArgs) -> AppResult<Value> {
    app.emit("ui-command", &a);
    Ok(json!({ "ok": true, "shown": a }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct IconsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Driver files to get icons for; omit for every driver in the project.
    #[serde(default)]
    pub filenames: Option<Vec<String>>,
}

/// Driver icons as data URLs. A .c4z carries its own icon, which the controller serves from
/// the package's www folder; .c4i drivers use Composer's stock images (not on the controller),
/// so they get none and the UI shows a generic icon for their proxy type.
pub async fn driver_icons(app: &Arc<App>, a: IconsArgs) -> AppResult<Value> {
    use base64::Engine;
    let s = app.session(a.director.as_deref()).await?;
    let cat = s.catalog(false).await?;
    let snap = s.snapshot(false).await?;
    // driver file → (declared icon path, one item using it)
    let mut wanted: std::collections::BTreeMap<String, (Option<String>, Option<u32>)> = Default::default();
    for it in snap.project.items.values() {
        if let Some(d) = &it.driver {
            let declared = cat.devices.get(&it.id).and_then(|i| i.icon.clone());
            let e = wanted.entry(d.clone()).or_insert((None, None));
            e.0 = e.0.take().or(declared);
            e.1.get_or_insert(it.id);
        }
    }
    if let Some(list) = a.filenames {
        let keep: std::collections::HashSet<String> = list.iter().map(|f| f.to_lowercase()).collect();
        for f in list {
            wanted.entry(f).or_insert((None, None));
        }
        wanted.retain(|k, _| keep.contains(&k.to_lowercase()));
    }
    let host = s.director.info.host.clone();
    let http = app.http_to(&app.resolve_director(Some(&s.id))?)?;
    let mut cache = s.icons.lock().await;
    let todo: Vec<_> = wanted.into_iter().filter(|(f, _)| !cache.contains_key(f)).collect();
    let mut set = tokio::task::JoinSet::new();
    for (file, (path, _)) in &todo {
        if !file.to_lowercase().ends_with(".c4z") {
            continue;
        }
        let stem = file.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| file.clone());
        let path = path.clone().unwrap_or_else(|| "icons/device_sm.png".into());
        let (http, host, file) = (http.clone(), host.clone(), file.clone());
        set.spawn(async move {
            let url = format!("http://{host}/c4z/{stem}/www/{}", path.trim_start_matches('/'));
            let got = async {
                let r = http.get(&url).timeout(std::time::Duration::from_secs(5)).send().await.ok()?;
                if !r.status().is_success() {
                    return None;
                }
                let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("image/png").to_string();
                let bytes = r.bytes().await.ok()?;
                Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
            }
            .await;
            (file, got)
        });
    }
    let mut fetched: HashMap<String, Option<String>> = HashMap::new();
    while let Some(Ok((f, icon))) = set.join_next().await {
        fetched.insert(f, icon);
    }
    // A Virtual Director has no web server for packages; ask its web API per item instead.
    if fetched.values().any(Option::is_none) {
        if let Ok(b) = app.broker(&s).await {
            for (file, (_, item)) in &todo {
                if fetched.get(file).is_some_and(Option::is_none) {
                    if let Some(id) = item {
                        if let Some(icon) = b.item_icon(*id).await {
                            fetched.insert(file.clone(), Some(icon));
                        }
                    }
                }
            }
        }
    }
    for (file, _) in todo {
        cache.insert(file.clone(), fetched.remove(&file).flatten());
    }
    Ok(json!({ "icons": cache.iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v.clone()))).collect::<HashMap<_, _>>() }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CommandArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Device or proxy to send the command to.
    pub device: u32,
    /// Command name as the driver declares it (get_item → commands), e.g. ON, SET_LEVEL.
    pub command: String,
    #[serde(default)]
    pub params: Vec<c4_ops::CodeParam>,
    /// For MUTE_ON with one OUTPUT binding (4000 = output 1), temporarily mute for
    /// 1 to 15 seconds and restore. Requires OUTPUT_nn_MUTE feedback and discrete mute.
    #[serde(default)]
    pub mute_seconds: Option<u64>,
    /// Seconds to watch after sending (default 0: answer at once; at most 60). The answer then
    /// has a `timeline` of the variable changes and Lua output that followed, in order.
    #[serde(default)]
    pub watch_seconds: Option<u64>,
    /// Devices to watch (device, proxy or room ids); default the device the command went to.
    /// A proxy's driver prints under the protocol device, so name both to see its Lua output.
    #[serde(default)]
    pub watch_devices: Vec<u32>,
}

fn supports_output_test(d: &c4_project::catalog::DeviceInfo, port: u32) -> bool {
    let declared = ["MUTE_ON", "MUTE_OFF"].iter().all(|name|
        d.commands.iter().any(|c| &c.name == name && c.params.len() == 1 && c.params[0].name == "OUTPUT"));
    let capability = d.capabilities.get("has_discrete_mute_control").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
    (declared || capability) && d.connections.iter().any(|c| c.id == port && !c.consumer)
}

#[test]
fn capability_only_amplifier_checks_the_actual_output() {
    let mut d = c4_project::catalog::DeviceInfo::default();
    d.capabilities.insert("has_discrete_mute_control".into(), "True".into());
    d.connections.push(c4_project::catalog::ConnectionDef { id: 4000, ..Default::default() });
    assert!(supports_output_test(&d, 4000));
    assert!(!supports_output_test(&d, 4001));
    d.connections[0].consumer = true;
    assert!(!supports_output_test(&d, 4000));
}

fn isolation_variable(command: &str, params: &[c4_ops::CodeParam], seconds: u64) -> Option<String> {
    let [output] = params else { return None };
    let port = output.value.parse::<u32>().ok()?;
    (command == "MUTE_ON" && output.name == "OUTPUT" && output.r#type == "INTEGER"
        && (4000..=4098).contains(&port) && (1..=15).contains(&seconds))
        .then(|| format!("OUTPUT_{:02}_MUTE", port - 3999))
}

#[test]
fn timed_mute_is_discrete_and_bounded() {
    let p = [c4_ops::CodeParam { name: "OUTPUT".into(), value: "4001".into(), r#type: "INTEGER".into() }];
    assert_eq!(isolation_variable("MUTE_ON", &p, 4).as_deref(), Some("OUTPUT_02_MUTE"));
    assert!(isolation_variable("MUTE_TOGGLE", &p, 3).is_none());
    assert!(isolation_variable("MUTE_ON", &[], 4).is_none());
    assert!(isolation_variable("MUTE_ON", &p, 60).is_none());
}

/// Send a command to a device right now (Composer's device control). Commands operate
/// equipment, like a remote, and change nothing in the project, so they are sent at once from
/// any source (the activity log records who sent what). The exception is `LUA_COMMANDS`, which
/// runs code inside the driver: on an Approve Director it waits for an approval card, whoever
/// sends it (the app's Lua console too); Auto and Bypass run it at once. Refused on read-only
/// Directors either way.
pub async fn send_command(app: &Arc<App>, a: CommandArgs, source: &str) -> AppResult<Value> {
    let saved = app.resolve_director(a.director.as_deref())?;
    app.ensure_writable(&saved)?;
    if let Some(seconds) = a.mute_seconds {
        let variable = isolation_variable(&a.command, &a.params, seconds)
            .ok_or_else(|| AppError::Other("Use MUTE_ON with one OUTPUT binding (4000 to 4098) and 1 to 15 seconds.".into()))?;
        if a.watch_seconds.unwrap_or_default() > 0 {
            return Err(AppError::Other("Run a timed mute separately from a command watch.".into()));
        }
        let s = app.session(Some(&saved.id)).await?;
        let device = a.device;
        // Keep the restore alive if the panel closes or the MCP request is cancelled.
        return tokio::spawn(async move {
            let _guard = s.zone_test.try_lock().map_err(|_| AppError::Other("Wait for the current zone test to finish.".into()))?;
            let catalog = s.catalog(false).await?;
            let port = a.params[0].value.parse::<u32>().unwrap_or_default();
            let discrete = catalog.devices.get(&device).is_some_and(|d| supports_output_test(d, port));
            if !discrete {
                return Err(AppError::Other("The driver must declare separate mute and unmute commands for each output.".into()));
            }
            let read = || async {
                let vars = s.director.live_variables(device).await?;
                Ok::<_, AppError>(vars.iter().find(|v| v.name == variable).map(|v| v.value.clone()))
            };
            if read().await?.as_deref() != Some("0") {
                return Err(AppError::Other(format!("Cannot confirm {variable} is unmuted. No command sent.")));
            }
            let send = |command: &str| Op::SendCommand { device, command: command.into(), params: a.params.clone() };
            let sent = send("MUTE_ON").apply(&s.director, None).await;
            // A missing reply can still mean the mute landed. Always try to restore.
            let end = tokio::time::Instant::now() + Duration::from_secs(seconds);
            let mut confirmed = false;
            if sent.is_ok() {
                tokio::time::sleep(Duration::from_millis(450)).await;
                confirmed = matches!(tokio::time::timeout_at(end, read()).await, Ok(Ok(Some(v))) if v == "1");
                tokio::time::sleep_until(end).await;
            }
            send("MUTE_OFF").apply(&s.director, None).await.map_err(|e| AppError::Other(format!("Check {variable} manually. Restore failed ({e}).")))?;
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if read().await.ok().flatten().as_deref() == Some("0") {
                    if sent.is_err() || !confirmed {
                        return Err(AppError::Other("Output is unmuted. The temporary mute was not confirmed.".into()));
                    }
                    return Ok(json!({ "status": "sent", "reply": ["Output is unmuted"], "restored": true }));
                }
            }
            Err(AppError::Other(format!("Check {variable} manually. The driver did not confirm unmute.")))
        }).await.map_err(|e| AppError::Other(e.to_string()))?;
    }
    let watch = std::time::Duration::from_secs(a.watch_seconds.unwrap_or(0).min(60));
    let mut devices = if a.watch_devices.is_empty() { vec![a.device] } else { a.watch_devices };
    devices.sort_unstable();
    devices.dedup();
    let lua = is_lua(&a.command);
    let op = Op::SendCommand { device: a.device, command: a.command, params: a.params };
    let s = app.session(Some(&saved.id)).await?;
    // Marked before sending, so what the command sets off is told apart from what came before.
    let (lua_mark, variable_mark) = (s.director.lua.mark(), s.director.variables.mark());
    let (mut out, sent, reply_ms) = if lua {
        let r = approvals::propose_command(app, Some(&saved.id), op, Some("Run Lua in the driver".into()), source).await?;
        if r.status != Status::Applied {
            return Ok(outcome(&r));
        }
        let notes: Vec<Value> = r.applied.iter().flat_map(|x| x.notes.iter()).map(|n| c4_director::reply_json(n)).collect();
        // The project isn't re-read after Lua (it would make every run take seconds); a run
        // that called C4 setters can ask for that with refresh_project.
        let out = json!({ "status": "sent", "reply": notes, "approval_id": r.id,
            "note": "The project wasn't re-read. If this Lua changed it (C4:Set… and the like), call refresh_project." });
        // Timed from the decision: the wait for a click isn't the driver's.
        (out, std::time::Instant::now(), None)
    } else {
        let sent = std::time::Instant::now();
        let r = op.apply(&s.director, None).await?;
        let reply_ms = sent.elapsed().as_millis();
        (json!({ "status": "sent", "reply": r.notes.iter().map(|n| c4_director::reply_json(n)).collect::<Vec<_>>() }), sent, Some(reply_ms))
    };
    if watch.is_zero() {
        return Ok(out);
    }
    tokio::time::sleep(watch.saturating_sub(sent.elapsed())).await;
    let ms = |at: std::time::Instant| at.saturating_duration_since(sent).as_millis();
    let mut timeline: Vec<(u128, Value)> = Vec::new();
    for d in &devices {
        let names = variable_names(&s, *d).await;
        let (changes, _) = s.director.variables.snapshot(&[*d]);
        for c in changes.into_iter().filter(|c| c.seq > variable_mark) {
            let name = names.get(&c.variable).cloned();
            timeline.push((ms(c.at), json!({ "ms": ms(c.at), "device": d, "variable": c.variable, "name": name, "value": c.value })));
        }
        for l in s.director.lua.lines(*d, None).into_iter().filter(|l| l.seq > lua_mark) {
            timeline.push((ms(l.at), json!({ "ms": ms(l.at), "device": d, "lua": l.text })));
        }
    }
    timeline.sort_by_key(|(at, _)| *at);
    if let Some(ms) = reply_ms {
        out["reply_ms"] = json!(ms);
    }
    out["watched_seconds"] = json!(watch.as_secs());
    out["watched_devices"] = json!(devices);
    out["timeline"] = Value::Array(timeline.into_iter().map(|(_, e)| e).collect());
    if out["timeline"].as_array().is_some_and(Vec::is_empty) {
        out["hint"] = json!("Nothing changed and nothing printed on the watched devices. A proxy's driver prints under \
            its protocol device, and most drivers print only with their debug property on; watch both, or a longer time. \
            A proxy ignores a command or param name it doesn't know, without an error, so check the names too.");
    }
    Ok(out)
}

/// Whether a command runs Lua in the driver (Composer's Lua tab sends this).
fn is_lua(command: &str) -> bool {
    command.trim().eq_ignore_ascii_case("LUA_COMMANDS")
}

#[cfg(test)]
mod lua_gate_tests {
    #[test]
    fn only_lua_commands_are_gated() {
        assert!(super::is_lua("LUA_COMMANDS"));
        assert!(super::is_lua(" lua_commands "));
        assert!(!super::is_lua("ON"));
        assert!(!super::is_lua("LUA_OUTPUT"));
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StateArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub device: u32,
}

/// A device's variables as they are right now (power, level, input…), for control panels.
pub async fn device_state(app: &Arc<App>, a: StateArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let v = s.director.read("GetVariablesByDevice", &[("iddevice".into(), json!(a.device))]).await?;
    Ok(json!({ "device": a.device, "variables": v }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeviceReadArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Device, room or proxy to read from.
    pub device: u32,
    /// A read-only device command — `GET_*` or `IS_*`. e.g. `GET_AUDIO_MEDIA` to browse what
    /// a room can play (the media list Composer shows), `GET_VOLUME_LEVEL`, `IS_MUTED`. A
    /// command that changes something is refused here; send those through `send_command`.
    pub command: String,
    /// Command params as `{name, type, value}`, e.g. a browse cursor for `GET_AUDIO_MEDIA`.
    #[serde(default)]
    pub params: Vec<c4_ops::CodeParam>,
}

/// Read a device/room/proxy with a `GET_*`/`IS_*` command and return its reply — how Composer
/// browses audio media or reads a device's live settings. No approval: it only reads. This is
/// how an MCP client browses media (`GET_AUDIO_MEDIA`) to play a station into a room without
/// the Composer UI.
pub async fn device_read(app: &Arc<App>, a: DeviceReadArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let params: Vec<(&str, &str, &str)> =
        a.params.iter().map(|p| (p.name.as_str(), p.r#type.as_str(), p.value.as_str())).collect();
    let reply = s.director.device_read(a.device, &a.command, &params).await?;
    Ok(json!({ "device": a.device, "command": a.command, "reply": reply }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HistoryArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Only this device's records (a proxy or device id, as the records name it).
    #[serde(default)]
    pub device: Option<u32>,
    /// Only this category, e.g. `Lock`, `Locks & Sensors`, `Identity`.
    #[serde(default)]
    pub category: Option<String>,
    /// Only records from this time on, ms since the epoch.
    #[serde(default)]
    pub since_ms: Option<u64>,
    /// How many records, newest first. Default 20, at most 200.
    #[serde(default)]
    pub limit: Option<u32>,
    /// Skip this many of the newest records first (paging).
    #[serde(default)]
    pub offset: Option<u32>,
}

/// The History agent's records, newest first: what Composer's History Agent › History Data
/// and the app's History list show (lock and door changes, sign-ins, driver updates, …).
/// Read-only.
pub async fn history(app: &Arc<App>, a: HistoryArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let agent = snap
        .project
        .items
        .values()
        .find(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("control4_agent_history.c4i")))
        .map(|i| i.id)
        .ok_or_else(|| AppError::Other("this project has no History agent".into()))?;
    let (device, since) = (a.device.map(|d| d.to_string()), a.since_ms.map(|t| t.to_string()));
    let mut filters: Vec<(&str, &str)> = Vec::new();
    if let Some(d) = &device {
        filters.push(("DEVICE_ID", d));
    }
    if let Some(c) = &a.category {
        filters.push(("CATEGORY", c));
    }
    if let Some(t) = &since {
        filters.push(("BEGIN_TS", t));
    }
    let limit = a.limit.unwrap_or(20).clamp(1, 200);
    let page = s.director.history_events(agent, &filters, limit, a.offset.unwrap_or(0)).await?;
    Ok(json!({ "agent": agent, "events": page }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MediaArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// Room id (from project_overview / network paths), e.g. the GARAGE room.
    pub room: u32,
}

/// What a room can play — its Watch/Listen source lists from the controller's REST API, the
/// same list Control4's navigator and real Composer show. Audio sources (TuneIn, etc.) are
/// under `listen_devices`. Read-only.
pub async fn media_sources(app: &Arc<App>, a: MediaArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let media = b.room_media(a.room).await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "room": a.room, "media": media }))
}

/// What a room's navigators show and hide, menu by menu (Watch, Listen, Lights, Comfort,
/// Security, Cameras…), from the project, each menu in the order navigators list it. Change one
/// with the `set_room_visibility` op; `copy_room_navigator` copies a room's menus to others.
pub async fn room_navigator(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    views::navigator(&snap.project, a.id).ok_or_else(|| AppError::Other(format!("#{} isn't a room in this project", a.id)))
}

/// The project's Identity agent: it keeps each user's settings per room, the wallpaper among them.
fn identity_agent(p: &c4_project::Project) -> Option<u32> {
    p.items.values().find(|i| i.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("control4_agent_identity.c4i"))).map(|i| i.id)
}

/// A room's wallpaper setting as navigators ask for it (`GET_LOCATION_PREFERENCES`, main user):
/// the controller path (`/media/wallpaper/…`), None when it has none.
async fn room_wallpaper_setting(s: &crate::state::Session, agent: u32, room: u32) -> AppResult<Option<String>> {
    let room = room.to_string();
    let params = [("IDS", "STRING", c4_webapi::WALLPAPER_PREFS), ("LOCATION_ID", "STRING", room.as_str()), ("USERNAME", "STRING", c4_ops::WALLPAPER_USER)];
    let prefs = s.director.device_read(agent, "GET_LOCATION_PREFERENCES", &params).await?;
    Ok(c4_webapi::wallpaper_path(&prefs).map(|served| format!("/media{served}")))
}

/// A wallpaper the controller serves, as a data URL.
async fn wallpaper_data_url(app: &Arc<App>, s: &crate::state::Session, served: &str) -> AppResult<String> {
    let b = app.broker(s).await?;
    let (kind, bytes) = b.get_file(served, "the wallpaper").await.map_err(|e| AppError::Other(e.to_string()))?;
    let kind = kind.filter(|k| k.starts_with("image/")).unwrap_or_else(|| "image/jpeg".into());
    use base64::Engine as _;
    Ok(format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// The wallpaper a room's navigators show, as a data URL: the Identity agent names the file
/// (`GET_LOCATION_PREFERENCES`, a user's settings for a room) and the controller serves it.
/// `wallpaper` is null when the room has none (a hidden room) or there is no Identity agent;
/// `current` is the setting itself, as `wallpapers` and `set_room_wallpaper` name it.
pub async fn room_wallpaper(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let none = json!({ "room": a.id, "wallpaper": null, "path": null, "current": null });
    let s = app.session(a.director.as_deref()).await?;
    let Some(agent) = identity_agent(&s.snapshot(false).await?.project) else { return Ok(none) };
    let Some(current) = room_wallpaper_setting(&s, agent, a.id).await? else { return Ok(none) };
    let served = current.trim_start_matches("/media").to_string();
    let url = wallpaper_data_url(app, &s, &served).await?;
    Ok(json!({ "room": a.id, "wallpaper": url, "path": served, "current": current }))
}

/// The wallpapers rooms can use: Control4's own (`stock`) and those added to this controller
/// (`custom`, a dealer's or yours). Each `path` is what `set_room_wallpaper` takes.
pub async fn wallpapers(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let list = |folder: &'static str, names: Vec<String>| {
        names
            .into_iter()
            .map(|n| {
                let path = format!("/media/wallpaper/onscreen/{folder}/{n}");
                json!({ "label": c4_ops::wallpaper_label(&path), "name": n, "path": path })
            })
            .collect::<Vec<_>>()
    };
    let mut stock = b.wallpapers("default").await.map_err(|e| AppError::Other(e.to_string()))?;
    stock.sort();
    let custom = b.wallpapers("custom").await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "stock": list("default", stock), "custom": list("custom", custom) }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WallpaperArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A wallpaper's `path` from `wallpapers`.
    pub path: String,
}

/// One wallpaper image, as a data URL (for showing it). Read-only.
pub async fn wallpaper_image(app: &Arc<App>, a: WallpaperArgs) -> AppResult<Value> {
    if !c4_ops::is_wallpaper_path(&a.path) {
        return Err(AppError::Other(format!("“{}” isn't a wallpaper path from wallpapers", a.path)));
    }
    let s = app.session(a.director.as_deref()).await?;
    let url = wallpaper_data_url(app, &s, a.path.trim_start_matches("/media")).await?;
    Ok(json!({ "path": a.path, "image": url }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetRoomWallpaperArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub room: u32,
    /// A `path` from `wallpapers`; omit (or null) to clear the room's wallpaper.
    #[serde(default)]
    pub wallpaper: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Set the wallpaper a room's navigators show, as Composer's UI Configuration agent does.
/// Needs approval; undo puts back the one it had.
pub async fn set_room_wallpaper(app: &Arc<App>, a: SetRoomWallpaperArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let agent = identity_agent(&s.snapshot(false).await?.project).ok_or_else(|| AppError::Other("this project has no Identity agent, which keeps room wallpapers".into()))?;
    let before = room_wallpaper_setting(&s, agent, a.room).await?;
    let op = Op::SetRoomWallpaper { room: a.room, agent, wallpaper: a.wallpaper, before };
    let r = approvals::propose(app, a.director.as_deref(), vec![op], a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddWallpaperArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// File name on the controller, e.g. `beach.jpg` (.jpg or .png; letters, digits, - _ . and spaces).
    pub name: String,
    /// The image: an absolute path on this computer to a .jpg or .png, best 1920×1080 (16:9).
    #[serde(default)]
    pub file: Option<String>,
    /// Or the image itself, base64 (what the openComposer window sends).
    #[serde(default)]
    #[schemars(skip)]
    pub data: Option<String>,
    /// Also show it in this room.
    #[serde(default)]
    pub room: Option<u32>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Add a wallpaper image to the controller, as Composer's "Add Dealer Image" does, so any room
/// can use it; with `room`, that room shows it straight away. Needs approval.
pub async fn add_wallpaper(app: &Arc<App>, a: AddWallpaperArgs, source: &str) -> AppResult<Value> {
    const MAX: usize = 8 << 20;
    let bytes = match (&a.file, &a.data) {
        (Some(path), _) => {
            let p = std::path::Path::new(path);
            if !p.is_absolute() {
                return Err(AppError::Other("file needs an absolute path".into()));
            }
            std::fs::read(p).map_err(|e| AppError::Other(format!("can't read {path}: {e}")))?
        }
        (None, Some(d)) => {
            use base64::Engine as _;
            let d = d.split_once(',').map_or(d.as_str(), |(_, b)| b);
            base64::engine::general_purpose::STANDARD.decode(d.trim()).map_err(|e| AppError::Other(format!("the image isn't base64: {e}")))?
        }
        (None, None) => return Err(AppError::Other("give the image as file (a path on this computer)".into())),
    };
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    if !(is_jpeg || is_png) {
        return Err(AppError::Other("the image must be a JPEG or PNG".into()));
    }
    if bytes.len() > MAX {
        return Err(AppError::Other(format!("the image is {} MB; keep wallpapers under 8 MB (1920×1080 JPEGs are well under 1 MB)", bytes.len() >> 20)));
    }
    let mut ops = vec![Op::AddWallpaper { name: a.name.clone(), bytes }];
    if let Some(room) = a.room {
        let s = app.session(a.director.as_deref()).await?;
        let agent = identity_agent(&s.snapshot(false).await?.project).ok_or_else(|| AppError::Other("this project has no Identity agent, which keeps room wallpapers".into()))?;
        let before = room_wallpaper_setting(&s, agent, room).await?;
        ops.push(Op::SetRoomWallpaper { room, agent, wallpaper: Some(format!("/media/wallpaper/onscreen/custom/{}", a.name)), before });
    }
    let r = approvals::propose(app, a.director.as_deref(), ops, a.reason, source).await?;
    Ok(outcome(&r))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoveWallpaperArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// A custom wallpaper's file `name` from `wallpapers`.
    pub name: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Delete a wallpaper added to the controller; rooms showing it go back to none, as
/// Composer's "Delete Dealer Image" does. Needs approval.
pub async fn remove_wallpaper(app: &Arc<App>, a: RemoveWallpaperArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let path = format!("/media/wallpaper/onscreen/custom/{}", a.name);
    let mut ops = vec![];
    if let Some(agent) = identity_agent(&snap.project) {
        let rooms: Vec<u32> = snap.project.items.values().filter(|i| i.kind == c4_project::ItemKind::Room).map(|i| i.id).collect();
        for room in rooms {
            if room_wallpaper_setting(&s, agent, room).await?.as_deref() == Some(path.as_str()) {
                ops.push(Op::SetRoomWallpaper { room, agent, wallpaper: None, before: Some(path.clone()) });
            }
        }
    }
    ops.push(Op::RemoveWallpaper { name: a.name });
    let r = approvals::propose(app, a.director.as_deref(), ops, a.reason, source).await?;
    Ok(outcome(&r))
}

/// The menus a room's navigators show right now, as the controller hands them out (the UI
/// Configuration agent's `experiences`): each menu's kind, its room list and its sources in
/// order. Hidden devices and sources with no AV path to the room are already left out.
pub async fn room_live_menus(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let ui = b.ui_configuration().await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "room": a.id, "menus": c4_webapi::room_menus(&ui, a.id) }))
}

/// A room's live state over the REST API — now-playing and the selected source (the variable
/// bus `GET /api/v1/items/:id/variables`). Pass the room id. Read-only.
pub async fn now_playing(app: &Arc<App>, a: MediaArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let b = app.broker(&s).await?;
    let vars = b.item_variables(a.room).await.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(json!({ "room": a.room, "variables": vars }))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TabsArgs {
    #[serde(default)]
    pub director: Option<String>,
    pub device: u32,
}

/// What Composer's own editor for a built-in agent shows (Scheduler events, Advanced
/// Lighting scenes, announcements, wake/sleep rooms, notification templates), read live
/// from the agent. `view` is null for agents Composer shows with the generic tabs only.
pub async fn agent_view(app: &Arc<App>, a: ItemArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let (snap, cat) = (s.snapshot(false).await?, s.catalog(false).await?);
    crate::agent_views::view(&s.director, &snap.project, &snap.agents, &cat, a.id).await
}

/// Re-read the project from Director now (after something outside openComposer may have
/// changed it, such as Lua run in a driver) and tell the window. Read-only.
pub async fn refresh_project(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    s.invalidate().await;
    let snap = s.snapshot(true).await?;
    app.emit("project-changed", json!({ "director": s.id }));
    Ok(json!({ "project": snap.project.name, "items": snap.project.items.len() }))
}

/// Keep built-ins usable even when the controller cannot list its DriverWorks files.
pub async fn agent_catalog(app: &Arc<App>, a: DirectorArg) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    // Use the same project view as Design. Proposing and applying the addition
    // each recheck the live project before a duplicate could be created.
    let snap = s.snapshot(false).await?;
    let p = &snap.project;
    let rows: Vec<Value> = c4_ops::agents::AgentKind::ALL
        .iter()
        .map(|k| {
            let have = p
                .items
                .values()
                .find(|i| i.kind == c4_project::ItemKind::Agent && i.driver.as_deref().and_then(c4_ops::agents::AgentKind::from_driver) == Some(*k));
            serde_json::json!({ "kind": k, "title": k.title(), "driver": k.driver_file(), "id": have.map(|i| i.id) })
        })
        .collect();
    let mut result = json!({ "agents": rows, "driver_agents": [] });
    // Bound the optional lookup like the handover driver check. The broker's
    // transfer timeout would leave the built-in picker waiting for minutes.
    match tokio::time::timeout(Duration::from_secs(10), crate::driver_agents::catalog(app, &s, p)).await {
        Ok(Ok((rows, conflicts))) => {
            result["driver_agents"] = Value::Array(rows);
            if !conflicts.is_empty() {
                result["driver_error"] = json!(conflicts.join(" "));
            }
        }
        Ok(Err(e)) => result["driver_error"] = json!(format!("Couldn't list DriverWorks agents. {e}")),
        Err(_) => result["driver_error"] = json!("DriverWorks agent lookup timed out. Check the controller web API and try again."),
    }
    Ok(result)
}

/// The web tabs a device's driver declares, as URLs to open in the app (see `webui`).
pub async fn driver_tabs(app: &Arc<App>, a: TabsArgs) -> AppResult<Value> {
    crate::webui::tabs(app, a.director.as_deref(), a.device).await
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DriverDocsArgs {
    #[serde(default)]
    pub director: Option<String>,
    /// The device whose driver to read; a proxy reads its device's driver.
    pub device: u32,
    /// Also return the pictures the page shows, as data URLs by package path, and a PDF page as
    /// base64 in `pdf` (large; the app's Documentation tab asks for them).
    #[serde(default)]
    pub images: bool,
}

/// The installed driver's own documentation, read from its file (the controller's copy, else
/// the driver library), plus its GitHub pages when it comes from Open C4 Drivers. HTML and
/// Markdown come back as the driver wrote them; RTF as simple HTML.
pub async fn driver_docs(app: &Arc<App>, a: DriverDocsArgs) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let mut item = snap.project.item(a.device).ok_or_else(|| AppError::Other(format!("no item #{} in this project", a.device)))?;
    if item.kind == c4_project::ItemKind::Proxy {
        if let Some(dev) = item.parent.and_then(|p| snap.project.item(p)) {
            item = dev;
        }
    }
    let file = item.driver.clone().filter(|f| !f.is_empty()).ok_or_else(|| AppError::Other(format!("{} has no driver file", item.name)))?;
    let (device, name) = (item.id, item.name.clone());
    // The registry lookup is a small static file; it runs beside the package download.
    let (pkg, listing) = tokio::join!(crate::webui::driver_package(app, &s.id, &file), c4_drivers::registry::by_filename(&app.http, &file));
    let mut out = json!({ "device": device, "name": name, "driver": file, "documentation": null });
    if let Ok(Some(l)) = &listing {
        let links = l.links();
        out["registry"] = json!({
            "id": l.id, "name": l.name, "owner": l.owner, "tag": l.tag,
            "repo_url": links.as_ref().map(|x| &x.repo_url),
            "issues_url": links.as_ref().map(|x| &x.issues_url),
            "releases_url": links.as_ref().map(|x| &x.releases_url),
        });
    }
    let Some(pkg) = pkg else {
        out["hint"] = json!(format!("{file} couldn't be read: not on the controller's web API and not in the driver library. Import the file into the library to read its documentation."));
        return Ok(out);
    };
    let Some(d) = c4_drivers::docs::read(&file, &pkg, a.images) else {
        out["hint"] = json!(format!("{file} has no documentation in it."));
        return Ok(out);
    };
    let mut doc = serde_json::to_value(&d).map_err(|e| AppError::Other(e.to_string()))?;
    if a.images {
        use base64::Engine;
        let b64 = &base64::engine::general_purpose::STANDARD;
        let imgs: serde_json::Map<String, Value> =
            d.images.iter().map(|i| (i.path.clone(), json!(format!("data:{};base64,{}", i.mime, b64.encode(&i.bytes))))).collect();
        doc["images"] = Value::Object(imgs);
        if let Some(pdf) = &d.pdf {
            doc["pdf"] = json!(b64.encode(pdf));
        }
    }
    out["documentation"] = doc;
    Ok(out)
}

#[cfg(test)]
mod log_source_tests {
    use super::*;
    use c4_project::{Item, ItemKind, NetworkBinding};

    fn info() -> c4_director::DirectorInfo {
        c4_director::DirectorInfo {
            host: "controller".into(), name: "Main".into(), uuid: "c4:control4_ea1-000fff000001".into(), device_id: 30,
            version: "3.3.3".into(), verified_version: true, server_fingerprint: String::new(),
        }
    }

    fn binding(device: u32, uuid: &str, search_type: &str, address: &str, status: &str) -> NetworkBinding {
        NetworkBinding {
            device, binding: 6001, address_type: 1, address: address.into(), uuid: uuid.into(), search_type: search_type.into(), status: status.into(),
        }
    }

    #[test]
    fn lists_the_controller_and_control4_screens_but_not_other_devices() {
        let mut p = Project::default();
        for (id, name) in [(30, "Main"), (41, "Kitchen Screen"), (42, "Bedroom Screen"), (43, "Receiver"), (44, "Second EA")] {
            p.items.insert(id, Item { id, name: name.into(), kind: ItemKind::Device, parent: None, children: vec![], driver: None, properties: Default::default() });
        }
        p.network_bindings = vec![
            binding(30, "c4:control4_ea1-000fff000001", "c4:control4_ea1:control4_ea1", "127.0.0.1", "online"),
            binding(41, "c4:uidevice_ts_t4-000fff000041", "c4:uidevice_ts_t4:ts_t4_inwall8", "192.168.1.41", "online"),
            binding(42, "c4:uidevice_ts_t4-000fff000042", "c4:uidevice_ts_t4:ts_t4_tabletop8", "", "offline"),
            binding(43, "denon-avr-0005cd", "c4:av_gen:denon:avr-x3800h", "192.168.1.43", "online"),
            binding(44, "c4:control4_ea3-000fff000044", "c4:control4_ea3:control4_ea3", "192.168.1.44", "online"),
        ];
        let got = log_sources(&p, &info());
        let ids: Vec<u32> = got.iter().map(|s| s.device).collect();
        assert_eq!(ids, vec![30, 41, 42, 44]);
        assert!(got[0].controller && got[0].address.is_empty());
        assert_eq!((got[1].address.as_str(), got[1].uuid.as_str(), got[1].online), ("192.168.1.41", "c4:uidevice_ts_t4-000fff000041", true));
        assert!(!got[2].online);
    }
}

#[cfg(test)]
mod batch_update_tests {
    use super::*;
    use c4_updates::driver_update::Evaluation;

    fn ev(restart: bool, overwrite: bool) -> Evaluation {
        Evaluation {
            driver_name: "x".into(),
            update_code: "0".into(),
            can_update_driver: true,
            prompt_overwrite: overwrite,
            prompt_overwrite_message: if overwrite { "Versions are equal".into() } else { String::new() },
            requires_restart: restart,
        }
    }

    fn row(f: &str, new: &str, devices: usize) -> BatchRow {
        BatchRow {
            filename: f.into(),
            name: f.into(),
            current: Some(1),
            new_version: new.into(),
            from: "online".into(),
            source: "Control4's driver database".into(),
            devices: (0..devices).map(|d| json!({ "id": d })).collect(),
            restart: false,
            flags: vec![],
        }
    }

    #[test]
    fn flags_say_what_to_look_at() {
        assert!(batch_flags(&ev(false, false), Some(3), "3.3.3.1-res", Some("2.9.0")).is_empty());
        let f = batch_flags(&ev(true, true), None, "3.3.3.1-res", Some("3.4.0"));
        let kinds: Vec<(&str, bool)> = f.iter().map(|x| (x.kind, x.risky)).collect();
        assert_eq!(kinds, [("restart", false), ("newer_os", true), ("forced", true), ("unknown_version", false)]);
        assert_eq!(f[1].message, "needs OS 3.4.0 or later; this controller runs 3.3.3.1");
        assert_eq!(f[2].message, "forced: Versions are equal");
    }

    #[test]
    fn report_per_driver_continues_past_a_failure() {
        let rows = [row("a.c4z", "5", 2), row("b.c4z", "9", 1), row("c.c4z", "3", 2)];
        let notes = vec!["uploaded a.c4z".to_string(), not_updated_note("b.c4z", "timed out")];
        let mut versions = std::collections::BTreeMap::new();
        versions.insert("a.c4z".to_string(), vec!["5".to_string(), "5".to_string()]);
        versions.insert("b.c4z".to_string(), vec!["8".to_string()]);
        versions.insert("c.c4z".to_string(), vec!["3".to_string(), "2".to_string()]);
        let r = batch_report(&rows, Status::Applied, &notes, None, &versions);
        let got: Vec<(&str, u64)> = r.iter().map(|x| (x["status"].as_str().unwrap(), x["devices_updated"].as_u64().unwrap())).collect();
        assert_eq!(got, [("updated", 2), ("failed", 0), ("waiting", 1)]);
        assert!(r[1]["message"].as_str().unwrap().contains("timed out"));

        // The agent call failed: nothing moved, and each driver says so.
        let r = batch_report(&rows[..1], Status::Failed, &[], Some("the agent didn't take it"), &Default::default());
        assert_eq!((r[0]["status"].as_str(), r[0]["message"].as_str()), (Some("failed"), Some("the agent didn't take it")));
        // Declined: nothing was sent.
        let r = batch_report(&rows[..1], Status::Denied, &[], None, &versions);
        assert_eq!(r[0]["status"], "not_sent");
    }

    #[test]
    fn xml_tags_read_from_driver_xml() {
        let x = "<devicedata><version>12</version><minimum_os_version> 3.1.0 </minimum_os_version></devicedata>";
        assert_eq!(xml_tag(x, "version").as_deref(), Some("12"));
        assert_eq!(xml_tag(x, "minimum_os_version").as_deref(), Some("3.1.0"));
        assert_eq!(xml_tag(x, "creator"), None);
    }
}
