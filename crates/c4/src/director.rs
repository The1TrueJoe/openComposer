//! A connected Director, with the reads and writes Composer performs.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::dialect::Dialect;
use crate::model::{ModelError, Names, Project, event_key};
use crate::soap::{Call, Connection, Identity, SoapError, TLS_PORT};
use crate::xml::{child, child_text, child_u32, inner_xml, to_json};

#[derive(Debug, thiserror::Error)]
pub enum DirectorError {
    #[error(transparent)]
    Soap(#[from] SoapError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = DirectorError> = std::result::Result<T, E>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirectorInfo {
    pub host: String,
    pub name: String,
    pub uuid: String,
    /// The controller's own device id (30 on a typical EA-1); Zigbee queries go to it.
    pub device_id: u32,
    pub version: String,
    pub verified_version: bool,
    pub server_fingerprint: String,
}

/// A project as of one moment, with the XML it came from (kept for backups).
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub project: Project,
    /// Built-in agents' stored state, parsed from the same `xml`. Kept beside `project` so the
    /// model carries no agent types; predict/diff/approval take it alongside the project.
    pub agents: crate::agents::AgentState,
    pub xml: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConnectionDef {
    pub id: u32,
    pub name: String,
    pub consumer: bool,
    pub conn_type: u32,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PropertyDef {
    pub name: String,
    pub prop_type: String,
    pub default: Option<String>,
    pub readonly: bool,
    pub items: Vec<String>,
    /// What people call each of `items`, when those are ids (a timer's); empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
}

/// A command programming can send to a device (Composer's "Device Specific Commands").
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CommandDef {
    pub name: String,
    /// Composer's line template; `NAME` stands for the device.
    pub description: String,
    pub params: Vec<PropertyDef>,
}

/// A test programming can make on a device (Composer's Conditionals and Loops tabs). DriverWorks
/// drivers declare a `type`; Control4's built-in proxies (light_v2's LOAD_ON) leave it out,
/// and some name theirs by number only. Shaped for use by [`crate::program::shape`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ConditionalDef {
    pub id: Option<u32>,
    pub name: String,
    /// SIMPLE, BOOL, NUMBER, STRING, LIST, ROOM, DEVICE (upper-cased); empty when undeclared.
    pub kind: String,
    /// Composer's line template: `NAME` for the device, `LOGIC` for the comparison.
    pub description: String,
    pub statement: String,
    pub true_text: Option<String>,
    pub false_text: Option<String>,
    pub items: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    /// For a built-in proxy conditional ([`crate::program::builtin_conditionals`]): the
    /// parameters Composer sends, each as text, in place of the words of the description.
    #[serde(default)]
    pub builtin_params: Vec<String>,
}

/// What a device's driver declares, from the `devicedata` in `GetItems`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: u32,
    pub manufacturer: String,
    pub model: String,
    pub driver_name: String,
    pub version: String,
    pub search_type: String,
    pub control_method: String,
    pub proxies: Vec<String>,
    pub connections: Vec<ConnectionDef>,
    pub events: BTreeMap<u32, String>,
    /// `events` holds ids from a measured table rather than the driver's own list
    /// ([`crate::program::builtin_proxy_events`]): it may not be every event the proxy has on
    /// every OS, so an id outside it isn't refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub events_partial: bool,
    pub properties: Vec<PropertyDef>,
    pub actions: Vec<(String, String)>,
    pub commands: Vec<CommandDef>,
    /// `<conditionals>`: what an If or While can test on it.
    #[serde(default)]
    pub conditionals: Vec<ConditionalDef>,
    /// `<small image_source="c4z">icons/device_sm.png</small>`: where the driver's own icon
    /// lives inside its package (`www/<path>`). `None` for drivers using Composer's images.
    pub icon: Option<String>,
    /// Web tabs the driver declares (`<tabs><tab name file/>`): pages in its www folder.
    pub tabs: Vec<DriverTab>,
    /// `<capabilities>` as declared, e.g. `supports_color` = `True`, `dimmer` = `True`.
    pub capabilities: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DriverTab {
    pub name: String,
    /// Path inside the package's www folder, e.g. `html/index.html`.
    pub file: String,
}

/// Driver definitions for every item, keyed by item id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub devices: BTreeMap<u32, DeviceInfo>,
    /// A room's `<item>` data, reused when creating rooms (Director wants the room
    /// driver's full definition in `AddItem`).
    #[serde(skip)]
    pub room_template: Option<String>,
    /// The same for sites (2), buildings (3) and floors (4): their `<itemdata>` only.
    #[serde(skip)]
    pub location_templates: BTreeMap<u32, String>,
}

impl Catalog {
    /// Agents declare no events; the Scheduler's are its entries, Advanced Lighting's and
    /// Announcements' come from their scenes and announcements, so programming
    /// can name and check them. They come from a
    /// snapshot, which has them current.
    pub fn set_schedule_events(&mut self, agents: &crate::agents::AgentState) {
        for (agent, events) in agent_events(agents) {
            let info = self.devices.entry(agent).or_insert_with(|| DeviceInfo { id: agent, ..Default::default() });
            info.events = events.into_iter().collect();
            if let Some(d @ (crate::agents::AgentData::Timers { .. } | crate::agents::AgentData::Macros { .. })) = agents.agent_data.get(&agent) {
                info.commands = d.commands();
            }
        }
    }

    /// Whether [`Self::set_schedule_events`] would change nothing.
    pub fn has_schedule_events(&self, agents: &crate::agents::AgentState) -> bool {
        // A timer's names change its events too, so its commands only need to be there. A
        // macro's command lists the macros, so it must match.
        let timers = agents.agent_data.iter().filter(|(_, d)| matches!(d, crate::agents::AgentData::Timers { .. }));
        if timers.into_iter().any(|(agent, _)| self.devices.get(agent).is_none_or(|d| d.commands.is_empty())) {
            return false;
        }
        let macros = agents.agent_data.iter().filter(|(_, d)| matches!(d, crate::agents::AgentData::Macros { .. }));
        let shape = |c: &[CommandDef]| c.iter().map(|c| (c.name.clone(), c.params.iter().map(|p| (p.items.clone(), p.labels.clone())).collect::<Vec<_>>())).collect::<Vec<_>>();
        if macros.into_iter().any(|(agent, d)| self.devices.get(agent).is_none_or(|i| shape(&i.commands) != shape(&d.commands()))) {
            return false;
        }
        agent_events(agents).into_iter().all(|(agent, events)| {
            self.devices.get(&agent).is_some_and(|d| d.events.len() == events.len() && events.iter().all(|(id, n)| d.events.get(id) == Some(n)))
        })
    }

    /// Supplement declared events with those currently reported by this owner.
    pub fn add_runtime_events(&mut self, device: u32, live: BTreeMap<u32, String>) {
        let info = self.devices.entry(device).or_insert_with(|| DeviceInfo { id: device, ..Default::default() });
        for (id, name) in live {
            info.events.entry(id).or_insert(name);
        }
    }

    /// Add connections Director reports for a device that its driver file doesn't declare
    /// (made at runtime with `C4:AddDynamicBinding`, such as a relay controller's relay
    /// input). Declared connections keep their definitions.
    pub fn add_runtime_connections(&mut self, device: u32, live: Vec<ConnectionDef>) {
        let info = self.devices.entry(device).or_insert_with(|| DeviceInfo { id: device, ..Default::default() });
        for c in live {
            if !info.connections.iter().any(|d| d.id == c.id) {
                info.connections.push(c);
            }
        }
    }

    pub fn names(&self) -> Names {
        let mut n = Names::default();
        for (id, d) in &self.devices {
            for c in &d.connections {
                n.connections.insert(format!("{id}:{}", c.id), c.name.clone());
            }
            for (e, name) in &d.events {
                n.events.insert(event_key(*id, *e), name.clone());
            }
        }
        n
    }
}

