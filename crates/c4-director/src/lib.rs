//! A client for a Control4 controller's Director: a connected session with the reads and writes
//! Composer performs, the event readers it keeps while connected ([`lua_output`], [`ui_events`],
//! [`variable_events`]), SDDP [`discovery`], which of a controller's services answer from here
//! ([`reach`]), and finding Composer Pro's remote-support relay on this computer ([`sidecar`]).
//!
//! It knows the project model and the catalog of driver definitions (c4-project), but not the
//! changes made to them or the built-in agents: those build on this.
//!
//! Cargo features, all on by default: `discovery` (SDDP), `reach`, `updates` (the Driver Update
//! and Update Manager agents' calls) and `zwave` (the Z-Wave agent's calls and pushes). With
//! `default-features = false` it is the client alone. See the README.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

#[cfg(feature = "discovery")]
pub mod discovery;
pub mod lua_output;
#[cfg(feature = "reach")]
pub mod reach;
pub mod sidecar;
pub mod ui_events;
pub mod variable_events;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use c4_dialect::Dialect;
use c4_project::catalog::{self, Catalog, ConnectionDef};
use c4_project::ModelError;
use c4_soap::devicecommand::{DeviceCommand, reply_failure};
use c4_soap::soap::{Call, Connection, Identity, SoapError, TLS_PORT};
use c4_soap::xml::{child_text, to_json};

#[derive(Debug, thiserror::Error)]
pub enum DirectorError {
    #[error(transparent)]
    Soap(#[from] SoapError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Route(#[from] c4_net::RouteError),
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
        Self::connect_via(&c4_net::Route::Direct, host, identity, pin).await
    }

    /// [`Self::connect`] by `route`: directly, or through the site's proxy.
    pub async fn connect_via(route: &c4_net::Route, host: &str, identity: &Identity, pin: Option<&str>) -> Result<Self> {
        let (name, port) = c4_soap::soap::split_addr(host, TLS_PORT);
        let stream = route.connect(&name, port).await.map_err(|source| SoapError::Connect { host: name.clone(), source })?;
        Self::connect_over(stream, &name, host, identity, pin).await
    }

    /// [`Self::connect`] over a stream the caller opened: `name` is the Director's name for
    /// TLS, `host` the address it is saved under (`DirectorInfo::host`).
    pub async fn connect_over(
        stream: impl c4_soap::soap::Transport,
        name: &str,
        host: &str,
        identity: &Identity,
        pin: Option<&str>,
    ) -> Result<Self> {
        let conn = Connection::connect_over(stream, name, identity, pin).await?;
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
        Ok(catalog::event_names(doc.root_element()))
    }

    /// A device's connections as Director has them now, including the ones its driver adds at
    /// runtime, which `GetItems` (and so [`Self::catalog`]) doesn't list.
    pub async fn live_connections(&self, device: u32) -> Result<Vec<ConnectionDef>> {
        let r = self.conn.call(Call::new("GetBindingsByDevice").num("iddevice", device as i64)).await?;
        Ok(catalog::parse_live_connections(r.doc()?.root_element()))
    }

