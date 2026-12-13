//! Reading Zigbee meshes: the zserver's answers turned into typed records, with the mesh keys
//! taken out and a health verdict per node.
//!
//! A project can have several meshes: every controller that runs a Zigbee server owns one
//! (an EA-1 with two secondaries has three, each on its own channel). `GetZservers` lists their
//! device ids; each of `GetZigbeeZserverInfo` / `GetZigbeeMeshInfo` / `GetZigbeeZaps` /
//! `GetAllZigbeeNodes` is asked per server and answered by an `OnZigbee*Changed` event whose
//! payload is the zserver's serialised state as XML (see [`crate::director::ZigbeeQuery`]).
//! Composer's Zigbee Network view, its node/mesh/ZAP property sheets and its Zigbee Health page
//! are all drawn from those four answers plus a few `GET_*` device commands to each controller
//! (`GET_ZAP_INFO`, `GET_ZSERVER_ENABLED_EX`, `GET_ZSERVER_CHANNEL_EX`, `GET_ZAP_STATUS_EX`).
//!
//! Encodings seen live on an EA-1 (OS 3.3.3): node and ZAP ids (`lid_`/`id_`) are the EUI-64
//! as a little-endian u64 printed in decimal (so `9766424128364941056` is `000fff00004f8987`,
//! which is also how a Zigbee network binding stores the address); a ZAP's `ip_` is the IPv4
//! address as a big-endian u32; times are seconds since 1970 (UTC), and the per-node
//! "reboots since" stamp is a UTC date and time.
//!
//! The mesh and ZAP answers carry the mesh's network key, its preconfigured link key and the
//! trust centre's keys. Nothing here passes them on: [`redact_json`] and [`redact_text`] blank
//! them, and the typed records never hold them. Anyone with the network key can read and inject
//! traffic on the owner's mesh, and these answers otherwise end up in MCP replies and logs.
//!
//! What this module is NOT: anything that changes the mesh (that is [`crate::zigbee`]), or a
//! copy of Composer's health score. The verdict in [`Node::health`] is openComposer's own,
//! from plain thresholds on the node's counters.

use serde::Serialize;
use serde_json::Value;

/// One controller's Zigbee server and its mesh, as Composer's Zigbee views show it.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Mesh {
    /// The controller's device id (the `iddevice` every Zigbee call for this mesh takes).
    pub server: u32,
    /// The controller's name and room in the project.
    pub name: String,
    pub room: Option<String>,
    /// `GET_ZSERVER_ENABLED_EX` (e.g. `Running`), `GET_ZAP_STATUS_EX`, `GET_ZAP_INFO`.
    pub server_state: Option<String>,
    pub zap_state: Option<String>,
    pub zap_enabled: Option<bool>,
    pub zap_coordinator: Option<bool>,
    /// The zserver's software version and start time.
    pub version: Option<String>,
    pub started: Option<i64>,
    /// `1` = up. [`Mesh::status_text`] says it in words.
    pub status: Option<u32>,
    pub status_text: Option<String>,
    pub channel: Option<u32>,
    /// The short PAN id, as `0x47e0`.
    pub pan_id: Option<String>,
    /// The extended PAN id, as `0xa7ca3e9284b3dbc3`.
    pub extended_pan_id: Option<String>,
    pub zaps: Vec<Zap>,
    pub nodes: Vec<Node>,
    /// Reads that failed for this mesh (a secondary that is offline answers nothing).
    pub errors: Vec<String>,
}

/// A Zigbee access point: a controller's radio that nodes route through.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Zap {
    pub eui: String,
    /// `192.168.1.172:7910`.
    pub address: String,
    pub channel: Option<u32>,
    pub pan_id: Option<String>,
    pub extended_pan_id: Option<String>,
    pub coordinator: bool,
    pub configure_as_coordinator: bool,
    pub status: Option<u32>,
    pub status_text: Option<String>,
    pub short_address: Option<String>,
    pub tx_power: Option<i64>,
    pub stack_version: Option<u32>,
    pub protocol_version: Option<u32>,
    pub stack_id: Option<u32>,
    pub started: Option<i64>,
    pub no_buffer_count: Option<u64>,
    pub rollover_count: Option<u64>,
    /// The project device for this radio (the controller), when a binding names its EUI.
    pub device: Option<DeviceRef>,
}