fn conditional_def(c: roxmltree::Node<'_, '_>) -> ConditionalDef {
    let t = |n: &str| child_text(c, n).map(String::from);
    let mut items: Vec<String> = child(c, "items")
        .map(|i| i.children().filter_map(|x| x.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    // Dynamic conditionals (GetConditionals) give their list as one comma-separated string.
    if let Some(list) = child_text(c, "list_items") {
        items.extend(list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    }
    ConditionalDef {
        id: child_u32(c, "id"),
        name: t("name").unwrap_or_default(),
        kind: t("type").unwrap_or_default().to_uppercase(),
        description: t("description").unwrap_or_default(),
        statement: t("condition_statement").unwrap_or_default(),
        true_text: t("true_text"),
        false_text: t("false_text"),
        items,
        minimum: t("minimum"),
        maximum: t("maximum"),
        builtin_params: vec![],
    }
}

// The driver definition and GET_EVENTS both list event children.
fn event_names(events: roxmltree::Node) -> BTreeMap<u32, String> {
    events.children().filter(|e| e.has_tag_name("event")).filter_map(|e| {
        Some((child_u32(e, "id")?, child_text(e, "name").unwrap_or_default().into()))
    }).collect()
}

/// Build a [`DeviceInfo`] from a `<devicedata>` node: a device's or proxy's declarative
/// interface — proxies, connections, events, properties, actions, icon, capabilities, web tabs,
/// commands and conditionals. Shared by [`Director::catalog`], which reads this document from
/// `GetItems`, and the `c4-mgmt-package` crate, which reads the identical document from a management
/// package's driver files, so both parse it one way. `id` is the project item id when known
/// (a package definition has no item, so it passes 0).
pub fn device_info_from_devicedata(id: u32, dd: roxmltree::Node<'_, '_>) -> DeviceInfo {
    let t = |n: &str| child_text(dd, n).unwrap_or_default().to_string();
    let mut info = DeviceInfo {
        id,
        manufacturer: t("manufacturer"),
        model: t("model"),
        driver_name: t("name"),
        version: t("version"),
        search_type: t("search_type"),
        control_method: t("controlmethod"),
        ..Default::default()
    };
    if let Some(px) = child(dd, "proxies") {
        info.proxies = px.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    if let Some(cs) = child(dd, "connections") {
        for c in cs.children().filter(|c| c.has_tag_name("connection")) {
            info.connections.push(ConnectionDef {
                id: child_u32(c, "id").unwrap_or(0),
                name: child_text(c, "connectionname").unwrap_or_default().into(),
                consumer: child_text(c, "consumer").is_some_and(|v| v.eq_ignore_ascii_case("true")),
                conn_type: child_u32(c, "type").unwrap_or(0),
                classes: c
                    .descendants()
                    .filter(|n| n.has_tag_name("classname"))
                    .filter_map(|n| n.text())
                    .map(|s| s.trim().to_string())
                    .collect(),
            });
        }
    }
    if let Some(evs) = child(dd, "events") {
        info.events = event_names(evs);
    }
    if let Some(props) = child(dd, "config").and_then(|c| child(c, "properties")) {
        for pr in props.children().filter(|c| c.has_tag_name("property")) {
            info.properties.push(PropertyDef {
                name: child_text(pr, "name").unwrap_or_default().into(),
                prop_type: child_text(pr, "type").unwrap_or_default().into(),
                default: child_text(pr, "default").map(String::from),
                readonly: child_text(pr, "readonly").is_some_and(|v| v.eq_ignore_ascii_case("true")),
                items: child(pr, "items")
                    .map(|i| i.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                    .unwrap_or_default(),
                labels: vec![],
                minimum: child_text(pr, "minimum").map(String::from),
                maximum: child_text(pr, "maximum").map(String::from),
            });
        }
    }
    if let Some(acts) = child(dd, "config").and_then(|c| child(c, "actions")) {
        for a in acts.children().filter(|c| c.has_tag_name("action")) {
            info.actions.push((
                child_text(a, "name").unwrap_or_default().into(),
                child_text(a, "command").unwrap_or_default().into(),
            ));
        }
    }
    info.icon = child(dd, "small")
        .filter(|n| n.attribute("image_source") == Some("c4z"))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    if let Some(caps) = child(dd, "capabilities") {
        info.capabilities = caps
            .children()
            .filter(|c| c.is_element())
            .map(|c| (c.tag_name().name().to_string(), c.text().unwrap_or_default().trim().to_string()))
            .collect();
    }
    info.tabs = dd
        .descendants()
        .filter(|n| n.has_tag_name("tab"))
        .filter_map(|t| Some(DriverTab { name: t.attribute("name")?.to_string(), file: t.attribute("file")?.to_string() }))
        .collect();
    if let Some(cmds) = child(dd, "commands") {
        for c in cmds.children().filter(|c| c.has_tag_name("command")) {
            info.commands.push(CommandDef {
                name: child_text(c, "name").unwrap_or_default().into(),
                description: child_text(c, "description").unwrap_or_default().into(),
                params: child(c, "params")
                    .map(|ps| {
                        ps.children()
                            .filter(|p| p.has_tag_name("param"))
                            .map(|p| PropertyDef {
                                name: child_text(p, "name").unwrap_or_default().into(),
                                prop_type: child_text(p, "type").unwrap_or_default().into(),
                                items: child(p, "items")
                                    .map(|i| i.children().filter_map(|c| c.text()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                                    .unwrap_or_default(),
                                minimum: child_text(p, "minimum").map(String::from),
                                maximum: child_text(p, "maximum").map(String::from),
                                ..Default::default()
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
    }
    if let Some(cs) = child(dd, "conditionals") {
        info.conditionals = cs.children().filter(|c| c.has_tag_name("conditional")).map(conditional_def).collect();
    }
    info
}

/// The events Composer offers on a built-in proxy that its definition leaves out
/// ([`crate::program::builtin_proxy_events`]), so programming can list, name and check them.
/// An event the definition does declare keeps its own name.
pub fn add_builtin_proxy_events(info: &mut DeviceInfo, driver: &str) {
    let table = crate::program::builtin_proxy_events(driver);
    for (id, name) in table {
        info.events.entry(*id).or_insert_with(|| (*name).to_string());
    }
    info.events_partial |= !table.is_empty();
}

/// The driver file a `GetItems` item runs, read as `Project::add_item_tree` reads it.
fn item_driver_file<'a>(item: roxmltree::Node<'a, '_>) -> &'a str {
    child(item, "itemdata").and_then(|d| child_text(d, "config_data_file")).or_else(|| child_text(item, "c4i")).unwrap_or_default()
}

/// Built-in agents' events as the project has them now: (agent, [(event id, name)]).
fn agent_events(agents: &crate::agents::AgentState) -> Vec<(u32, Vec<(u32, String)>)> {
    let mut out: Vec<(u32, Vec<(u32, String)>)> =
        agents.schedules.iter().map(|(agent, entries)| (*agent, entries.iter().map(|e| (e.id, e.spec.name.clone())).collect())).collect();
    out.extend(agents.agent_data.iter().filter_map(|(agent, d)| {
        let e = d.events();
        // The timer agent declares nothing itself, so its last timer takes its events along.
        (!e.is_empty() || matches!(d, crate::agents::AgentData::Timers { .. })).then_some((*agent, e))
    }));
    out
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhysicalDevice {
    pub uuid: String,
    pub address: String,
    pub address_type: u32,
    pub device_type: String,
}

/// What a write produced: ids Director assigned, and any text it returned.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Applied {
    pub created: Vec<u32>,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ZigbeeQuery {
    Server,
    Mesh,
    Nodes,
    Zaps,
}

impl ZigbeeQuery {
    fn call_and_event(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Server => ("GetZigbeeZserverInfo", "OnZigbeeZserverChanged", "zserver"),
            Self::Mesh => ("GetZigbeeMeshInfo", "OnZigbeeMeshChanged", "mesh"),
            Self::Nodes => ("GetAllZigbeeNodes", "OnZigbeeNodesChanged", "znodes"),
            Self::Zaps => ("GetZigbeeZaps", "OnZigbeeZapsChanged", "zaps"),
        }
    }
}

#[derive(Clone)]
pub struct Director {
    pub conn: Connection,
    pub dialect: Dialect,
    pub info: DirectorInfo,
    /// Drivers' `LUA_OUTPUT` lines, filled from the event stream for as long as this connection lives.
    pub lua: crate::lua_output::LuaLog,
    /// What drivers pushed to their UI (replies to commands a page sent), from the event stream.
    pub ui: crate::ui_events::UiLog,
    /// Variable changes, from the event stream.
    pub variables: crate::variable_events::VariableLog,
    /// DYNAMIC_LIST choices drivers published (`UPDATE_PROPERTY_LIST`), which `GetItems` omits.
    pub prop_lists: crate::ui_events::PropertyLists,
}

impl Director {
    pub async fn connect(host: &str, identity: &Identity, pin: Option<&str>) -> Result<Self> {
        let (name, port) = crate::soap::split_addr(host, TLS_PORT);
        let conn = Connection::connect(&name, port, identity, pin).await?;
        let ver = conn.call(Call::new("GetVersionInfo")).await?;
        let dialect = Dialect::from_version_info(&ver.raw)
            .ok_or_else(|| DirectorError::Other("GetVersionInfo did not include a Director version".into()))?;
        let di = conn.call(Call::new("GetDirectorInfo")).await?;
        let doc = di.doc()?;
        let info_node = doc.descendants().find(|n| n.has_tag_name("directorinfo"));
        let get = |t: &str| info_node.and_then(|n| child_text(n, t)).unwrap_or_default().to_string();
        let info = DirectorInfo {
            host: host.to_string(),
            name: get("name"),
            uuid: get("uuid"),
            device_id: get("devId").parse().unwrap_or(0),
            version: dialect.version.to_string(),
            verified_version: dialect.verified,
            server_fingerprint: conn.server_fingerprint.clone(),
        };
        let lua = crate::lua_output::LuaLog::default();
        let ui = crate::ui_events::UiLog::default();
        let variables = crate::variable_events::VariableLog::default();
        let prop_lists = crate::ui_events::PropertyLists::default();
        // Subscribe before EnableEvents so no line is missed; ends when the connection closes.
        let mut rx = conn.events();
        let sink = lua.clone();
        let ui_sink = ui.clone();
        let variable_sink = variables.clone();
        let prop_sink = prop_lists.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(e) if e.name == "OnDataToUI" => {
                        if let Some((device, time, text)) = crate::lua_output::parse_lua_output(&e.raw) {
                            // A driver that prints the system events it gets quotes the Zigbee mesh
                            // event whole, network key included; keep the keys out of the log.
                            sink.push(device, time, c4_zigbee::redact_text(&text).into_owned());
                        } else if let Some((device, command, params)) = crate::ui_events::parse_ui_message(&e.raw) {
                            // A DYNAMIC_LIST's choices arrive this way (GetItems never carries them).
                            if command == "UPDATE_PROPERTY_LIST" {
                                prop_sink.set_from_push(device, &params);
                            }
                            ui_sink.push(device, command, params);
                        }
                    }
                    Ok(e) if e.name == "OnVariableChanged" => {
                        if let Some((device, variable, value)) = crate::variable_events::parse_variable_changed(&e.raw) {
                            variable_sink.push(device, variable, value);
                        }
                    }
                    Ok(e) if e.name == "Disconnected" => break,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        conn.enable_events().await?;
        Ok(Self { conn, dialect, info, lua, ui, variables, prop_lists })
    }

    /// Events the driver added with C4:AddEvent. GetItems gives only its static list.
    pub async fn live_events(&self, device: u32) -> Result<BTreeMap<u32, String>> {
        let body = self.agent_read(device, "GET_EVENTS", &[]).await?;
        if body.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        let doc = roxmltree::Document::parse(&body).map_err(ModelError::from)?;
        Ok(event_names(doc.root_element()))
    }

    /// A device's connections as Director has them now, including the ones its driver adds at
    /// runtime, which `GetItems` (and so [`Self::catalog`]) doesn't list.
    pub async fn live_connections(&self, device: u32) -> Result<Vec<ConnectionDef>> {
        let r = self.conn.call(Call::new("GetBindingsByDevice").num("iddevice", device as i64)).await?;
        Ok(parse_live_connections(r.doc()?.root_element()))
    }

    /// A device's variables as Director has them now, including the ones its driver created
    /// while running, which the project file (and so the snapshot) leaves out.
    pub async fn live_variables(&self, device: u32) -> Result<Vec<crate::model::Variable>> {
        let r = self.conn.call(Call::new("GetVariablesByDevice").num("iddevice", device as i64)).await?;
        Ok(r.doc()?.descendants().filter(|n| n.has_tag_name("variable")).map(crate::model::parse_variable).collect())
    }

    /// An item's saved state as Director has it now: the text of its `<state>`, whose layout is
    /// the driver's own. `None` when it has none.
    pub async fn item_state(&self, id: u32) -> Result<Option<String>> {
        let r = self.conn.call(Call::new("GetItem").num("iditem", id as i64)).await?;
        let doc = r.doc()?;
        let item = doc.descendants().find(|n| n.has_tag_name("item"));
        Ok(item.and_then(|i| i.children().find(|c| c.has_tag_name("state"))).and_then(|s| s.text()).map(str::to_string))
    }

    /// Lines a driver printed: what is buffered, then whatever arrives within `wait`.
    /// Returns `(line, arrived_during_wait)`.
    pub async fn lua_output(&self, device: u32, wait: Duration, contains: Option<&str>) -> Vec<(crate::lua_output::LuaLine, bool)> {
        let mark = self.lua.mark();
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        self.lua.lines(device, contains).into_iter().map(|l| { let new = l.seq > mark; (l, new) }).collect()
    }

    /// Variable changes of the given devices (every device when empty): what is buffered, then
    /// whatever arrives within `wait`. Returns `(change, arrived_during_wait)` and the newest
    /// `seq` seen when they were read, to resume from.
    pub async fn variable_changes(&self, devices: &[u32], wait: Duration) -> (Vec<(crate::variable_events::VariableChange, bool)>, u64) {
        let mark = self.variables.mark();
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        let (changes, last) = self.variables.snapshot(devices);
        (changes.into_iter().map(|c| { let new = c.seq > mark; (c, new) }).collect(), last)
    }

    /// Ask the Driver Update agent whether `filename` may replace the installed driver of that
    /// name. Sends only a question: nothing changes on the controller.
    pub async fn evaluate_driver(&self, agent: u32, filename: &str, new_xml: &str) -> Result<crate::driver_update::Evaluation> {
        let r = self.conn.call(crate::driver_update::evaluate_call(agent, filename, new_xml)).await?;
        if let Some(why) = crate::devicecommand::reply_failure(r.body()) {
            return Err(DirectorError::Other(format!("the Driver Update agent refused the question: {why}")));
        }
        crate::driver_update::parse_evaluation(r.body())
            .ok_or_else(|| DirectorError::Other(format!("couldn't read the Driver Update agent's answer: {}", r.body())))
    }

    /// Replace the installed driver with the file already on the controller. Answered later
    /// by events, so this only sends.
    pub async fn update_driver(&self, agent: u32, filename: &str, director_restart: bool) -> Result<()> {
        Ok(self.conn.send_async(&crate::driver_update::update_call(agent, filename, director_restart)).await?)
    }

    /// [`Self::update_driver`] for several files in one agent call.
    pub async fn update_drivers(&self, agent: u32, files: &[(String, bool)]) -> Result<()> {
        Ok(self.conn.send_async(&crate::driver_update::update_call_many(agent, files)).await?)
    }

    /// Ask the Update Manager agent for each device's update status; it answers with
    /// `device_status` events in [`Self::ui`]. Changes nothing.
    pub async fn os_update_status(&self, agent: u32) -> Result<()> {
        Ok(self.conn.send_async(&crate::updates::status_call(agent)).await?)
    }

    /// Have the Update Manager agent install `release` from `catalog`. Answered by events.
    pub async fn start_os_update(&self, agent: u32, release: &str, catalog: &str) -> Result<()> {
        Ok(self.conn.send_async(&crate::updates::start_call(agent, release, catalog)).await?)
    }

    /// Ask the Z-Wave agent for its controllers; it answers with a `GET_CONTROLLER_STATUS`
    /// push in [`Self::ui`]. Changes nothing.
    pub async fn zwave_status(&self, agent: u32) -> Result<()> {
        Ok(self.conn.send_async(&c4_zwave::status_call(agent)).await?)
    }

    /// Send the Z-Wave agent a mesh change, as Composer does (async); its progress arrives as
    /// pushes in [`Self::ui`]. Untested: no controller with Z-Wave has answered it.
    pub async fn zwave(&self, agent: u32, action: &c4_zwave::ZwaveAction) -> Result<()> {
        action.validate().map_err(DirectorError::Other)?;
        Ok(self.conn.send_async(&action.call(agent)).await?)
    }

    /// Ask the Update Manager agent whether the system can move to `release` (Composer's
    /// pre-flight); it answers with an `update_evaluation_result` event in [`Self::ui`].
    /// Changes nothing. Untested on a controller.
    pub async fn evaluate_os_update(&self, agent: u32, release: &str, catalog: &str) -> Result<()> {
        Ok(self.conn.send_async(&crate::updates::evaluate_call(agent, release, catalog)).await?)
    }

    /// Have the Update Manager agent cancel an update waiting to start. Untested on a controller.
    pub async fn cancel_os_update(&self, agent: u32) -> Result<Applied> {
        self.conn.send_async(&crate::updates::cancel_call(agent)).await?;
        Ok(Applied { created: vec![], notes: vec!["asked the Update Manager agent to cancel the pending update".into()] })
    }

    /// A tuner's channels (both kinds, as Composer reads them), sorted by number.
    pub async fn channels(&self, device: u32) -> Result<Vec<c4_media::Channel>> {
        let mut out = Vec::new();
        for kind in [c4_media::ChannelKind::Video, c4_media::ChannelKind::Audio] {
            let call = c4_media::list_call(device, kind);
            media_guard(&call)?;
            let r = self.conn.call(call).await?;
            out.extend(c4_media::parse_channels(&r.raw, kind));
        }
        c4_media::sort_channels(&mut out);
        Ok(out)
    }

    /// Make one channel change as Composer does, after checking it against the tuner's list as
    /// it is now (Composer refuses a name and number the tuner already has). Fills in what undo
    /// needs: the id Director gave an added channel, and what an edited or deleted one was.
    /// An add is answered with the new id; an edit or delete is sent async and only counts once
    /// Director raises its event for that channel.
    pub async fn channel_change(&self, device: u32, change: &mut c4_media::ChannelChange) -> Result<Applied> {
        use c4_media::ChannelChange as C;
        change.validate().map_err(DirectorError::Other)?;
        let now = self.channels(device).await?;
        change.check_against(&now).map_err(DirectorError::Other)?;
        if let C::Modify { id, before, .. } | C::Remove { id, before, .. } = change
            && before.is_none()
        {
            *before = now.iter().find(|c| c.id == *id).map(c4_media::ChannelSpec::of);
        }
        let call = change.call(device);
        media_guard(&call)?;
        let event = change.event();
        // Subscribed first: Director raised OnMediaInfoAdded before its reply on the Virtual Director.
        let mut rx = self.conn.events();
        if !change.is_async() {
            let r = self.conn.call(call).await?;
            let id = c4_media::added_id(r.body())
                .ok_or_else(|| DirectorError::Other(format!("Director didn't add the channel (it answered “{}”)", r.body().trim())))?;
            if let C::Add { id: slot, .. } = change {
                *slot = Some(id);
            }
            let seen = wait_for_event(&mut rx, event, "idmedia", &id.to_string(), Duration::from_secs(2)).await;
            let mut notes = vec![format!("added as channel #{id}")];
            if !seen {
                notes.push(format!("Director gave it id {id} but raised no {event} for it"));
            }
            return Ok(Applied { created: vec![], notes });
        }
        let id = change.id().unwrap_or_default();
        self.conn.send_async(&call).await?;
        if wait_for_event(&mut rx, event, "idmedia", &id.to_string(), Duration::from_secs(10)).await {
            Ok(Applied { created: vec![], notes: vec![format!("Director confirmed it ({event} for #{id})")] })
        } else {
            Err(DirectorError::Other(format!(
                "Director didn't confirm the change to channel #{id} within 10 s (no {event}); read the channel list to see whether it took"
            )))
        }
    }

    /// The controller's digital-media scan settings (`GetScanSchedule`). Untested on a
    /// controller; the Virtual Director doesn't serve it.
    pub async fn media_scan_schedule(&self) -> Result<c4_media::scan::ScanSchedule> {
        let call = c4_media::scan::schedule_call();
        media_guard(&call)?;
        let r = self.conn.call(call).await.map_err(|e| match e {
            SoapError::Director { message, .. } if message.contains("Unknown or invalid method") => {
                DirectorError::Other("this Director doesn't serve media scan settings (a Virtual Director doesn't)".into())
            }
            e => e.into(),
        })?;
        c4_media::scan::ScanSchedule::parse(&r.raw)
            .ok_or_else(|| DirectorError::Other(format!("couldn't read the scan settings Director sent: {}", r.body().trim())))
    }

    /// Send a media scan change. Async, with no reply. Untested on a controller.
    pub async fn media_scan(&self, action: &c4_media::scan::ScanAction) -> Result<Applied> {
        action.validate().map_err(DirectorError::Other)?;
        let call = action.call();
        media_guard(&call)?;
        self.conn.send_async(&call).await?;
        Ok(Applied { created: vec![], notes: vec![format!("sent {} (no reply is expected)", call.method)] })
    }

    /// The whole project, as a backup would capture it.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        let r = self
            .conn
            .call(Call::new("Upload").num("flags", self.dialect.upload_flags).timeout(Duration::from_secs(180)))
            .await?;
        let xml = r.body().to_string();
        let agents = crate::agents::AgentState::parse(&xml);
        Ok(Snapshot { project: Project::parse(&xml)?, agents, xml })
    }

    /// Driver definitions for every item (connection names, events, property schemas).
    pub async fn catalog(&self) -> Result<Catalog> {
        let r = self.conn.call(Call::new("GetItems").timeout(Duration::from_secs(180))).await?;
        let doc = r.doc()?;
        let mut cat = Catalog::default();
        for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
            if let Some(kind @ (2 | 3 | 4)) = child_u32(item, "type") {
                if !cat.location_templates.contains_key(&kind) {
                    // A fresh tag: Composer gives every location its own.
                    let itemdata: String = child(item, "itemdata")
                        .map(|n| {
                            n.children()
                                .filter(|c| c.is_element() && !c.has_tag_name("tag"))
                                .map(|c| r.raw[c.range()].to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    cat.location_templates.insert(kind, format!("<item><itemdata>{itemdata}</itemdata></item>"));
                }
            }
            let (Some(id), Some(dd)) = (child_u32(item, "id"), child(item, "devicedata")) else { continue };
            let mut info = item_info(id, item, dd);
            add_builtin_proxy_events(&mut info, item_driver_file(item));
            if cat.room_template.is_none() && child_u32(item, "type") == Some(8) {
                let itemdata = child(item, "itemdata").map(|n| inner_xml(n, &r.raw)).unwrap_or_default();
                cat.room_template = Some(format!(
                    "<item><itemdata>{itemdata}</itemdata><devicedata>{}</devicedata></item>",
                    inner_xml(dd, &r.raw)
                ));
            }
            cat.devices.insert(id, info);
        }
        Ok(cat)
    }

    /// Devices Director has discovered on the network (SDDP and friends), bound or not.
    pub async fn physical_devices(&self) -> Result<Vec<PhysicalDevice>> {
        let r = self.conn.call(Call::new("GetPhysicalDevices")).await?;
        let doc = r.doc()?;
        Ok(doc
            .descendants()
            .filter(|n| n.has_tag_name("physicaldevice"))
            .map(|n| PhysicalDevice {
                uuid: n.attribute("uuid").unwrap_or_default().into(),
                address: n.attribute("address").unwrap_or_default().into(),
                address_type: n.attribute("addresstype").and_then(|a| a.parse().ok()).unwrap_or(0),
                device_type: n.attribute("devicetype").unwrap_or_default().into(),
            })
            .collect())
    }

    /// The controllers that run a Zigbee server, each owning a mesh (`GetZservers`, what
    /// Composer's Zigbee Health page asks first). Falls back to this Director's own controller
    /// when the call isn't known.
    pub async fn zigbee_servers(&self) -> Vec<u32> {
        match self.conn.call(Call::new("GetZservers")).await {
            Ok(r) => {
                let ids = c4_zigbee::parse_servers(&r.raw);
                if ids.is_empty() { vec![self.info.device_id] } else { ids }
            }
            Err(_) => vec![self.info.device_id],
        }
    }

    /// One Zigbee answer from `server` (a controller id; this Director's own when `None`), as
    /// the XML the zserver sent. It arrives as an event after an async request, as Composer
    /// does it. Every server answers with the same event name, and other clients' requests
    /// make Director broadcast them too, so only the event naming `server` counts.
    async fn zigbee_xml(&self, server: u32, q: ZigbeeQuery) -> Result<String> {
        let (method, event, param) = q.call_and_event();
        let call = Call::new(method).num("iddevice", server);
        let mut rx = self.conn.events();
        self.conn.send_async(&call).await?;
        let wanted = server.to_string();
        let ev = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match rx.recv().await {
                    Ok(e) if e.name == event && e.param("id").as_deref() == Some(wanted.as_str()) => return Ok(e),
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return Err(SoapError::Closed),
                }
            }
        })
        .await
        .map_err(|_| SoapError::Timeout { method: method.into(), secs: 10 })??;
        Ok(ev.param(param).unwrap_or_default())
    }

    /// One Zigbee answer as JSON, with the mesh's keys blanked (see [`c4_zigbee`]).
    pub async fn zigbee(&self, server: Option<u32>, q: ZigbeeQuery) -> Result<serde_json::Value> {
        let inner = self.zigbee_xml(server.unwrap_or(self.info.device_id), q).await?;
        let mut v = match roxmltree::Document::parse(&inner) {
            Ok(d) => to_json(d.root_element()),
            Err(_) => serde_json::Value::String(c4_zigbee::redact_text(&inner).into_owned()),
        };
        c4_zigbee::redact_json(&mut v);
        Ok(v)
    }

    /// One controller's mesh, typed, as Composer's Zigbee Network view and Zigbee Health page
    /// show it: the server's state, the mesh, its access points and nodes. `now` (seconds since
    /// 1970) dates the nodes' rates. A read that fails is noted in `errors` and the rest still
    /// come back (an offline secondary answers nothing). Name the devices with
    /// [`crate::zigbee_status::attach_devices`].
    pub async fn zigbee_mesh(&self, server: u32, now: i64) -> c4_zigbee::Mesh {
        use c4_zigbee as z;
        let mut m = z::Mesh { server, ..Default::default() };
        let err = |what: &str, e: &dyn std::fmt::Display, m: &mut z::Mesh| m.errors.push(format!("{what}: {e}"));
        // The controller's own view of its server and access point (Composer's Zigbee
        // Configuration tab). Plain GET_ device commands, answered at once.
        match self.agent_read(server, "GET_ZSERVER_ENABLED_EX", &[]).await {
            Ok(r) => m.server_state = z::reply_text(&r),
            Err(e) => err("server state", &e, &mut m),
        }
        if let Ok(r) = self.agent_read(server, "GET_ZAP_STATUS_EX", &[]).await {
            m.zap_state = z::reply_text(&r);
        }
        if let Ok(r) = self.agent_read(server, "GET_ZAP_INFO", &[]).await {
            (m.zap_enabled, m.zap_coordinator) = z::parse_zap_info(&r);
        }
        match self.zigbee_xml(server, ZigbeeQuery::Server).await {
            Ok(x) => (m.version, m.started) = z::parse_server(&x),
            Err(e) => err("server", &e, &mut m),
        }
        match self.zigbee_xml(server, ZigbeeQuery::Mesh).await {
            Ok(x) => z::apply_mesh(&mut m, &x),
            Err(e) => err("mesh", &e, &mut m),
        }
        match self.zigbee_xml(server, ZigbeeQuery::Zaps).await {
            Ok(x) => m.zaps = z::parse_zaps(&x),
            Err(e) => err("access points", &e, &mut m),
        }
        match self.zigbee_xml(server, ZigbeeQuery::Nodes).await {
            Ok(x) => m.nodes = z::parse_nodes(&x, now),
            Err(e) => err("nodes", &e, &mut m),
        }
        m
    }

    /// Any read-only call, returned as JSON. The escape hatch for tools.
    pub async fn read(&self, method: &str, params: &[(String, serde_json::Value)]) -> Result<serde_json::Value> {
        const ALLOWED: &[&str] = &["Get", "Is"];
        if !ALLOWED.iter().any(|p| method.starts_with(p)) {
            return Err(DirectorError::Other(format!("{method} is not a read (only Get*/Is* calls are allowed here)")));
        }
        let mut call = Call::new(method);
        for (k, v) in params {
            call = match v {
                serde_json::Value::Number(n) => call.num(k, n.as_i64().unwrap_or(0)),
                serde_json::Value::Bool(b) => call.bool(k, *b),
                other => call.str(k, other.as_str().map(String::from).unwrap_or_else(|| other.to_string())),
            };
        }
        media_guard(&call)?;
        let r = self.conn.call(call).await?;
        let doc = r.doc()?;
        Ok(to_json(doc.root_element()))
    }

    /// A device's DYNAMIC_LIST choices (the "Driver Actions" and like dropdowns), which `GetItems`
    /// never carries. The driver publishes them with `C4:UpdatePropertyList` at init or when asked,
    /// so — as Composer does when its property page opens — we send `GET_PROPERTIES`, which makes
    /// the driver re-publish; the `UPDATE_PROPERTY_LIST` pushes land in `self.prop_lists`. Returns
    /// property name -> choices. A read (nothing changes); best-effort, so send errors are ignored.
    pub async fn property_lists(&self, device: u32) -> std::collections::BTreeMap<String, Vec<String>> {
        let had = self.prop_lists.has(device);
        let _ = self.agent_read(device, "GET_PROPERTIES", &[]).await;
        // Wait briefly for the pushes — a touch longer when we have nothing cached yet.
        for _ in 0..(if had { 4 } else { 16 }) {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if self.prop_lists.has(device) {
                // Give any sibling lists in the same burst a moment to arrive too.
                tokio::time::sleep(Duration::from_millis(150)).await;
                break;
            }
        }
        self.prop_lists.for_device(device)
    }

    /// Ask an agent for its data the way Composer's agent editors do (`SendToDevice` with a
    /// `GET_…` devicecommand, answered synchronously); returns the reply's XML. Only reads
    /// are sent: anything else is a change and goes through an [`Op`].
    pub async fn agent_read(&self, agent: u32, command: &str, params: &[(&str, &str, &str)]) -> Result<String> {
        if !crate::devicecommand::is_read_command(command) {
            return Err(DirectorError::Other(format!("{command} is not a read (only GET_*/IS_* agent commands are sent here)")));
        }
        self.send_device_command(agent, command, params).await
    }

    /// One page of the History agent's records (what Composer's History Agent › History Data
    /// shows), newest first. The agent is queried the way Composer's broker does it:
    /// `BEGIN_QUERY_EVENTS` with the filters answers a `query_id` at once, `GET_NEXT_EVENTS`
    /// reads `length` records from `offset`, and `END_QUERY` frees the query. None of these
    /// changes the project or any device, so this is a read despite the command names.
    /// `filters` are the agent's own params (`DEVICE_ID`, `CATEGORY`, `SEVERITY`, `TYPE`,
    /// `BEGIN_TS`/`END_TS` in ms since the epoch, 0 = open).
    pub async fn history_events(&self, agent: u32, filters: &[(&str, &str)], length: u32, offset: u32) -> Result<serde_json::Value> {
        let mut params: Vec<(&str, &str, &str)> = vec![("BEGIN_TS", "STRING", "0"), ("END_TS", "STRING", "0")];
        for (n, v) in filters {
            params.retain(|(p, _, _)| p != n);
            params.push((n, "STRING", v));
        }
        let begin = self.send_device_command(agent, "BEGIN_QUERY_EVENTS", &params).await?;
        let id = roxmltree::Document::parse(&begin)
            .ok()
            .and_then(|d| d.descendants().find(|n| n.has_tag_name("query_id")).and_then(|n| n.text()).map(str::to_string))
            .ok_or_else(|| DirectorError::Other(format!("the History agent didn't start a query: {}", begin.trim())))?;
        let (len, off) = (length.to_string(), offset.to_string());
        // The agent answers `Query pending` (error -5) until the result set is ready; Composer
        // waits for its `result_set_ready` push, this asks again until the page comes.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let page = loop {
            let r = self
                .send_device_command(agent, "GET_NEXT_EVENTS", &[("QUERY_ID", "STRING", &id), ("LENGTH", "INTEGER", &len), ("OFFSET", "INTEGER", &off)])
                .await;
            let pending = r.as_ref().is_ok_and(|b| b.contains("<error_code>-5</error_code>"));
            if !pending {
                break r;
            }
            if tokio::time::Instant::now() >= deadline {
                break Err(DirectorError::Other("the History agent is still preparing these records; try again in a moment".into()));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        // Free the query whatever the page read did; the agent expires it anyway.
        let _ = self.send_device_command(agent, "END_QUERY", &[("QUERY_ID", "STRING", &id)]).await;
        Ok(reply_json(&page?))
    }

    /// Send a devicecommand and return the reply's XML. Unchecked: callers send only reads
    /// ([`Self::agent_read`] gates on `GET_*`/`IS_*`; [`Self::history_events`] sends the
    /// History agent's query commands, which change nothing).
    async fn send_device_command(&self, device: u32, command: &str, params: &[(&str, &str, &str)]) -> Result<String> {
        let data = crate::devicecommand::device_command(command, params);
        let r = self.conn.call(Call::new("SendToDevice").num("iddevice", device).xml("data", data)).await?;
        Ok(r.body().to_string())
    }

    /// Read a device/room/proxy with a `GET_*`/`IS_*` device command and return the reply as
    /// JSON — what Composer does to browse a room's audio media (`GET_AUDIO_MEDIA`) or read a
    /// device's current settings. Only reads are sent (same gate as [`Self::agent_read`]); a
    /// command that changes something is a write and goes through an [`Op`]/approval instead.
    pub async fn device_read(&self, device: u32, command: &str, params: &[(&str, &str, &str)]) -> Result<serde_json::Value> {
        Ok(reply_json(&self.agent_read(device, command, params).await?))
    }

    /// What `device` pushed to its UI after `mark` (from `self.ui.mark()` taken before sending
    /// it a command), waiting until a message named `reply` arrives (with a param containing
    /// `until`, when given) or `wait` passes. Returns the messages and whether the reply came.
    pub async fn ui_replies(
        &self,
        device: u32,
        mark: u64,
        reply: Option<&str>,
        until: Option<&str>,
        wait: Duration,
    ) -> (Vec<crate::ui_events::UiMessage>, bool) {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let got = self.ui.since(device, mark);
            let done = reply.is_some_and(|r| {
                got.iter().any(|m| m.command == r && until.is_none_or(|u| m.params.values().any(|v| v.contains(u))))
            });
            if done || tokio::time::Instant::now() >= deadline {
                return (got, done);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Send a prepared sequence of calls and collect what Director created. Generic: turning an
    /// [`Op`](crate::ops::Op) into calls, and any op-specific checks, live with `Op` (see
    /// `Op::apply`); this is the raw send + reply interpretation. Callers are responsible for
    /// approval; this only executes.
    pub async fn send_calls(&self, calls: Vec<Call>) -> Result<Applied> {
        // Nothing goes if any call is a media call missing a parameter.
        for call in &calls {
            media_guard(call)?;
        }
        let mut applied = Applied::default();
        for call in calls {
            let r = self.conn.call(call).await?;
            read_reply(&r, &mut applied)?;
        }
        Ok(applied)
    }
}

/// Refuse a media-database call that lacks a parameter Director needs: one without them can
/// crash Director (see [`c4_media::check`]). Every path that sends a caller-built call passes
/// through this.
fn media_guard(call: &Call) -> Result<()> {
    c4_media::check(call).map_err(DirectorError::Other)
}

/// Wait up to `wait` for an event named `name` whose `param` is `value`.
async fn wait_for_event(rx: &mut tokio::sync::broadcast::Receiver<crate::soap::Event>, name: &str, param: &str, value: &str, wait: Duration) -> bool {
    use tokio::sync::broadcast::error::RecvError;
    tokio::time::timeout(wait, async {
        loop {
            match rx.recv().await {
                Ok(e) if e.name == name && e.param(param).as_deref().map(str::trim) == Some(value) => return true,
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return false,
            }
        }
    })
    .await
    .unwrap_or(false)
}

// Light and keypad proxies can offer gestures outside their event list.
// Keep them on the proxy. The physical driver can advertise the same capabilities.
fn item_info(id: u32, item: roxmltree::Node, dd: roxmltree::Node) -> DeviceInfo {
    let mut info = device_info_from_devicedata(id, dd);
    let driver = Some(item_driver_file(item));
    if child_u32(item, "type") != Some(7) {
        return info;
    }
    let enabled = |key: &str| info.capabilities.get(key).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if driver.is_some_and(|f| f.eq_ignore_ascii_case("light_v2.c4i")) &&
        enabled("has_button_events") && !enabled("hide_proxy_events")
    {
        // Director uses different IDs here than on legacy lights.
        for (id, label) in [
            (5001, "Top Button Released"),
            (5002, "Top Button Pushed"),
            (5003, "Top Single Tap"),
            (5004, "Top Double Tap"),
            (5005, "Top Triple Tap"),
            (5006, "Bottom Button Released"),
            (5007, "Bottom Button Pushed"),
            (5008, "Bottom Single Tap"),
            (5009, "Bottom Double Tap"),
            (5010, "Bottom Triple Tap"),
        ] {
            info.events.entry(id).or_insert_with(|| label.into());
        }
    } else if driver.is_some_and(|f| f.eq_ignore_ascii_case("light.c4i")) {
        // Some proxies supply descriptions but no event names.
        for (id, label) in [
            (1, "Top Button Pushed"),
            (2, "Top Button Released"),
            (3, "Bottom Button Pushed"),
            (4, "Bottom Button Released"),
            (5, "Level Changes"),
        ] {
            if let Some(name) = info.events.get_mut(&id).filter(|name| name.trim().is_empty()) {
                *name = label.into();
            }
        }

        // There is no single-tap flag. A paddle with multi-tap support also
        // offers a single tap, distinct from its immediate push and release.
        for (side, single, double, triple) in [
            ("Top", 5001, enabled("double_tap_top"), enabled("triple_tap_top")),
            ("Bottom", 5101, enabled("double_tap_bottom"), enabled("triple_tap_bottom")),
        ] {
            for (id, gesture, supported) in [
                (single, "Single", double || triple),
                (single + 1, "Double", double),
                (single + 2, "Triple", triple),
            ] {
                if supported {
                    info.events.entry(id).or_insert_with(|| format!("{side} {gesture} Tap"));
                }
            }
        }
    } else if info.manufacturer == "Control4" {
        // Tap groups follow the physical position. The two-button keypad uses the
        // outer positions, so its second group is 5201, not the light proxy's 5101.
        // Saved Programming on OS 3.4.3 confirms each group by its triple tap; some
        // single and double ids on the larger keypads follow the sequence.
        let positions: &[u32] = match info.model.as_str() {
            "LSZ-3W1" => &[0, 2],
            "KPZ-3B1" => &[0, 1, 2],
            "KPZ-6B1" => &[0, 1, 2, 3, 4, 5],
            _ => &[],
        };
        for (button, position) in (1..).zip(positions) {
            let (press, single) = (position * 2 + 1, position * 100 + 5001);
            for (id, action) in [
                (press, "Press"), (press + 1, "Release"),
                (single, "Single Tap"), (single + 1, "Double Tap"), (single + 2, "Triple Tap"),
            ] {
                let name = info.events.entry(id).or_default();
                if name.trim().is_empty() {
                    *name = format!("Button {button} {action}");
                }
            }
        }
    }
    info
}

#[cfg(test)]
mod paddle_tests {
    use super::*;

    fn events_for(xml: &str) -> BTreeMap<u32, String> {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let item = doc.root_element();
        item_info(10, item, child(item, "devicedata").unwrap()).events
    }

    #[test]
    fn two_button_keypad_uses_outer_tap_banks() {
        let xml = r#"<item><type>7</type><devicedata>
            <manufacturer>Control4</manufacturer><model>LSZ-3W1</model>
            <events><event><id>1</id></event><event><id>2</id></event>
            <event><id>5</id></event><event><id>6</id></event></events>
            </devicedata></item>"#;
        let events = events_for(xml);
        assert_eq!(events.keys().copied().collect::<Vec<_>>(), [1, 2, 5, 6, 5001, 5002, 5003, 5201, 5202, 5203]);
        assert_eq!(events[&1], "Button 1 Press");
        assert_eq!(events[&6], "Button 2 Release");
        assert_eq!(events[&5002], "Button 1 Double Tap");
        assert_eq!(events[&5203], "Button 2 Triple Tap");
        assert_eq!(events_for(&xml.replace("LSZ-3W1", "Other")).len(), 4);
        let named = xml.replace("<id>1</id>", "<id>1</id><name>Custom</name>");
        assert_eq!(events_for(&named)[&1], "Custom");
    }

    #[test]
    fn larger_keypads_name_every_button_position() {
        for (model, buttons) in [("KPZ-3B1", 3), ("KPZ-6B1", 6)] {
            let declared: String = (1..=12).map(|id| format!("<event><id>{id}</id></event>")).collect();
            let events = events_for(&format!(
                "<item><type>7</type><devicedata><manufacturer>Control4</manufacturer>\
                 <model>{model}</model><events>{declared}</events></devicedata></item>"
            ));
            assert_eq!(events.len(), 12 + 3 * buttons as usize);
            for button in 1..=buttons {
                let tap = 5000 + 100 * (button - 1);
                assert_eq!(events[&(button * 2 - 1)], format!("Button {button} Press"));
                assert_eq!(events[&(button * 2)], format!("Button {button} Release"));
                assert_eq!(events[&(tap + 1)], format!("Button {button} Single Tap"));
                assert_eq!(events[&(tap + 2)], format!("Button {button} Double Tap"));
                assert_eq!(events[&(tap + 3)], format!("Button {button} Triple Tap"));
            }
            // The three-button driver also declares events for buttons it doesn't have.
            assert!((buttons * 2 + 1..=12).all(|id| events[&id].is_empty()));
        }
    }

    #[test]
    fn light_v2_paddles_use_their_own_runtime_events() {
        let parse = |kind, buttons, hidden| {
            let xml = format!(r#"<item><type>{kind}</type><itemdata><config_data_file>light_v2.c4i</config_data_file></itemdata>
                <devicedata><capabilities><has_button_events>{buttons}</has_button_events><hide_proxy_events>{hidden}</hide_proxy_events>
                </capabilities><events><event><id>5002</id><name>Custom push</name></event></events></devicedata></item>"#);
            events_for(&xml)
        };
        let events = parse(7, true, false);
        assert_eq!(events.keys().copied().collect::<Vec<_>>(), [5001, 5002, 5003, 5004, 5005, 5006, 5007, 5008, 5009, 5010]);
        assert_eq!(events[&5001], "Top Button Released");
        assert_eq!(events[&5002], "Custom push");
        assert_eq!(events[&5003], "Top Single Tap");
        assert_eq!(events[&5008], "Bottom Single Tap");
        assert_eq!(events[&5009], "Bottom Double Tap");
        assert_eq!(events[&5010], "Bottom Triple Tap");
        assert_eq!(parse(7, false, false).len(), 1);
        assert_eq!(parse(7, true, true).len(), 1);
        assert_eq!(parse(6, true, false).len(), 1);
    }

    #[test]
    fn legacy_light_labels_only_fill_blank_declared_events() {
        let xml = r#"<item><type>7</type><itemdata><config_data_file>light.c4i</config_data_file></itemdata>
            <devicedata><events>
                <event><id>1</id><description>Upper press</description></event>
                <event><id>2</id><name/></event>
                <event><id>3</id></event>
                <event><id>4</id><name> </name></event>
                <event><id>5</id></event>
            </events></devicedata></item>"#;
        let events = events_for(xml);
        assert_eq!(events[&1], "Top Button Pushed");
        assert_eq!(events[&2], "Top Button Released");
        assert_eq!(events[&3], "Bottom Button Pushed");
        assert_eq!(events[&4], "Bottom Button Released");
        assert_eq!(events[&5], "Level Changes");
        assert_eq!(events.len(), 5);
    }

    #[test]
    fn only_enabled_light_proxy_taps_extend_declared_events() {
        let parse = |kind, file: &str, bottom: bool| {
            let xml = format!(r#"<item><type>{kind}</type><itemdata><config_data_file>{file}</config_data_file></itemdata>
                <devicedata><capabilities><double_tap_top>True</double_tap_top><double_tap_bottom>False</double_tap_bottom>
                <triple_tap_bottom>{bottom}</triple_tap_bottom></capabilities><events><event><id>1</id><name>Pushed</name></event></events></devicedata></item>"#);
            events_for(&xml)
        };
        let events = parse(7, "light.c4i", true);
        assert_eq!(events[&1], "Pushed");
        assert!(!events.contains_key(&2));
        assert_eq!(events[&5001], "Top Single Tap");
        assert_eq!(events[&5101], "Bottom Single Tap");
        assert_eq!(events[&5002], "Top Double Tap");
        assert!(!events.contains_key(&5102));
        assert!(!events.contains_key(&5003));
        assert_eq!(events[&5103], "Bottom Triple Tap");
        assert!(!parse(7, "light.c4i", false).contains_key(&5101));
        assert_eq!(parse(6, "switch.c4i", true).len(), 1);
        assert_eq!(parse(7, "light_v2.c4i", true).len(), 1);
    }
}

/// What a change's reply says: the ids Director gave what it created, a driver's answer, or a
/// refusal that came back as success.
fn read_reply(r: &crate::soap::Reply, applied: &mut Applied) -> Result<()> {
    // Agents answer a change they refuse with `<failure>why</failure>` rather than an error.
    if r.method == "SendToDevice" {
        if let Some(why) = crate::devicecommand::reply_failure(r.body()) {
            return Err(DirectorError::Other(format!("the agent refused it: {why}")));
        }
        // What the driver answered (its ExecuteCommand return), for the caller to read.
        let body = r.body().trim();
        if !body.is_empty() {
            applied.notes.push(body.to_string());
        }
    }
    let doc = r.doc()?;
    for n in doc.descendants() {
        if n.has_tag_name("protocol") || n.has_tag_name("proxy") {
            if let Some(id) = n.text().and_then(|t| t.trim().parse().ok()) {
                applied.created.push(id);
            }
        }
    }
    // Director answers an AddCodeItem it won't take (an Else that follows no If, say)
    // with success and no id, and stores nothing.
    if r.method == "AddCodeItem" && r.body().trim().parse::<u32>().is_err() {
        return Err(DirectorError::Other(
            "Director didn't add the programming line (it gave no id back); check where it was meant to go".into(),
        ));
    }
    // It answers an AddCodeItemToExpression it won't take (the If's id is wrong or stale) the
    // same way, and the id it would have given is used up anyway (seen on the 3.3.3 Virtual
    // Director), so later ids can't be predicted from it.
    if r.method == "AddCodeItemToExpression" && r.body().trim().parse::<u32>().is_err() {
        return Err(DirectorError::Other(
            "Director didn't add the AND/OR part (it gave no id back); the If may have changed since it was read, so reload the programming and try again".into(),
        ));
    }
    // AddItem, AddVariable, AddCodeItem and AddCodeItemToExpression answer with the bare new id.
    if matches!(r.method.as_str(), "AddItem" | "AddVariable" | "AddCodeItem" | "AddCodeItemToExpression") {
        if let Ok(id) = r.body().trim().parse() {
            applied.created.push(id);
        }
    }
    Ok(())
}

/// The `<binding>`s of a `GetBindingsByDevice` reply. `provider` 1 is an output.
pub fn parse_live_connections(root: roxmltree::Node) -> Vec<ConnectionDef> {
    root.descendants()
        .filter(|n| n.has_tag_name("binding") && child(*n, "bindingid").is_some())
        .map(|b| ConnectionDef {
            id: child_u32(b, "bindingid").unwrap_or(0),
            name: child_text(b, "name").unwrap_or_default().into(),
            consumer: child_text(b, "provider").is_some_and(|v| v.trim() == "0"),
            conn_type: child_u32(b, "type").unwrap_or(0),
            classes: child(b, "bindingclasses")
                .map(|cs| {
                    cs.children()
                        .filter(|c| c.has_tag_name("bindingclass"))
                        .filter_map(|c| child_text(c, "class"))
                        .map(|t| t.trim().to_string())
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod live_connection_tests {
    use super::*;


    #[test]
    fn reads_a_runtime_relay_input() {
        let raw = r#"<c4soap name="GetBindingsByDevice" result="1"><bindings><binding><bindingclasses><bindingclass><autobind>0</autobind><class>RELAY</class></bindingclass></bindingclasses><bindingid>1</bindingid><deviceid>236</deviceid><name>Open-Close</name><provider>0</provider><type>1</type></binding><binding><bindingclasses><bindingclass><class>BUTTON_LINK</class></bindingclass></bindingclasses><bindingid>500</bindingid><name>Toggle</name><provider>1</provider><type>1</type></binding></bindings></c4soap>"#;
        let doc = roxmltree::Document::parse(raw).unwrap();
        let got = parse_live_connections(doc.root_element());
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id, got[0].name.as_str(), got[0].consumer, got[0].classes.clone()), (1, "Open-Close", true, vec!["RELAY".to_string()]));
        assert!(!got[1].consumer);

        let mut cat = Catalog::default();
        cat.devices.insert(236, DeviceInfo { id: 236, connections: vec![got[1].clone()], ..Default::default() });
        cat.add_runtime_connections(236, got);
        assert_eq!(cat.devices[&236].connections.iter().map(|c| c.id).collect::<Vec<_>>(), vec![500, 1]);
    }
}

/// A device's answer to a command as JSON when it is XML, else as text.
pub fn reply_json(body: &str) -> serde_json::Value {
    match roxmltree::Document::parse(body) {
        Ok(d) => to_json(d.root_element()),
        Err(_) => serde_json::Value::String(body.to_string()),
    }
}

#[cfg(test)]
mod reply_tests {
    use super::{Applied, read_reply, reply_json};

    #[test]
    fn new_ids_come_from_the_reply() {
        // As a 3.4.3 controller answered AddVariable: the new id, bare.
        let mut a = Applied::default();
        let r = |method: &str, raw: &str| crate::soap::Reply { method: method.into(), raw: raw.into() };
        read_reply(&r("AddVariable", r#"<c4soap name="AddVariable" result="1">946</c4soap>"#), &mut a).unwrap();
        read_reply(&r("RemoveVariable", r#"<c4soap name="RemoveVariable" result="1"/>"#), &mut a).unwrap();
        assert_eq!(a.created, [946]);
        assert!(read_reply(&r("AddCodeItem", r#"<c4soap name="AddCodeItem" result="1"></c4soap>"#), &mut a).is_err());
    }

    #[test]
    fn reads_one_or_many_runtime_events_by_id() {
        let parse = |xml: &str| super::event_names(roxmltree::Document::parse(xml).unwrap().root_element());
        assert_eq!(parse("<events><event><id>10</id><name>Pressed</name></event></events>")[&10], "Pressed");
        let names = parse("<events><event><id>11</id><name>Upper tap</name><sort_order>-1</sort_order></event>
            <event><id>12</id><name>Lower tap</name></event></events>");
        assert_eq!(names[&11], "Upper tap");
        assert_eq!(names[&12], "Lower tap");
    }

    #[test]
    fn reads_xml_answers_as_json_and_keeps_text() {
        assert_eq!(reply_json("<result><ok>1</ok></result>")["ok"], serde_json::json!("1"));
        assert_eq!(reply_json("plain text"), serde_json::json!("plain text"));
    }
}

#[cfg(test)]
mod builtin_event_tests {
    use super::*;

    #[test]
    fn a_lock_proxy_gets_its_events() {
        // A lock proxy as GetItems has it: no events of its own.
        let mut info = DeviceInfo { id: 937, ..Default::default() };
        add_builtin_proxy_events(&mut info, "Lock.c4i");
        assert_eq!(info.events.len(), 10);
        assert_eq!(info.events[&1], "Locked");
        assert_eq!(info.events[&6], "Unlocked Proxy");
        assert_eq!(info.events[&10], "Battery Critical");
        assert!(info.events_partial);
        // A declared event keeps its name; another driver gets nothing.
        let mut declared = DeviceInfo { events: [(1, "Bolted".to_string())].into(), ..Default::default() };
        add_builtin_proxy_events(&mut declared, "lock.c4i");
        assert_eq!(declared.events[&1], "Bolted");
        let mut other = DeviceInfo::default();
        add_builtin_proxy_events(&mut other, "light_v2.c4i");
        assert!(other.events.is_empty());
        let names = Catalog { devices: [(937, info)].into(), ..Default::default() }.names();
        assert_eq!(names.event(937, 3), Some("Locked Manually"));
    }

    #[test]
    fn an_item_is_keyed_by_its_driver_file() {
        // As GetItems has them: the proxy names lock.c4i in itemdata, the protocol device its own c4z.
        let xml = "<items>\
            <item><id>937</id><itemdata><config_data_file>lock.c4i</config_data_file></itemdata></item>\
            <item><id>936</id><c4i>openable_lock.c4z</c4i><itemdata/></item>\
            <item><id>5</id><c4i>Lock.c4i</c4i></item>\
            </items>";
        let doc = roxmltree::Document::parse(xml).unwrap();
        let files: Vec<&str> = doc.descendants().filter(|n| n.has_tag_name("item")).map(item_driver_file).collect();
        assert_eq!(files, ["lock.c4i", "openable_lock.c4z", "Lock.c4i"]);
        let mut protocol = DeviceInfo::default();
        add_builtin_proxy_events(&mut protocol, files[1]);
        assert!(protocol.events.is_empty() && !protocol.events_partial);
    }

    #[test]
    fn the_timer_agents_events_and_commands_follow_its_timers() {
        use crate::agents::{AgentData, AgentState, parse_timers};
        let with = |xml: &str| {
            let mut a = AgentState::default();
            a.agent_data.insert(8, AgentData::Timers { timers: parse_timers(xml) });
            a
        };
        let (none, one) = (with("<timers/>"), with(r#"<timers><timer name="Fan" id="1" timeval="5000" repeating="0" status="0"/></timers>"#));
        let mut c = Catalog::default();
        c.devices.insert(8, DeviceInfo { id: 8, ..Default::default() });
        for (agents, events) in [(&none, 0), (&one, 6), (&none, 0)] {
            assert!(!c.has_schedule_events(agents));
            c.set_schedule_events(agents);
            assert!(c.has_schedule_events(agents));
            let d = &c.devices[&8];
            assert_eq!((d.events.len(), d.commands.len(), d.commands[0].params[0].items.len()), (events, 6, events / 6));
        }
    }
}