    /// A device's variables as Director has them now, including the ones its driver created
    /// while running, which the project file (and so the snapshot) leaves out.
    pub async fn live_variables(&self, device: u32) -> Result<Vec<c4_project::Variable>> {
        let r = self.conn.call(Call::new("GetVariablesByDevice").num("iddevice", device as i64)).await?;
        Ok(r.doc()?.descendants().filter(|n| n.has_tag_name("variable")).map(c4_project::parse_variable).collect())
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
    #[cfg(feature = "updates")]
    pub async fn evaluate_driver(&self, agent: u32, filename: &str, new_xml: &str) -> Result<c4_updates::driver_update::Evaluation> {
        let r = self.conn.call(c4_updates::driver_update::evaluate_call(agent, filename, new_xml)).await?;
        if let Some(why) = reply_failure(r.body()) {
            return Err(DirectorError::Other(format!("the Driver Update agent refused the question: {why}")));
        }
        c4_updates::driver_update::parse_evaluation(r.body())
            .ok_or_else(|| DirectorError::Other(format!("couldn't read the Driver Update agent's answer: {}", r.body())))
    }

    /// Replace the installed driver with the file already on the controller. Answered later
    /// by events, so this only sends.
    #[cfg(feature = "updates")]
    pub async fn update_driver(&self, agent: u32, filename: &str, director_restart: bool) -> Result<()> {
        Ok(self.conn.send_async(&c4_updates::driver_update::update_call(agent, filename, director_restart)).await?)
    }

    /// [`Self::update_driver`] for several files in one agent call.
    #[cfg(feature = "updates")]
    pub async fn update_drivers(&self, agent: u32, files: &[(String, bool)]) -> Result<()> {
        Ok(self.conn.send_async(&c4_updates::driver_update::update_call_many(agent, files)).await?)
    }

    /// Ask the Update Manager agent for each device's update status; it answers with
    /// `device_status` events in [`Self::ui`]. Changes nothing.
    #[cfg(feature = "updates")]
    pub async fn os_update_status(&self, agent: u32) -> Result<()> {
        Ok(self.conn.send_async(&c4_updates::status_call(agent)).await?)
    }

    /// Have the Update Manager agent install `release` from `catalog`, then ask what it will
    /// fetch (`GET_UPDATE_INFO`), as Composer does. Answered by events.
    #[cfg(feature = "updates")]
    pub async fn start_os_update(&self, agent: u32, release: &str, catalog: &str) -> Result<()> {
        self.conn.send_async(&c4_updates::start_call(agent, release, catalog)).await?;
        Ok(self.conn.send_async(&c4_updates::manager::read_call(agent, c4_updates::manager::Read::UpdateInfo)).await?)
    }

    /// Ask the Update Manager agent one of its parameterless questions. Those answered in the
    /// reply return its XML; the rest return "" and answer with events in [`Self::ui`].
    /// Changes nothing.
    #[cfg(feature = "updates")]
    pub async fn os_update_read(&self, agent: u32, read: c4_updates::manager::Read) -> Result<String> {
        let call = c4_updates::manager::read_call(agent, read);
        if read.in_reply() {
            return Ok(self.conn.call(call).await?.body().to_string());
        }
        self.conn.send_async(&call).await?;
        Ok(String::new())
    }

    /// Ask the Z-Wave agent for its controllers; it answers with a `GET_CONTROLLER_STATUS`
    /// push in [`Self::ui`]. Changes nothing.
    #[cfg(feature = "zwave")]
    pub async fn zwave_status(&self, agent: u32) -> Result<()> {
        Ok(self.conn.send_async(&c4_zwave::status_call(agent)).await?)
    }

    /// Send the Z-Wave agent a mesh change, as Composer does (async); its progress arrives as
    /// pushes in [`Self::ui`]. Untested: no controller with Z-Wave has answered it.
    #[cfg(feature = "zwave")]
    pub async fn zwave(&self, agent: u32, action: &c4_zwave::ZwaveAction) -> Result<()> {
        action.validate().map_err(DirectorError::Other)?;
        Ok(self.conn.send_async(&action.call(agent)).await?)
    }

    /// Ask the Update Manager agent whether the system can move to `release` (Composer's
    /// pre-flight); it answers with an `update_evaluation_result` event in [`Self::ui`].
    /// Changes nothing. Untested on a controller.
    #[cfg(feature = "updates")]
    pub async fn evaluate_os_update(&self, agent: u32, release: &str, catalog: &str) -> Result<()> {
        Ok(self.conn.send_async(&c4_updates::evaluate_call(agent, release, catalog)).await?)
    }

    /// Have the Update Manager agent cancel an update waiting to start. Untested on a controller.
    #[cfg(feature = "updates")]
    pub async fn cancel_os_update(&self, agent: u32) -> Result<Applied> {
        self.conn.send_async(&c4_updates::cancel_call(agent)).await?;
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

    /// The whole project as `Upload` returns it: the `<currentstate>` document a backup stores.
    pub async fn upload(&self) -> Result<String> {
        let r = self
            .conn
            .call(Call::new("Upload").num("flags", self.dialect.upload_flags).timeout(Duration::from_secs(180)))
            .await?;
        Ok(r.body().to_string())
    }

    /// Driver definitions for every item (connection names, events, property schemas).
    pub async fn catalog(&self) -> Result<Catalog> {
        let r = self.conn.call(Call::new("GetItems").timeout(Duration::from_secs(180))).await?;
        let doc = r.doc()?;
        Ok(Catalog::from_items(&doc, &r.raw))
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
    /// openComposer's `zigbee_status::attach_devices`.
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
    /// are sent: anything else is a change and goes through an `Op`.
    pub async fn agent_read(&self, agent: u32, command: &str, params: &[(&str, &str, &str)]) -> Result<String> {
        if !is_read_command(command) {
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
        let data = DeviceCommand::new(command).params(params.iter().copied());
        let r = self.conn.call(Call::new("SendToDevice").num("iddevice", device).xml("data", data)).await?;
        Ok(r.body().to_string())
    }

    /// Read a device/room/proxy with a `GET_*`/`IS_*` device command and return the reply as
    /// JSON — what Composer does to browse a room's audio media (`GET_AUDIO_MEDIA`) or read a
    /// device's current settings. Only reads are sent (same gate as [`Self::agent_read`]); a
    /// command that changes something is a write and goes through an `Op` and an approval instead.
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
    /// `Op` into calls, and any op-specific checks, live with `Op` (see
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
async fn wait_for_event(rx: &mut tokio::sync::broadcast::Receiver<c4_soap::soap::Event>, name: &str, param: &str, value: &str, wait: Duration) -> bool {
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

/// What a change's reply says: the ids Director gave what it created, a driver's answer, or a
/// refusal that came back as success.
fn read_reply(r: &c4_soap::soap::Reply, applied: &mut Applied) -> Result<()> {
    // Agents answer a change they refuse with `<failure>why</failure>` rather than an error.
    if r.method == "SendToDevice" {
        if let Some(why) = reply_failure(r.body()) {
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

/// Commands that only read: what [`Director::agent_read`] and [`Director::device_read`] send
/// without an approval. Wider than `c4_soap::devicecommand::is_read_command`: the Timer
/// agent names its list read without the underscore, the Communication agent its gateway reads,
/// and the Access agent asks for a user's settings with QUERY_.
pub fn is_read_command(command: &str) -> bool {
    let c = command.to_ascii_uppercase();
    c.starts_with("GET_")
        || c.starts_with("IS_")
        || matches!(c.as_str(), "GETTIMERS" | "GETGATEWAYSTATUS" | "GETGATEWAYTLS" | "GETGATEWAYSRTP" | "GETSIPPROXYIP" | "QUERY_CURRENT_SETTINGS")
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
        let r = |method: &str, raw: &str| c4_soap::soap::Reply { method: method.into(), raw: raw.into() };
        read_reply(&r("AddVariable", r#"<c4soap name="AddVariable" result="1">946</c4soap>"#), &mut a).unwrap();
        read_reply(&r("RemoveVariable", r#"<c4soap name="RemoveVariable" result="1"/>"#), &mut a).unwrap();
        assert_eq!(a.created, [946]);
        assert!(read_reply(&r("AddCodeItem", r#"<c4soap name="AddCodeItem" result="1"></c4soap>"#), &mut a).is_err());
    }

    #[test]
    fn reads_xml_answers_as_json_and_keeps_text() {
        assert_eq!(reply_json("<result><ok>1</ok></result>")["ok"], serde_json::json!("1"));
        assert_eq!(reply_json("plain text"), serde_json::json!("plain text"));
    }
}

#[cfg(test)]
mod read_gate_tests {
    use super::is_read_command;

    #[test]
    fn read_gate_allows_gets_and_refuses_mutations() {
        // device_read / agent_read send a command only if this says it reads. Media browse
        // (GET_AUDIO_MEDIA) and queries must pass; anything that acts must not.
        assert!(is_read_command("GET_AUDIO_MEDIA"));
        assert!(is_read_command("is_muted"));
        assert!(is_read_command("GetTimers"));
        assert!(is_read_command("getSipProxyIP") && is_read_command("GetGatewayStatus"));
        assert!(!is_read_command("GatewayChanged") && !is_read_command("QUERY_ACCESS_CODE"));
        assert!(!is_read_command("SELECT_AUDIO_DEVICE"));
        assert!(!is_read_command("SET_VOLUME_LEVEL"));
    }
}