/// A node on a mesh, with the project device bound to its address.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Node {
    /// The EUI-64, as the network binding stores it (`000fff00004f8987`).
    pub eui: String,
    /// The 16-bit network address, as `0xcb80`.
    pub short_address: Option<String>,
    /// The SDDP-style product id the node announced (`c4:control4_sr250b:C4-SR250B`).
    pub product: String,
    pub firmware: Option<String>,
    pub online: bool,
    pub device_type: Option<String>,
    pub label: Option<String>,
    pub channel: Option<u32>,
    pub rssi: Option<i64>,
    pub rx_lqi: Option<u64>,
    pub battery: Option<u64>,
    pub signal_strength: Option<u64>,
    pub awake: Option<bool>,
    pub max_hops: Option<u64>,
    /// The EUI of the access point the node's route goes through.
    pub zap: Option<String>,
    pub last_contact: Option<i64>,
    pub boot_count: Option<u64>,
    pub reboots: Option<u64>,
    /// When the node's counters were last reset (UTC, `2026-12-01 17:41:08`).
    pub counters_since: Option<String>,
    pub ap_poll_interval: Option<u64>,
    pub parent_poll_interval: Option<u64>,
    pub accepted_packet_failures: Option<u64>,
    pub accepted_packet_successes: Option<u64>,
    pub packet_delivery_failures: Option<u64>,
    pub packet_delivery_successes: Option<u64>,
    pub inbound_unicast: Option<u64>,
    pub inbound_multicast: Option<u64>,
    pub outbound_packets: Option<u64>,
    pub source_route_failures: Option<u64>,
    pub many_to_one_route_failures: Option<u64>,
    pub pending_queue: Option<u64>,
    pub inflight_queue: Option<u64>,
    pub updating: bool,
    pub update_percentage: Option<u64>,
    pub update_failed: bool,
    /// Rates since `counters_since`: accepted-packet and source-route failures per hour, and
    /// reboots per day; `recent_reboots_per_day` is over the node's own sliding window.
    pub accepted_failures_per_hour: Option<f64>,
    pub route_failures_per_hour: Option<f64>,
    pub reboots_per_day: Option<f64>,
    pub recent_reboots_per_day: Option<f64>,
    pub health: Health,
    /// Why the verdict isn't `healthy`, in words.
    pub health_reasons: Vec<String>,
    /// The project device whose Zigbee binding names this node; `None` = not identified.
    pub device: Option<DeviceRef>,
}

#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema, PartialEq, Eq)]
pub struct DeviceRef {
    pub id: u32,
    pub name: String,
    pub room: Option<String>,
    /// The network binding that holds the Zigbee address (what removing the identity takes).
    pub binding: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, schemars::JsonSchema, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    #[default]
    Healthy,
    Warning,
    Critical,
}

/// The EUI-64 a zserver id stands for: its little-endian bytes as hex.
pub fn eui(id: u64) -> String {
    hex::encode(id.to_le_bytes())
}

fn ipv4(n: u32) -> String {
    let b = n.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

fn status_text(s: u32) -> String {
    match s {
        1 => "Mesh up".into(),
        other => format!("status {other}"),
    }
}

/// Zigbee's own node roles; `3` is what the zserver reports for battery remotes (Composer
/// shows it as an end device). Others are left as numbers until seen.
fn device_type(t: u64) -> String {
    match t {
        3 => "end device".into(),
        other => format!("type {other}"),
    }
}

// ---- small XML helpers --------------------------------------------------------------------

fn kid<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(tag))
}
fn text<'a>(n: roxmltree::Node<'a, '_>, tag: &str) -> Option<&'a str> {
    kid(n, tag).and_then(|c| c.text()).map(str::trim).filter(|t| !t.is_empty())
}
fn num<T: std::str::FromStr>(n: roxmltree::Node, tag: &str) -> Option<T> {
    text(n, tag).and_then(|t| t.parse().ok())
}
fn flag(n: roxmltree::Node, tag: &str) -> bool {
    text(n, tag) == Some("1")
}
/// `<lid_><id_>…</id_></lid_>` (or `<id_><id_>…`) → the EUI.
fn nested_eui(n: roxmltree::Node, tag: &str) -> Option<String> {
    kid(n, tag).and_then(|c| num::<u64>(c, "id_")).map(eui)
}
/// The direct `<item>` children of a Boost-style list.
fn items<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(|c| c.has_tag_name("item"))
}
fn parse(xml: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse(xml).ok()
}
fn hex16(v: u32) -> String {
    format!("0x{v:04x}")
}

// ---- the four answers -------------------------------------------------------------------

/// `GetZigbeeZserverInfo`'s payload: the zserver's version and start time.
pub fn parse_server(xml: &str) -> (Option<String>, Option<i64>) {
    let Some(d) = parse(xml) else { return (None, None) };
    let info = d.descendants().find(|n| n.has_tag_name("info_"));
    (info.and_then(|i| text(i, "version_")).map(String::from), info.and_then(|i| num(i, "time_started_")))
}

/// `GetZigbeeMeshInfo`'s payload into `m` (status, channel, PAN ids). The keys it also carries
/// are not read.
pub fn apply_mesh(m: &mut Mesh, xml: &str) {
    let Some(d) = parse(xml) else { return };
    let r = d.root_element();
    m.status = num(r, "status_");
    m.status_text = m.status.map(status_text);
    m.channel = num(r, "channel_");
    m.pan_id = num::<u32>(r, "panid_").map(hex16);
    m.extended_pan_id = kid(r, "xpanid_").and_then(|x| text(x, "addr")).map(|a| format!("0x{a}"));
}

/// `GetZigbeeZaps`'s payload.
pub fn parse_zaps(xml: &str) -> Vec<Zap> {
    let Some(d) = parse(xml) else { return vec![] };
    items(d.root_element())
        .map(|z| {
            let status = num(z, "status_");
            Zap {
                eui: nested_eui(z, "id_").unwrap_or_default(),
                address: match (num::<u32>(z, "ip_"), num::<u32>(z, "port_")) {
                    (Some(ip), Some(port)) => format!("{}:{port}", ipv4(ip)),
                    (Some(ip), None) => ipv4(ip),
                    _ => String::new(),
                },
                channel: num(z, "channel_"),
                pan_id: num::<u32>(z, "panid_").map(hex16),
                extended_pan_id: kid(z, "xpanid_").and_then(|x| text(x, "addr")).map(|a| format!("0x{a}")),
                coordinator: flag(z, "is_coordinator_"),
                configure_as_coordinator: flag(z, "configure_as_coordinator_"),
                status,
                status_text: status.map(status_text),
                short_address: num::<u32>(z, "sid_").map(hex16),
                tx_power: num(z, "radio_tx_power_"),
                stack_version: num(z, "stack_version_"),
                protocol_version: num(z, "protocol_version_"),
                stack_id: num(z, "stack_id_"),
                started: num(z, "time_started_"),
                no_buffer_count: num(z, "no_buffer_count_"),
                rollover_count: num(z, "rollover_count_"),
                device: None,
            }
        })
        .collect()
}

/// `GetAllZigbeeNodes`'s payload. `now` (seconds since 1970) dates the rates.
pub fn parse_nodes(xml: &str, now: i64) -> Vec<Node> {
    let Some(d) = parse(xml) else { return vec![] };
    items(d.root_element()).map(|n| node(n, now)).collect()
}

fn node(n: roxmltree::Node, now: i64) -> Node {
    let since = kid(n, "reboots_reset_time").and_then(ptime);
    let hours = since.as_ref().map(|(_, t)| (now - t) as f64 / 3600.0).filter(|h| *h > 0.0);
    let per_hour = |v: Option<u64>| v.zip(hours).map(|(v, h)| round2(v as f64 / h));
    let reboots = num(n, "reboots_");
    let recent = kid(n, "reboots_histogram_").and_then(|h| h.descendants().find(|c| c.has_tag_name("EventHistogram"))).and_then(|h| {
        let window: f64 = num(h, "windowSize_")?;
        let total: u64 = kid(h, "histogram_").map(|l| items(l).filter_map(|i| i.text()?.trim().parse::<u64>().ok()).sum())?;
        (window > 0.0).then(|| round2(total as f64 / window))
    });
    let has = |t: &str| flag(n, t);
    let mut out = Node {
        eui: nested_eui(n, "lid_").unwrap_or_default(),
        short_address: num::<u32>(n, "sid_").map(hex16),
        product: text(n, "product_").unwrap_or_default().into(),
        firmware: text(n, "fw_ver_").map(String::from),
        online: flag(n, "online_"),
        device_type: num(n, "device_type_").map(device_type),
        label: text(n, "label_").filter(|l| *l != "unknown").map(String::from),
        channel: num(n, "channel_"),
        rssi: if has("has_rssi_") { num(n, "rssi_") } else { None },
        rx_lqi: if has("has_rx_lqi_") { num(n, "rx_lqi_") } else { None },
        battery: if has("has_battery_level_") { num(n, "battery_level_") } else { None },
        signal_strength: num(n, "signal_strength_"),
        awake: num::<u8>(n, "awake_").map(|a| a == 1),
        max_hops: num(n, "max_hops_"),
        zap: kid(n, "routes").and_then(|r| items(r).next()).and_then(|r| nested_eui(r, "zap_")),
        last_contact: num(n, "last_contact_"),
        boot_count: num(n, "boot_count_"),
        reboots,
        counters_since: since.map(|(s, _)| s),
        ap_poll_interval: num(n, "ap_poll_interval_"),
        parent_poll_interval: num(n, "parent_poll_interval_"),
        accepted_packet_failures: num(n, "accepted_packet_failures_"),
        accepted_packet_successes: num(n, "accepted_packet_successes_"),
        packet_delivery_failures: num(n, "packet_delivery_failures_"),
        packet_delivery_successes: num(n, "packet_delivery_successes_"),
        inbound_unicast: num(n, "inbound_unicast_count_"),
        inbound_multicast: num(n, "inbound_multicast_count_"),
        outbound_packets: num(n, "outbound_packet_count_"),
        source_route_failures: num(n, "source_route_failures_"),
        many_to_one_route_failures: num(n, "many_to_one_route_failures_"),
        pending_queue: num(n, "pending_queue_size_"),
        inflight_queue: num(n, "inflight_queue_size_"),
        updating: flag(n, "updating_"),
        update_percentage: num(n, "update_percentage_"),
        update_failed: flag(n, "update_failed_"),
        accepted_failures_per_hour: per_hour(num(n, "accepted_packet_failures_")),
        route_failures_per_hour: per_hour(num(n, "source_route_failures_")),
        reboots_per_day: reboots.zip(hours).map(|(r, h)| round2(r as f64 * 24.0 / h)),
        recent_reboots_per_day: recent,
        ..Default::default()
    };
    (out.health, out.health_reasons) = judge(&out);
    out
}

/// `<ptime_date><date>20261201</date></ptime_date><ptime_time_duration>…hours/minutes/seconds`
/// → (`2026-12-01 17:41:08`, seconds since 1970). The zserver writes it in UTC.
fn ptime(n: roxmltree::Node) -> Option<(String, i64)> {
    let date = n.descendants().find(|c| c.has_tag_name("date"))?.text()?.trim().to_string();
    let dur = n.descendants().find(|c| c.has_tag_name("ptime_time_duration"))?;
    let (h, mi, s): (i64, i64, i64) =
        (num(dur, "time_duration_hours")?, num(dur, "time_duration_minutes")?, num(dur, "time_duration_seconds")?);
    if date.len() != 8 {
        return None;
    }
    let (y, mo, d): (i64, i64, i64) = (date[..4].parse().ok()?, date[4..6].parse().ok()?, date[6..].parse().ok()?);
    let secs = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s;
    Some((format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"), secs))
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// openComposer's verdict on a node. ponytail: fixed thresholds picked from Zigbee rules of
/// thumb (RSSI below about -80 dBm is marginal, a mains node shouldn't reboot daily), not tuned
/// on a large install and not Composer's; adjust here if they prove noisy.
fn judge(n: &Node) -> (Health, Vec<String>) {
    let mut crit = vec![];
    let mut warn = vec![];
    if !n.online {
        crit.push("offline".to_string());
    }
    if n.update_failed {
        crit.push("its last firmware update failed".into());
    }
    if let Some(r) = n.rssi.filter(|r| *r <= -80) {
        warn.push(format!("weak signal ({r} dBm)"));
    }
    if let Some(b) = n.battery.filter(|b| *b <= 20) {
        warn.push(format!("battery at {b}%"));
    }
    if let Some(f) = n.route_failures_per_hour.filter(|f| *f >= 1.0) {
        warn.push(format!("{f} route failures an hour"));
    }
    if let Some(f) = n.accepted_failures_per_hour.filter(|f| *f >= 1.0) {
        warn.push(format!("{f} packets an hour fail to reach the mesh"));
    }
    if let Some(r) = n.recent_reboots_per_day.filter(|r| *r >= 1.0) {
        warn.push(format!("rebooting {r} times a day lately"));
    }
    let health = if !crit.is_empty() { Health::Critical } else if !warn.is_empty() { Health::Warning } else { Health::Healthy };
    crit.extend(warn);
    (health, crit)
}

/// `GET_ZAP_INFO`'s reply (`<zap enabled="1" coordinator="1" owner="30"/>`) → (enabled, coordinator).
pub fn parse_zap_info(reply: &str) -> (Option<bool>, Option<bool>) {
    let Some(d) = parse(reply) else { return (None, None) };
    let Some(z) = d.descendants().find(|n| n.has_tag_name("zap")) else { return (None, None) };
    (z.attribute("enabled").map(|v| v == "1"), z.attribute("coordinator").map(|v| v == "1"))
}

/// The text of a one-element reply such as `<zserver2>Running</zserver2>`.
pub fn reply_text(reply: &str) -> Option<String> {
    let d = parse(reply)?;
    d.root_element().text().map(str::trim).filter(|t| !t.is_empty()).map(String::from)
}

/// `GetZservers`'s reply: the controllers that run a Zigbee server.
pub fn parse_servers(reply: &str) -> Vec<u32> {
    let Some(d) = parse(reply) else { return vec![] };
    d.descendants().filter(|n| n.has_tag_name("deviceid")).filter_map(|n| n.text()?.trim().parse().ok()).collect()
}

/// Name the project devices bound to each node and access point (by Zigbee address).
pub fn attach_devices(m: &mut Mesh, project: &crate::Project) {
    let find = |eui: &str| {
        project
            .network_bindings
            .iter()
            .find(|b| b.address_type == 3 && b.address.eq_ignore_ascii_case(eui))
            .map(|b| DeviceRef { binding: Some(b.binding), ..device_ref(project, b.device) })
    };
    for n in &mut m.nodes {
        n.device = find(&n.eui);
    }
    for z in &mut m.zaps {
        // An access point is a controller's own radio, which no Zigbee binding names. The
        // coordinator is the server's own radio (Composer's Zigbee settings call it the "ZAP
        // coordinator" and list it under the server). ponytail: a mesh with extra,
        // non-coordinator access points on other controllers leaves those unnamed; matching
        // their IP to the controllers' network connections would name them.
        z.device = find(&z.eui).or_else(|| {
            z.coordinator.then(|| DeviceRef { name: controller_name(project, m.server), ..device_ref(project, m.server) })
        });
    }
    m.name = controller_name(project, m.server);
    m.room = project.room_of(m.server).map(|r| r.name.clone());
}

/// A controller device keeps its driver's generic name ("Control4 EA-1"); the dealer's name
/// for it ("Front EA-1") is on its `controller.c4i` proxy, which is what Composer shows.
fn controller_name(p: &crate::Project, id: u32) -> String {
    p.item(id)
        .and_then(|d| d.children.iter().filter_map(|c| p.item(*c)).find(|c| c.driver.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("controller.c4i"))))
        .map(|c| c.name.clone())
        .unwrap_or_else(|| p.name_of(id))
}

fn device_ref(p: &crate::Project, id: u32) -> DeviceRef {
    DeviceRef { id, name: p.name_of(id), room: p.room_of(id).map(|r| r.name.clone()), binding: None }
}

/// Every mesh in the project, counted and checked.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Overview {
    pub meshes: Vec<Mesh>,
    pub summary: Summary,
    /// Project devices with a Zigbee address that no mesh reports (removed from the mesh,
    /// or never joined). Left empty when a mesh didn't answer, since it could be on that one.
    pub not_on_any_mesh: Vec<Unjoined>,
    /// Things worth a look across meshes, in words.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Summary {
    pub meshes: usize,
    pub nodes: usize,
    /// Nodes a project device is bound to (Composer's "Identified").
    pub identified: usize,
    pub online: usize,
    pub healthy: usize,
    pub warning: usize,
    pub critical: usize,
}

#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Unjoined {
    pub device: DeviceRef,
    pub address: String,
    pub product: String,
}

/// Composer's Zigbee view recommends staying under this many nodes on one mesh.
const MESH_NODE_LIMIT: usize = 70;

/// Name the devices on every mesh and add up the whole picture.
pub fn overview(mut meshes: Vec<Mesh>, project: &crate::Project) -> Overview {
    for m in &mut meshes {
        attach_devices(m, project);
    }
    let nodes: Vec<&Node> = meshes.iter().flat_map(|m| &m.nodes).collect();
    let count = |h: Health| nodes.iter().filter(|n| n.health == h).count();
    let summary = Summary {
        meshes: meshes.len(),
        nodes: nodes.len(),
        identified: nodes.iter().filter(|n| n.device.is_some()).count(),
        online: nodes.iter().filter(|n| n.online).count(),
        healthy: count(Health::Healthy),
        warning: count(Health::Warning),
        critical: count(Health::Critical),
    };
    let all_answered = meshes.iter().all(|m| !m.errors.iter().any(|e| e.starts_with("nodes")));
    let not_on_any_mesh = if all_answered {
        project
            .network_bindings
            .iter()
            .filter(|b| b.address_type == 3 && !b.address.is_empty())
            .filter(|b| !nodes.iter().any(|n| n.eui.eq_ignore_ascii_case(&b.address)))
            .map(|b| Unjoined { device: DeviceRef { binding: Some(b.binding), ..device_ref(project, b.device) }, address: b.address.clone(), product: b.search_type.clone() })
            .collect()
    } else {
        vec![]
    };
    let mut warnings = vec![];
    for (i, a) in meshes.iter().enumerate() {
        if let Some(b) = meshes[i + 1..].iter().find(|b| b.channel.is_some() && b.channel == a.channel) {
            warnings.push(format!("{} and {} are both on Zigbee channel {}; meshes nearby work better on different channels.",
                a.name, b.name, a.channel.unwrap_or_default()));
        }
        if a.nodes.len() >= MESH_NODE_LIMIT {
            warnings.push(format!("{}'s mesh has {} nodes; keep a mesh under {MESH_NODE_LIMIT}.", a.name, a.nodes.len()));
        }
        if let Some(e) = a.errors.first() {
            warnings.push(format!("{} didn't answer every Zigbee read ({e}).", a.name));
        }
    }
    Overview { meshes, summary, not_on_any_mesh, warnings }
}

// ---- keeping the keys out --------------------------------------------------------------

/// Element names whose content is key material in mesh/ZAP answers.
const KEY_TAGS: &[&str] = &["preconfiguredKey_", "networkKey_", "key_"];
pub const HIDDEN: &str = "(hidden)";

/// Blank key material in a JSON form of a mesh or ZAP answer, wherever it sits.
pub fn redact_json(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if KEY_TAGS.contains(&k.as_str()) {
                    *x = Value::String(HIDDEN.into());
                } else {
                    redact_json(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact_json),
        _ => {}
    }
}

/// Blank key material in free text that quotes a mesh or ZAP answer, escaped any number of
/// times (a driver that prints the system event it got does exactly that). Everything between
/// a key element's opening tag name and its closing `/name` becomes `(hidden)`.
pub fn redact_text(s: &str) -> std::borrow::Cow<'_, str> {
    if !KEY_TAGS.iter().any(|t| s.contains(t)) {
        return s.into();
    }
    let mut out = s.to_string();
    for tag in KEY_TAGS {
        let mut from = 0;
        while let Some(rel) = out[from..].find(tag) {
            let at = from + rel;
            let end_name = at + tag.len();
            // An opening tag: preceded by `<` or the `;` of an escaped `&lt;`, and the name ends
            // there (so `key_` doesn't match inside `key_type_`, nor `/key_` a closing tag).
            let before = out[..at].chars().last();
            let after = out[end_name..].chars().next();
            let opening = matches!(before, Some('<') | Some(';')) && !out[..at].ends_with("/") && matches!(after, Some('>') | Some('&') | Some(' '));
            let Some(close_rel) = opening.then(|| out[end_name..].find(&format!("/{tag}"))).flatten() else {
                from = end_name;
                continue;
            };
            let close = end_name + close_rel;
            out.replace_range(end_name..close, HIDDEN);
            from = end_name + HIDDEN.len() + 1 + tag.len();
        }
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic answers in the shape the zserver sends (made-up ids and keys).
    const MESH: &str = r#"<mesh_info class_id="0" tracking_level="0" version="182"><status_>1</status_><xpanid_ class_id="0" tracking_level="0" version="182"><addr>0123456789abcdef</addr></xpanid_><panid_>18400</panid_><channel_>24</channel_><preconfiguredKey_><count>16</count><item_version>0</item_version><item>1</item><item>2</item></preconfiguredKey_><networkKey_><count>16</count><item_version>0</item_version><item>3</item><item>4</item></networkKey_></mesh_info>"#;
    const ZAPS: &str = r#"<zaps class_id="0" tracking_level="0" version="182"><count>1</count><item_version>183</item_version><item class_id="0" tracking_level="0" version="182"><ip_>3232235948</ip_><port_>7910</port_><id_ class_id="0" tracking_level="0" version="182"><id_>14103784194685472512</id_></id_><xpanid_><addr>0123456789abcdef</addr></xpanid_><panid_>18400</panid_><channel_>24</channel_><status_>1</status_><is_coordinator_>1</is_coordinator_><radio_tx_power_>3</radio_tx_power_><time_started_>1796164880</time_started_><sid_>0</sid_><stack_version_>18208</stack_version_><configure_as_coordinator_>1</configure_as_coordinator_><trust_center_link_data_><key_type_>1</key_type_><key_><count>16</count><item>9</item></key_></trust_center_link_data_></item></zaps>"#;

    fn znode(id: u64, online: u8, rssi: i64, route_failures: u64) -> String {
        format!(
            r#"<item class_id="0" tracking_level="0" version="182"><lid_ class_id="0" tracking_level="0" version="182"><id_>{id}</id_></lid_><product_>c4:control4_sr250b:C4-SR250B</product_><sid_>52096</sid_><online_>{online}</online_><fw_ver_>03.26.17</fw_ver_><reboots_>4</reboots_><routes><count>1</count><item><failures_>5</failures_><zap_><id_>14103784194685472512</id_></zap_></item></routes><updating_>0</updating_><device_type_>3</device_type_><awake_>0</awake_><accepted_packet_failures_>0</accepted_packet_failures_><source_route_failures_>{route_failures}</source_route_failures_><label_>unknown</label_><channel_>24</channel_><rssi_>{rssi}</rssi_><has_rssi_>1</has_rssi_><rx_lqi_>252</rx_lqi_><has_rx_lqi_>1</has_rx_lqi_><has_battery_level_>1</has_battery_level_><battery_level_>100</battery_level_><update_failed_>0</update_failed_><reboots_reset_time><ptime_date><date>20261201</date></ptime_date><ptime_time_duration><is_special>0</is_special><time_duration_hours>17</time_duration_hours><time_duration_minutes>41</time_duration_minutes><time_duration_seconds>8</time_duration_seconds></ptime_time_duration></reboots_reset_time><reboots_histogram_><EventHistogram><windowSize_>7</windowSize_><histogram_><count>7</count><item>0</item><item>3</item><item>0</item><item>0</item><item>1</item><item>0</item><item>0</item></histogram_></EventHistogram></reboots_histogram_></item>"#
        )
    }

    // 2026-12-13 16:31 local (-05:00) = 21:31 UTC, when the live answer was taken.
    const NOW: i64 = 1_797_197_460;

    #[test]
    fn ids_decode_as_composer_and_the_bindings_show_them() {
        assert_eq!(eui(9_766_424_128_364_941_056), "000fff00004f8987");
        assert_eq!(eui(15_241_957_949_828_960_000), "000fff00005086d3");
        assert_eq!(eui(14_103_784_194_685_472_512), "000fff0000b5bac3");
        assert_eq!(ipv4(3_232_235_948), "192.168.1.172");
    }

    #[test]
    fn mesh_and_zaps_read_without_keys() {
        let mut m = Mesh { server: 30, ..Default::default() };
        apply_mesh(&mut m, MESH);
        assert_eq!((m.channel, m.pan_id.as_deref(), m.extended_pan_id.as_deref()), (Some(24), Some("0x47e0"), Some("0x0123456789abcdef")));
        assert_eq!(m.status_text.as_deref(), Some("Mesh up"));
        let z = &parse_zaps(ZAPS)[0];
        assert_eq!((z.eui.as_str(), z.address.as_str(), z.coordinator), ("000fff0000b5bac3", "192.168.1.172:7910", true));
        assert_eq!(z.short_address.as_deref(), Some("0x0000"));
        let json = serde_json::to_string(&(m, z)).unwrap();
        assert!(!json.to_lowercase().contains("key"), "{json}");
    }

    #[test]
    fn nodes_decode_with_rates_since_the_counter_reset() {
        let xml = format!("<znodes><count>1</count>{}</znodes>", znode(9_766_424_128_364_941_056, 1, -54, 50));
        let n = &parse_nodes(&xml, NOW)[0];
        assert_eq!(n.eui, "000fff00004f8987");
        assert_eq!(n.short_address.as_deref(), Some("0xcb80"));
        assert_eq!(n.device_type.as_deref(), Some("end device"));
        assert_eq!(n.label, None);
        assert_eq!(n.zap.as_deref(), Some("000fff0000b5bac3"));
        assert_eq!(n.counters_since.as_deref(), Some("2026-12-01 17:41:08"));
        // Composer's Zigbee Health showed 0.2/hour, 0.3/day and 0.6/day for this node.
        assert_eq!(n.route_failures_per_hour, Some(0.17));
        assert_eq!(n.reboots_per_day, Some(0.33));
        assert_eq!(n.recent_reboots_per_day, Some(0.57));
        assert_eq!((n.health, n.health_reasons.len()), (Health::Healthy, 0));
    }

    #[test]
    fn health_says_why() {
        let xml = format!("<znodes>{}{}</znodes>", znode(1, 0, -54, 0), znode(2, 1, -86, 2000));
        let ns = parse_nodes(&xml, NOW);
        assert_eq!(ns[0].health, Health::Critical);
        assert_eq!(ns[0].health_reasons, vec!["offline"]);
        assert_eq!(ns[1].health, Health::Warning);
        assert!(ns[1].health_reasons.iter().any(|r| r.contains("-86 dBm")), "{:?}", ns[1].health_reasons);
        assert!(ns[1].health_reasons.iter().any(|r| r.contains("route failures")), "{:?}", ns[1].health_reasons);
    }

    #[test]
    fn overview_names_devices_and_finds_the_missing() {
        let mut p = crate::Project::default();
        let nb = |device: u32, address: &str| crate::model::NetworkBinding {
            device, binding: 6001, address_type: 3, address: address.into(), uuid: address.into(),
            search_type: "c4:control4_sr250b:C4-SR250B".into(), status: "online".into(),
        };
        p.network_bindings = vec![nb(46, "000fff00004f8987"), nb(99, "000fff0000aaaaaa")];
        let nodes = parse_nodes(&format!("<znodes>{}</znodes>", znode(9_766_424_128_364_941_056, 1, -54, 0)), NOW);
        let a = Mesh { server: 30, channel: Some(24), nodes, ..Default::default() };
        let b = Mesh { server: 1005, channel: Some(24), ..Default::default() };
        let o = overview(vec![a, b], &p);
        assert_eq!(o.meshes[0].nodes[0].device.as_ref().map(|d| (d.id, d.binding)), Some((46, Some(6001))));
        assert_eq!((o.summary.nodes, o.summary.identified, o.summary.healthy), (1, 1, 1));
        assert_eq!(o.not_on_any_mesh.len(), 1);
        assert_eq!(o.not_on_any_mesh[0].device.id, 99);
        assert!(o.warnings.iter().any(|w| w.contains("channel 24")), "{:?}", o.warnings);
    }

    #[test]
    fn small_replies() {
        assert_eq!(parse_servers("<c4soap><zservers><deviceid>30</deviceid><deviceid>1005</deviceid></zservers></c4soap>"), vec![30, 1005]);
        assert_eq!(parse_zap_info(r#"<zap enabled="1" coordinator="0" owner="30"/>"#), (Some(true), Some(false)));
        assert_eq!(reply_text("<zserver2>Running</zserver2>").as_deref(), Some("Running"));
        assert_eq!(parse_server(r#"<zserver_info><info_><version_>3.3.3.660628-res</version_><time_started_>1796146868</time_started_></info_></zserver_info>"#), (Some("3.3.3.660628-res".into()), Some(1_796_146_868)));
    }

    #[test]
    fn keys_are_blanked_in_json_and_in_escaped_text() {
        let d = roxmltree::Document::parse(MESH).unwrap();
        let mut v = crate::xml::to_json(d.root_element());
        redact_json(&mut v);
        assert_eq!(v["networkKey_"], HIDDEN);
        assert_eq!(v["preconfiguredKey_"], HIDDEN);
        assert_eq!(v["channel_"], "24");

        let once = MESH.replace('<', "&lt;").replace('>', "&gt;");
        let twice = once.replace('&', "&amp;");
        for s in [MESH.to_string(), once, twice, ZAPS.to_string()] {
            let r = redact_text(&s);
            assert!(!r.contains("<item>3</item>") && !r.contains("item&gt;3&lt;") && !r.contains("item&amp;gt;3"), "{r}");
            assert!(!r.contains("<item>9</item>"), "{r}");
            assert!(r.contains("channel_"), "{r}");
            // `key_type_` is not a key and stays.
            if s.contains("key_type_") {
                assert!(r.contains("<key_type_>1</key_type_>"), "{r}");
            }
        }
        assert_eq!(redact_text("no keys here"), "no keys here");
    }
}
