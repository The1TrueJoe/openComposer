//! The MCP server: streamable HTTP on the configured port, bearer-token protected.
//!
//! `/mcp` is for external clients (Claude Code, Codex, anything MCP); `/agent/mcp`
//! is the same tool set for the in-app agent, so approval cards can say who asked.
//! Stateless JSON responses (as in junohouse/core) keep it simple for every client.
//! Sign-in through the browser for clients without a token is [`oauth`]. The container server
//! also serves health and change events at `/events` ([`serve_events`]).

pub mod oauth;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::sse::{self, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, ServerHandler, tool, tool_handler, tool_router};
use serde_json::{Value, json};

use opencomposer_core::actions::{self, *};
use opencomposer_core::driver_dev;
use opencomposer_core::state::{App, AppResult};
use opencomposer_core::mcp_status::{self, McpStatus};


const INSTRUCTIONS: &str = concat!(
    "openComposer gives you a Control4 system the way Composer Pro sees it. \
Start with project_overview, then get_item for detail (properties, connections, events). \
Connections are bindings between a provider output and a consumer input of the same class. \
To change anything call propose_changes with a list of ops; the user reviews a project diff \
and approves or declines, and the result tells you what happened. Never assume a change \
was applied until the result says status=applied. Discovered network devices map to drivers \
through their SDDP search type (search_drivers with search_type). ",
    opencomposer_core::driver_guidance!(),
    opencomposer_core::diagnostics_guidance!(),
    opencomposer_core::controller_guidance!()
);

#[derive(Clone)]
pub struct OpenComposerMcp {
    app: Arc<App>,
    source: &'static str,
    tool_router: ToolRouter<Self>,
}

fn result(r: AppResult<Value>) -> Result<CallToolResult, McpError> {
    Ok(match r {
        Ok(v) if v.is_object() => CallToolResult::structured(v),
        Ok(v) => CallToolResult::structured(json!({ "result": v })),
        Err(e) => CallToolResult::structured_error(json!({ "error": e.to_string() })),
    })
}

impl OpenComposerMcp {
    pub fn new(app: Arc<App>, source: &'static str) -> Self {
        Self { app, source, tool_router: Self::tool_router() }
    }

    async fn run(&self, tool: &str, summary: String, f: impl Future<Output = AppResult<Value>>) -> Result<CallToolResult, McpError> {
        let t = Instant::now();
        let r = opencomposer_core::service_status::noted(&self.app, tool, f.await).await;
        let ms = t.elapsed().as_millis() as u64;
        let detail = match &r {
            Ok(_) => summary,
            Err(e) => format!("{summary}: {e}"),
        };
        self.app.log(self.source, tool, detail, r.is_ok(), ms);
        result(r)
    }
}

#[tool_router]
impl OpenComposerMcp {
    #[tool(description = "List the Control4 Directors set up in openComposer, which is active, and their access mode.",
        annotations(read_only_hint = true))]
    async fn list_directors(&self) -> Result<CallToolResult, McpError> {
        let connected = self.app.connected().await;
        self.run("list_directors", String::new(), async { Ok(actions::list_directors(&self.app, &connected)) }).await
    }

    #[tool(description = "Connect to a Director (if needed) and return its name, OS version and access mode.",
        annotations(read_only_hint = true))]
    async fn director_info(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("director_info", a.director.clone().unwrap_or_default(), actions::director_info(&self.app, a)).await
    }

    #[tool(description = "Rooms with their devices (ids, names, driver files), agents, and project counts. Start here.",
        annotations(read_only_hint = true))]
    async fn project_overview(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("project_overview", String::new(), actions::overview(&self.app, a)).await
    }

    #[tool(description = "Find items by name, driver file name or room name.", annotations(read_only_hint = true))]
    async fn find_items(&self, Parameters(a): Parameters<FindArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("“{}”", a.query);
        self.run("find_items", s, actions::find_items(&self.app, a)).await
    }

    #[tool(description = "Everything about one item: driver/manufacturer/model, properties with their types and options, \
        actions, every connection and what it is connected to, network identity, variables, events with programming, proxies.",
        annotations(read_only_hint = true))]
    async fn get_item(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.id);
        self.run("get_item", s, actions::get_item(&self.app, a)).await
    }

    #[tool(description = "Connection (binding) definitions across the project with what each is connected to. \
        Filter by device, class (HDMI, IR_OUT, STEREO…) or only unconnected ones.", annotations(read_only_hint = true))]
    async fn list_connections(&self, Parameters(a): Parameters<ConnectionsArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?} {:?}", a.device, a.class);
        self.run("list_connections", s, actions::connections(&self.app, a)).await
    }

    #[tool(description = "Programming: each event and the lines of code under it, optionally for one device or agent. \
        A project variable's \"When the variable … changes\" event is listed under device 100001 (Variables) with event = the variable's id.",
        annotations(read_only_hint = true))]
    async fn get_programming(&self, Parameters(a): Parameters<ProgrammingArgs>) -> Result<CallToolResult, McpError> {
        self.run("get_programming", format!("{:?}", a.device), actions::programming(&self.app, a)).await
    }

    #[tool(description = "Variables programming can test and set (If/While conditions, add_variable_command): \
        each with its owner device, type (String, Number, Float, Boolean…), whether it's read-only, and its value.",
        annotations(read_only_hint = true))]
    async fn get_variables(&self, Parameters(a): Parameters<VariablesArgs>) -> Result<CallToolResult, McpError> {
        self.run("get_variables", format!("{:?}", a.device), actions::variables(&self.app, a)).await
    }

    #[tool(description = "Network identities (SDDP/IP/Zigbee bindings) in the project and every device Director has \
        discovered, including devices outside the project. Inspect diagnostics for changed addresses. Review non-null repair operations before using propose_changes.", annotations(read_only_hint = true))]
    async fn network_status(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("network_status", String::new(), actions::network(&self.app, a)).await
    }

    #[tool(description = "Listen for SDDP announcements on this computer's network: device type, IP, manufacturer, \
        model and the driver file each device names.", annotations(read_only_hint = true))]
    async fn discover_sddp(&self, Parameters(a): Parameters<SddpArgs>) -> Result<CallToolResult, McpError> {
        self.run("discover_sddp", String::new(), actions::discover_sddp(a)).await
    }

    #[tool(description = "Detect a Composer Pro remote-support session on this computer (its 10.123.x.y relay adapter) \
        and return the local address a controller is reachable at through it. Read-only: inspects this machine's \
        network interfaces and probes the Director port with a plain TCP connect. Add a reported director_addr as a \
        Director to connect through the session as a standard client.", annotations(read_only_hint = true))]
    async fn detect_sidecar(&self) -> Result<CallToolResult, McpError> {
        self.run("detect_sidecar", String::new(), actions::detect_sidecar()).await
    }

    #[tool(description = "Check which of a controller's services answer from here over the current network path: \
        Director (5021 or the given port), the web API (443) and the system manager (5810). Use it for a controller \
        reached through a path to its site (site VPN, WireGuard or Tailscale route, SSH or port forward, Composer \
        remote session) before connecting, or when a connection fails, to tell a path that's down from one that \
        forwards only some ports. Give host (and web_api_addr for a forwarded Director), or a saved director. Plain \
        TCP connects only: no TLS, no certificate, nothing written, no remote session opened.", annotations(read_only_hint = true))]
    async fn check_reach(&self, Parameters(a): Parameters<ReachArgs>) -> Result<CallToolResult, McpError> {
        let s = a.host.clone().or_else(|| a.director.clone()).unwrap_or_default();
        self.run("check_reach", s, actions::check_reach(&self.app, a)).await
    }

    #[tool(description = "Every Zigbee mesh in the project: one per controller that runs a Zigbee server. For each: \
        the server's state, channel and PAN ids, its access points, and its nodes with the project device bound to \
        each (by Zigbee address), firmware, online state, signal (RSSI/LQI), counters, failure and reboot rates, \
        and a health verdict with reasons; plus project devices whose Zigbee address no mesh reports. Start here \
        for any Zigbee question. Never includes the mesh keys.", annotations(read_only_hint = true))]
    async fn zigbee_overview(&self, Parameters(a): Parameters<ZigbeeOverviewArgs>) -> Result<CallToolResult, McpError> {
        let s = a.server.map(|id| id.to_string()).unwrap_or_default();
        self.run("zigbee_overview", s, actions::zigbee_overview(&self.app, a)).await
    }

    #[tool(description = "One raw Zigbee answer from a controller's zserver: server, mesh, nodes or zaps, as the \
        controller's XML turned into JSON (ids are EUI-64s as little-endian decimal; zigbee_overview decodes them). \
        `server` picks the controller (device id; default the Director's own). Keys are blanked. To manage the mesh \
        (permit-join to pair, remove a node, flash an access point) propose a zigbee_control op whose iddevice is \
        that server. Permit-join only opens the mesh, for up to 254 seconds: ask the user to press the device's own \
        pairing buttons in that time, since nothing joins without it. To pair a joined device to its driver use add_network_binding type 3.",
        annotations(read_only_hint = true))]
    async fn zigbee(&self, Parameters(a): Parameters<ZigbeeArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?}{}", a.query, a.server.map(|id| format!(" @{id}")).unwrap_or_default());
        self.run("zigbee", s, actions::zigbee(&self.app, a)).await
    }

    #[tool(description = "Search for a driver across Control4's online database (~25k drivers) and the open \
        registry (Open C4 Drivers) at once, by text; or by SDDP search type (Control4 only). Returns `drivers` \
        with each result's `source` (control4 | openc4drivers) and `install_from` token to pass to \
        install_driver/add_driver (`online` for Control4, `registry:<id>` for the registry), plus file names, \
        proxies, and for registry drivers the GitHub `repo_url`, `issues_url`, `releases_url` and star count. For a registry driver's full \
        details, version history and bundled docs, call registry_driver with its id.", annotations(read_only_hint = true))]
    async fn search_drivers(&self, Parameters(a): Parameters<DriverSearchArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("“{}” {:?}", a.text, a.search_type);
        self.run("search_drivers", s, actions::search_drivers(&self.app, a)).await
    }

    #[tool(description = "Snap One service status: what Snap One's public status page reports about its cloud \
        services. `summary` lists the components that aren't operational, open incidents and maintenance; with \
        `area` (drivers, updates, remote, account), `notes` says in sentences what affects that area. Use it when the \
        driver database, a driver download or an OS update fails. `available` false: the page couldn't be read; \
        `enabled` false: turned off in Settings. Cached for five minutes.", annotations(read_only_hint = true))]
    async fn service_status(&self, Parameters(a): Parameters<opencomposer_core::service_status::StatusArgs>) -> Result<CallToolResult, McpError> {
        self.run("service_status", String::new(), opencomposer_core::service_status::status(&self.app, a)).await
    }

    #[tool(description = "Full record of one Open C4 Drivers registry driver, by its id (from a search_drivers \
        result): version history (each with release notes and a download), what it works with and requires, the \
        bundled documentation (HTML/text), and its GitHub `repo_url`, `issues_url` and `releases_url`. Install it with \
        install_driver/add_driver using from `registry:<id>` (or `registry:<id>@<tag>` for a specific release).",
        annotations(read_only_hint = true))]
    async fn registry_driver(&self, Parameters(a): Parameters<RegistryDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = a.id.clone();
        self.run("registry_driver", s, actions::registry_driver(&self.app, a)).await
    }

    #[tool(description = "Backups (.c4p) in openComposer's library, including restore points taken before each approved change.",
        annotations(read_only_hint = true))]
    async fn list_backups(&self) -> Result<CallToolResult, McpError> {
        self.run("list_backups", String::new(), async { Ok(actions::list_backups(&self.app)) }).await
    }

    #[tool(description = "Save the live project to the backup library as a .c4p (only reads). It holds the project, \
        the driver files and custom wallpapers (web API), and the media database (mm.db), identity database \
        (identity.db), images and announcements, copied over SSH when openComposer can log in as root (its key from a \
        takeover, or the stock login on OS 4.1 and older). `extras_notes` says what was left out and why. \
        With zwave_memory, the controller first saves its Z-Wave memory, as Composer's full backup does (one approval; \
        the memory stays on the controller; untested).",
        annotations(read_only_hint = true))]
    async fn backup_project(&self, Parameters(a): Parameters<BackupArgs>) -> Result<CallToolResult, McpError> {
        self.run("backup_project", String::new(), actions::backup_now(&self.app, a, self.source)).await
    }

    #[tool(description = "Z-Wave, as Composer's Z-Wave view shows it: the Z-Wave agent's controllers (status, whether \
        Z-Wave is enabled, mesh id, node count, S2), whether the mesh can be changed and why not, the nodes bound to \
        project devices, what the agent pushed lately (each with what it means) and what it is waiting for (an S2 PIN, or \
        whether to restore a saved network). Changes nothing. Untested: no controller with Z-Wave has answered it.",
        annotations(read_only_hint = true))]
    async fn zwave(&self, Parameters(a): Parameters<ZwaveArgs>) -> Result<CallToolResult, McpError> {
        self.run("zwave", String::new(), actions::zwave(&self.app, a)).await
    }

    #[tool(description = "Change the Z-Wave mesh through the Z-Wave agent, one approval each: action = \
        {zwave: add_to_mesh, operation: enter|abort} (include a device), {zwave: remove_from_mesh, operation: enter|abort} \
        (exclude one), {zwave: add_dsk, pin, remainder} (the 5-digit S2 PIN printed on the device, while zwave says it is \
        waiting for one; remainder as zwave shows it), {zwave: remove_failed, node} (a failed node no device uses; it must be \
        factory reset to join again), {zwave: neighbor_update, node}, {zwave: manage_nvm, operation: save|restore} (the \
        controller's Z-Wave memory) or {zwave: authorize_nvm, restore} (answer the agent's restore question). Returns the \
        agent's answers. Bind a joined node to its device with zwave_bind. Untested on a controller with Z-Wave.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn zwave_control(&self, Parameters(a): Parameters<ZwaveControlArgs>) -> Result<CallToolResult, McpError> {
        let s = a.action.command().to_string();
        self.run("zwave_control", s, actions::zwave_control(&self.app, a, self.source)).await
    }

    #[tool(description = "Bind a Z-Wave node (its address from zwave or network_status) to a project device, as Composer's \
        identify does: a network binding of address type 8. One approval. A node already bound is refused. Untested.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn zwave_bind(&self, Parameters(a): Parameters<ZwaveBindArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{} {}", a.device, a.node);
        self.run("zwave_bind", s, actions::zwave_bind(&self.app, a, self.source)).await
    }

    #[tool(description = "Leave devices out of Composer's diagnostics pages (Network, Zigbee Health), or put them back \
        (ignore false). The list is Composer's own project variable CP-DiagnosticsIgnoredDevices; network_status and \
        zigbee_overview show it. One approval.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn diagnostics_ignore(&self, Parameters(a): Parameters<DiagnosticsIgnoreArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?} {}", a.devices, a.ignore);
        self.run("diagnostics_ignore", s, actions::diagnostics_ignore(&self.app, a, self.source)).await
    }

    #[tool(description = "Zero a Zigbee server's node health counters (reboots, outbound and inbound route failures), as \
        Composer's Zigbee Health page does. One approval. Untested on a controller.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn reset_zigbee_counters(&self, Parameters(a): Parameters<ResetZigbeeCountersArgs>) -> Result<CallToolResult, McpError> {
        self.run("reset_zigbee_counters", String::new(), actions::reset_zigbee_counters(&self.app, a, self.source)).await
    }

    #[tool(description = "Semantic diff with counts by change type and possible matches across changed IDs. Use summary_only for a short investigation. Sources: `live`, `live:<director>` or `backup:<file>`.",
        annotations(read_only_hint = true))]
    async fn compare_projects(&self, Parameters(a): Parameters<CompareArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → {}", a.from, a.to);
        self.run("compare_projects", s, actions::compare(&self.app, a)).await
    }

    #[tool(description = "Call any read-only Director method (Get*/Is*) directly, for data the other tools don't cover.",
        annotations(read_only_hint = true))]
    async fn director_read(&self, Parameters(a): Parameters<ReadArgs>) -> Result<CallToolResult, McpError> {
        let s = a.method.clone();
        self.run("director_read", s, actions::director_read(&self.app, a)).await
    }

    #[tool(description = "Change the project. Give an ordered list of ops (add_device, add_room, add_location (site/building/floor), remove_item, rename_item, \
        move_item, add_connection, remove_connection, add_network_binding, remove_network_binding, set_property, run_action, add_code, remove_code, add_conditional, add_else, add_control, add_variable_command, move_code, set_code_enabled, edit_code, copy_code, add_condition_part, remove_condition_part, \
        add_schedule_entry, modify_schedule_entry, remove_schedule_entry, add_variable {name, type: boolean|color|device|float|number|string, value?} \
        (a project variable; its new id comes back in created_item_ids), remove_variable {id} (refused while programming uses it), and for other built-in agents (ids and current settings from agent_view): \
        add_lighting_scene, rename_lighting_scene, remove_lighting_scene, set_scene_light, remove_scene_light, add_announcement, modify_announcement, \
        remove_announcement, add_wake_sleep_room, modify_wake_sleep_room, remove_wake_sleep_room, add/modify/remove_push_notification, \
        add/modify/remove_email_template, add_timer {agent, timer: {name, interval_ms, repeating?}}, modify_timer {agent, id, timer} (the whole spec, from agent_view), \
        remove_timer {agent, id} (refused while programming uses it), set_scene_settings {agent, scene, settings: {toggle?, track, hold_rate_up_ms, hold_rate_down_ms, leds: {top_active, top_inactive, bottom_active, bottom_inactive, toggle_active, toggle_inactive} (rrggbb)}}, \
        set_scene_member_options {agent, scene, light, options: {flash, ignore_ramp, level_tracking (0 don't track, 1 is off, 2 is on, 3 on at track_level, 4 at the scene's final level), track_level 1-100, color_tracking (0 don't track, 1 a specific colour, 2 the scene's final colour), track_color? ({kelvin} or {hue, saturation}, for color_tracking 1)}} (set_scene_settings track: true = the scene is active when any light matches, false = when every light does), \
        add_macro {agent, name} (its steps are add_code on the Macros agent with event = the macro's id; EXECUTE_MACRO {id} runs it), remove_macro {agent, id} (takes its steps along; \
        the Macros agent has no rename: to rename, add a new macro, copy_code its steps over, point lines that run the old one at the new one, then remove the old one), \
        set_media_session_volume {agent, upper_volume}, add_room_group {agent (Media Sessions), name, rooms: [room ids]}, modify_room_group {agent, id, name, rooms} \
        (only rooms agent_view marks eligible: ones that play Control4 digital media; others are refused), remove_room_group {agent, id}, \
        Communication agent (verified on the Virtual Director): add_intercom_group {agent, name}, remove_intercom_group {agent, id}, rename_intercom_group {agent, id, name}, \
        set_intercom_group_members {agent, group (its name), devices: [intercom device ids from agent_view, in ring order]}, set_intercom_ring_type {agent, group, ring_type: RING_ALL | HUNT}, \
        set_intercom_timeout {agent, seconds 10-120, before?}; and, matching Composer but not yet tried on a controller: intercom_setting {agent, change: {setting: comm_server_mode, mode: disabled|client|server} | \
        {setting: comm_server_address, address} | {setting: add_comm_server_controller, controller: {name, address, extension, group}} | {setting: edit_comm_server_controller, original, controller} | \
        {setting: remove_comm_server_controller, name} | {setting: add/remove_comm_server_event, name} | {setting: edit_comm_server_event, original, name} | {setting: option, option: gateway_tls|gateway_srtp|strict_security|new_alt_camera_mode|snapshot_on_doorbell, on} | \
        {setting: refresh_gateway} | {setting: add_external_device, device: {caller_id, sip_aor, password, email?, door_station?, mobile_user?, exclude_from_nav?, alt_camera?, custom_button1?, custom_button2?}} | \
        {setting: edit_external_device, id, device} | {setting: remove_external_device, id}}, add_media_scene {agent, name}, modify_media_scene {agent, id, scene: {name, rooms: [{room, volume, selections_linked, volume_linked, mute_linked, room_off_linked, set_initial_volume}]}}, \
        remove_media_scene {agent, id}, set_media_scene_options {agent, id, options: {always_active, discrete_volume, initial_volume}}, \
        set_access {agent, user? (default primaryuser), change: {setting: active|hide_digits, on} | {setting: code, code} | {setting: lock_timeout, value} | {setting: feature, feature, mode: Unlocked|Locked|Hidden}}, \
        identity_user {agent (Identity), change: {action: add_user|set_password, username, password} | {action: remove_user|clear_preferences|clear_favorites, username}}, \
        set_touch_screen_ui {device (a navigator, uidevice.c4i), setting: {setting: default_user, username} | {setting: return_home_timeout, seconds} | {setting: screensaver_mode, mode} | {setting: screensaver_start_time, seconds}} \
        (passwords and codes are never shown back), add_agent {kind (agent_catalog lists them), name} (one of each per project), keypad_button {keypad (the keypad's proxy), change: {action: add, button (top slot, 0 = top), name, slots 1-3, led_behavior?, on_color?, off_color?} | \
        {action: set, button, name?, engraving?, led_behavior?, on_color?, off_color?} | {action: remove, button}} (Composer's keypad buttons; \
        led_behavior follow_connection | push_release | programmed; read them first with keypad_buttons; to re-lay out a keypad, remove its buttons and add the new ones \
        in one change; wire a new button's connection in a later change), remove_driver_file {filename} (deletes a .c4z no device uses from the controller; controller_drivers lists them), zigbee_control {iddevice (the controller's Zigbee server, = director_info device_id), action: {zigbee: permit_join, seconds (max 254; 0 closes; the user must press the device's own pairing buttons meanwhile)} | {zigbee: remove_node, address} | {zigbee: identify_access_point, address} | {zigbee: enable_zap, coordinator, idowner?} | {zigbee: disable_zap} (enable/disable a device as a Zigbee access point; for these, iddevice is the AP's OWN device id, NOT the Director; sends ENABLE_ZAP/DISABLE_ZAP, the Director dials the device's project Target IP)}), \
        media_channel {device (the tuner, from media_channels), change: {action: add, kind: audio|video, channel: {name, channel (the number, e.g. 101.1 or 7.1), genre?, description?}} | \
        {action: modify, id, kind, channel} | {action: remove, id, kind}} (a tuner's channel list; a name and number the tuner already has is refused; the new id comes back in notes), \
        and media_scan {action: {scan: set_schedule, schedule} | {scan: scan_now, schedule} | {scan: stop}} (schedule as media_scan_settings returns it; untested). \
        For add_code take the event id from the device's events and the command from the target's commands (both in get_item); \
        for \"When the variable … changes\", device is 100001 and event is the variable's id (get_variables). \
        Programming: lines go at `before` (a line id, 0 = the end) under `parent` (an If/While/Else id, 0 = top level). add_conditional adds an If (`loop`: true for a While) \
        testing a device conditional (`{type: device, target, name, logic, params}` from the target's `conditionals` in get_item) or a variable \
        (`{type: variable, variable: {device, id}, logic, value | other}` from get_variables); add_else puts an Else right after an If (parent = the If's parent, before = the line after it); \
        add_control adds `{type: delay, ms}`, stop, break or `{type: comment, text}`. A line or part added in a change can't be named by a later op in the same change \
        (Director picks its id): lines inside a new If go in a later change, once it has an id (created_item_ids or get_programming). \
        copy_code {device, event, parent, before, from_device, from_event, ids} copies lines (with what's nested under them and their AND/OR parts; an If brings its Else) from any event \
        to that place, in this or another device's event, in one change: copy and paste. \
        edit_code {device, event, id, line} changes a line in place, keeping its id: `line` is what it becomes, as an add op without device/event/parent/before \
        ({op: add_code, target, command, params, display} | {op: add_conditional, loop, condition} | {op: add_control, control} | {op: add_variable_command, variable, action}); \
        a line keeps its kind (an If stays an If, a command a command) and what's inside it, its Else, its AND/OR parts and whether it's enabled. \
        AND/OR: an If's `parts` (get_programming) go AND or OR, then a test, and so on, after its own test. add_condition_part {device, event, id (the If), before (an AND/OR part's id, 0 = the end), \
        operator: and | or, condition (as add_conditional's)} joins a test on; remove_condition_part {device, event, id} takes a test out with the AND/OR before it \
        (or an AND/OR with the test after it); edit_code with a part's id changes its test ({op: add_conditional, condition}) or flips it ({op: operator, operator: and | or}). \
        Parts go on an If, not a While; remove_code takes a line's parts out first. The user sees a \
        project diff and approves or declines; this call waits for that and returns what happened, including new item ids.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn propose_changes(&self, Parameters(a): Parameters<ProposeArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} change(s)", a.ops.len());
        self.run("propose_changes", s, actions::propose(&self.app, a, self.source)).await
    }

    #[tool(description = "Whether a driver file (e.g. roku.c4z) is on the controller, with its version and details.",
        annotations(read_only_hint = true))]
    async fn driver_status(&self, Parameters(a): Parameters<DriverArgs>) -> Result<CallToolResult, McpError> {
        let s = a.filename.clone();
        self.run("driver_status", s, actions::driver_status(&self.app, a)).await
    }

    #[tool(description = "Put a driver file on the controller so devices can use it. The file comes from \
        `path:<absolute path>`, `backup:<library file>`, `director:<another Director>`, `online` (Control4's \
        driver database, checksum verified, as Composer downloads a driver) or `registry:<id>` (the Open C4 \
        Drivers registry, checksum verified; id from search_drivers). Needs approval.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn install_driver(&self, Parameters(a): Parameters<InstallDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} from {}", a.filename, a.from);
        self.run("install_driver", s, actions::install_driver(&self.app, a, self.source)).await
    }

    #[tool(description = "Replace a driver that devices already use with a newer file, as Composer's Update Driver does. \
        The controller's Driver Update agent is asked first; if versions are equal or older nothing happens unless force=true. \
        The file comes from `path:<absolute path>`, `backup:<library file>`, `director:<another Director>`, \
        `online` (Control4's driver database, checksum verified) or `registry:<id>` (the Open C4 Drivers \
        registry, checksum verified). Needs approval \
        (a restore point is made). Returns the agent's evaluation and the installed version a few seconds later; with \
        wait_secs it waits through any Director restart until every device running the file (and `also` files) reports \
        the new version, and returns them.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn update_driver(&self, Parameters(a): Parameters<UpdateDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} from {}", a.filename, a.from);
        self.run("update_driver", s, actions::update_driver(&self.app, a, self.source)).await
    }

    #[tool(description = "Check every driver the project's devices run for a newer version in Control4's driver \
        database and the Open C4 Drivers registry. Lists each update with the current and newest version, the source, \
        the `from` to update it with, the devices using it and whether it can be updated in place (.c4z). Changes nothing.",
        annotations(read_only_hint = true))]
    async fn check_driver_updates(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("check_driver_updates", String::new(), actions::check_driver_updates(&self.app, a)).await
    }

    #[tool(description = "Update several drivers in one approval through the controller's Driver Update agent, as \
        update_driver does for one. `drivers` lists {filename, from} (from check_driver_updates); empty updates every \
        driver check_driver_updates finds that can be updated in place. Call it with preview=true first: that fetches \
        and checks each file and lists, per driver, the current and new version, the devices it moves and what is flagged \
        (`restart`: Director restarts; risky ones: `newer_os` needs a newer controller OS, `forced` isn't newer), and changes \
        nothing. Without preview it is one approval card for the whole batch (a restore point is made first); a file that \
        won't upload is left out and the rest carry on. Returns `report`: per driver updated, waiting (devices don't report \
        the new version yet), failed, skipped or not_sent, with why; wait_secs waits up to that long for devices to report. \
        Files the agent refuses, or that aren't newer (unless force), are in `skipped` and left alone.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn update_drivers(&self, Parameters(a): Parameters<actions::UpdateDriversArgs>) -> Result<CallToolResult, McpError> {
        let s = if a.drivers.is_empty() { "all".to_string() } else { a.drivers.iter().map(|d| d.filename.as_str()).collect::<Vec<_>>().join(", ") };
        self.run("update_drivers", s, actions::update_drivers(&self.app, a, self.source)).await
    }

    #[tool(description = "A keypad's buttons, top first, as Composer's Assembled Keypad shows them: each button's id \
        (its top slot), name, height in slots, LED behavior, colors and the BUTTON_LINK connection other drivers' \
        button links wire to. `keypad` is the keypad's proxy (get_item on the keypad → children). Change buttons \
        with propose_changes op keypad_button.", annotations(read_only_hint = true))]
    async fn keypad_buttons(&self, Parameters(a): Parameters<actions::KeypadButtonsArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.keypad);
        self.run("keypad_buttons", s, actions::keypad_buttons(&self.app, a)).await
    }

    #[tool(description = "What a driver printed (the Lua output Composer shows) for a device id: lines buffered since \
        openComposer connected (up to 500 per device). Answers at once; pass `seconds` (max 60) to also wait for new \
        lines, which come back with new=true. Optional `contains` filter (any case); pass `after` = an earlier \
        answer's `last_seq` to get only what came since. Most drivers only print with their Debug Mode property on.",
        annotations(read_only_hint = true))]
    async fn lua_output(&self, Parameters(a): Parameters<LuaOutputArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.iddevice);
        self.run("lua_output", s, actions::lua_output(&self.app, a)).await
    }

    #[tool(description = "Re-read the project from Director now. openComposer doesn't re-read it after Lua run with \
        send_command LUA_COMMANDS; call this when that Lua may have changed the project (C4:Set… calls and the like) \
        before reading items, properties or programming again.", annotations(read_only_hint = true))]
    async fn refresh_project(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        let s = a.director.clone().unwrap_or_default();
        self.run("refresh_project", s, actions::refresh_project(&self.app, a)).await
    }

    #[tool(description = "An installed driver's own documentation, read from its file (the controller's copy, else \
        the driver library): `documentation` {path, format html | markdown | text | pdf, content (empty for a PDF)} as the driver wrote it \
        (RTF comes back as simple HTML), or null with a `hint` when it has none. A proxy reads its device's driver. \
        For a driver from Open C4 Drivers, `registry` has its GitHub repo_url, issues_url and releases_url.",
        annotations(read_only_hint = true))]
    async fn driver_docs(&self, Parameters(mut a): Parameters<DriverDocsArgs>) -> Result<CallToolResult, McpError> {
        a.images = false; // data URLs are for the app's Documentation tab, not a model's context
        let s = format!("#{}", a.device);
        self.run("driver_docs", s, actions::driver_docs(&self.app, a)).await
    }

    #[tool(description = "Variable changes in the order Director reported them, for devices you name (device, \
        proxy or room ids; empty = every device, without names): what is buffered since openComposer connected (up \
        to 500 per device) plus what arrives within `seconds` (max 60), marked new=true. To see what a command \
        changed, read once for `last_seq`, send the command, then read with `after` set to it. Optional `variable` \
        filters by name (any case). For current values use get_variables.", annotations(read_only_hint = true))]
    async fn watch_variables(&self, Parameters(a): Parameters<WatchVariablesArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?}", a.devices);
        self.run("watch_variables", s, actions::watch_variables(&self.app, a)).await
    }

    #[tool(description = "Listen to the house for `seconds` (default 10, max 60) and return what Director pushed: variable \
        changes, driver output, driver and proxy data, and devices going online or offline, each with its device, room, a \
        one-line `summary` and the programmed events it may set off or that use the variable. Director doesn't report \
        programming events firing, so press a button or run a scene during the capture to see what it changes; a driver \
        with driver_event_tap on also shows each event it fires (`fired`). Filters: `devices` (a device matches its \
        proxies, a room everything in it), `rooms`, `types` (event, variable, output, data, network, other), `contains`. Stops at `max` matches (default 200, max 1000); pass `after` = an earlier \
        answer's `last_seq` to include what came since then.", annotations(read_only_hint = true))]
    async fn capture_events(&self, Parameters(a): Parameters<opencomposer_core::event_feed::CaptureEventsArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{}s", a.seconds.unwrap_or(10).min(60));
        self.run("capture_events", s, opencomposer_core::event_feed::capture_events(&self.app, a)).await
    }

    #[tool(description = "Driver files installed on the controller (manufacturer, model, version, SDDP search types).",
        annotations(read_only_hint = true))]
    async fn controller_drivers(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("controller_drivers", String::new(), actions::controller_drivers(&self.app, a)).await
    }

    #[tool(description = "Download a controller snapshot: a zip of its logs (director.log, driver_debug.log, broker.log and their \
        rotated copies), the file Composer's Tools > Device Logs > Download saves. Logs in RAM are lost on a reboot, so take it first. \
        The controller builds it on request (about 15-20 s). With `device` (from log_sources), another device's logs instead (a \
        touch screen, a secondary controller): the controller fetches them from that device and passes them on (untested on a \
        touch screen). Saved under logs/ in openComposer's data folder; returns the path.",
        annotations(read_only_hint = true))]
    async fn download_logs(&self, Parameters(mut a): Parameters<DownloadLogsArgs>) -> Result<CallToolResult, McpError> {
        a.path = None; // MCP clients get logs/ in the data folder; only the app's Save dialog picks a path.
        self.run("download_logs", String::new(), actions::download_logs(&self.app, a)).await
    }

    #[tool(description = "The system's controllers and touch screens with their OS versions and update state, the \
        controller OS releases Control4's update catalogs offer, and which devices each would update. Read-only.",
        annotations(read_only_hint = true))]
    async fn os_updates(&self, Parameters(a): Parameters<OsUpdatesArgs>) -> Result<CallToolResult, McpError> {
        let s = a.release.clone().unwrap_or_default();
        self.run("os_updates", s, actions::os_updates(&self.app, a)).await
    }

    #[tool(description = "Where an OS update stands: every device the controller's Update Manager agent updates \
        (controllers, touch screens, remotes) by name, kind, model, version, online, state (Idle, Downloading, Updating, \
        Failed, Complete, Rebooting…) and percent done, plus the agent's state (idle, updating, pending), packages \
        fetched and installed, and its messages. Touch screen and remote firmware comes with the system update \
        (start_os_update); there's no separate install. `ask` false only reads what the agent pushed since (for \
        following an update). Read-only. Checked on a 3.3.3 controller while idle; progress during an update is untested.",
        annotations(read_only_hint = true))]
    async fn os_update_status(&self, Parameters(a): Parameters<opencomposer_core::os_update::OsUpdateStatusArgs>) -> Result<CallToolResult, McpError> {
        self.run("os_update_status", String::new(), opencomposer_core::os_update::os_update_status(&self.app, a)).await
    }

    #[tool(description = "The devices download_logs can fetch logs from: the controller, and every controller and touch \
        screen identified in the project, with its address, system-manager id and whether it's online.",
        annotations(read_only_hint = true))]
    async fn log_sources(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("log_sources", String::new(), actions::device_log_sources(&self.app, a)).await
    }

    #[tool(description = "Before start_os_update: ask the controller's Update Manager agent whether the system can move to \
        `release` (from os_updates' `available`), as Composer does. Returns can_update, each check it ran, and the drivers \
        the release doesn't allow, with their devices. Changes nothing. Untested: no controller has answered it yet, so \
        `answered: false` can mean the controller doesn't know the question.", annotations(read_only_hint = true))]
    async fn os_update_check(&self, Parameters(a): Parameters<OsUpdateCheckArgs>) -> Result<CallToolResult, McpError> {
        let s = a.release.clone();
        self.run("os_update_check", s, actions::os_update_check(&self.app, a)).await
    }

    #[tool(description = "Cancel an OS update that is waiting to start (Composer's Update Manager Cancel). Needs \
        approval. Untested on a controller.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn cancel_os_update(&self, Parameters(a): Parameters<CancelOsUpdateArgs>) -> Result<CallToolResult, McpError> {
        self.run("cancel_os_update", String::new(), actions::cancel_os_update(&self.app, a, self.source)).await
    }

    #[tool(description = "A tuner's channel list (AM/FM radio, cable, satellite or UHF/VHF TV), as Composer's Media > \
        Channels shows it: each channel's id, number (`channel`), name, genre, description and kind (audio = stations, \
        video = TV channels), from Director's media database. `device` is the tuner, or a device whose only proxy is one; \
        get_item says `channels` for items that keep a list. Change it with propose_changes op media_channel.",
        annotations(read_only_hint = true))]
    async fn media_channels(&self, Parameters(a): Parameters<MediaChannelsArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.device);
        self.run("media_channels", s, actions::media_channels(&self.app, a)).await
    }

    #[tool(description = "The controller's digital-media scan settings (Composer's Media > Scanning): when it scans, \
        which storage devices, file extensions and options, plus the storage devices it could scan. Change them, scan now \
        or stop with propose_changes op media_scan. Untested on a controller (a Virtual Director doesn't serve it).",
        annotations(read_only_hint = true))]
    async fn media_scan_settings(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("media_scan_settings", String::new(), actions::media_scan_settings(&self.app, a)).await
    }

    #[tool(description = "Install a controller OS release from os_updates' `available` on every device not already on \
        it, as Composer's Update Manager does. Needs approval; the devices download it, update and restart, and \
        can't be taken back to the old version from here. Returns once the agent accepts or refuses it.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn start_os_update(&self, Parameters(a): Parameters<StartOsUpdateArgs>) -> Result<CallToolResult, McpError> {
        let s = a.release.clone();
        self.run("start_os_update", s, actions::start_os_update(&self.app, a, self.source)).await
    }

    #[tool(description = "The controller's log levels, as Composer's controller Logging tab shows them: every logger \
        (name, type, level, set or defaulted, destination), or one `logger`'s rows. With `level`, sets that logger \
        (needs approval; takes effect at once, changes no project data). `director` is Director's log; \
        `driver_debug_nl` is drivers' debug output. Trace makes Director's log roll over within minutes.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn log_level(&self, Parameters(a): Parameters<LogLevelArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} {}", a.logger.clone().unwrap_or_default(), a.level.clone().unwrap_or_default()).trim().to_string();
        self.run("log_level", s, actions::log_level(&self.app, a, self.source)).await
    }

    #[tool(description = "openComposer's own relay (an OpenVPN server the dealer runs, not Control4's remote access): \
        where controllers dial it, which Directors are enrolled, whether each is connected, and its tunnel address, \
        which is what to connect to. Reads the relay folder only.", annotations(read_only_hint = true))]
    async fn relay_status(&self) -> Result<CallToolResult, McpError> {
        let app = self.app.clone();
        self.run("relay_status", String::new(), async move { actions::relay_status(&app) }).await
    }

    #[tool(description = "Enrol a controller in openComposer's relay (needs approval): installs a separate OpenVPN \
        client on it, over openComposer's SSH key from Set up access, that keeps a tunnel open to the dealer's relay, so \
        the controller is reachable from the relay's side with no port forward. Leaves Control4's remote access alone. \
        Run it while the controller is reachable (on its LAN or another path); then relay_status gives its address.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn relay_enrol(&self, Parameters(a): Parameters<RelayDirectorArgs>) -> Result<CallToolResult, McpError> {
        let s = a.director.clone().unwrap_or_default();
        self.run("relay_enrol", s, actions::relay_enrol(&self.app, a, self.source)).await
    }

    #[tool(description = "Take a controller out of openComposer's relay (needs approval): removes its OpenVPN client \
        and has the relay refuse its certificate.", annotations(read_only_hint = false, destructive_hint = true))]
    async fn relay_unenrol(&self, Parameters(a): Parameters<RelayDirectorArgs>) -> Result<CallToolResult, McpError> {
        let s = a.director.clone().unwrap_or_default();
        self.run("relay_unenrol", s, actions::relay_unenrol(&self.app, a, self.source)).await
    }

    #[tool(description = "Read controller details. Use `maintenance` for secondary reboot operations to pass to propose_changes individually or together, and `recovery` for reboot progress during disconnect. Other parts: `overview` (default: model, \
        OS version, clock, load, memory, disks, services and the busiest processes), `live` (load, memory, every \
        process with its memory and CPU), `about`, `services` (boot state, possible symptom and restart impact for each installed service), \
        `system` (disks, interfaces, sockets, process details, installed packages, kernel log), `timezones`, or \
        `logs` (loggers and log files). Use `driver_memory` for driver growth trends from a log snapshot (can take a minute), with memory \
        totals, shares and 14-day history per category and per room (`group`: `category` or `room` for one). Reads only.",
        annotations(read_only_hint = true))]
    async fn controller_system(&self, Parameters(a): Parameters<opencomposer_core::system::SystemArgs>) -> Result<CallToolResult, McpError> {
        let s = a.part.clone().unwrap_or_default();
        self.run("controller_system", s, opencomposer_core::system::controller_system(&self.app, a)).await
    }

    #[tool(description = "Ask the controller's system manager to start, stop, restart, pause or continue a service, \
        set the clock from its time server, change the time zone, or restart the controller. Needs approval; \
        changes no project data and can't be undone from here. A stopped service stays stopped, boot included, \
        until started. Stopping director stops the project; restarting mosquitto can leave Zigbee off until the \
        controller restarts; pausing freezes a service in place. A controller restart takes it away for a few minutes.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn controller_action(&self, Parameters(a): Parameters<opencomposer_core::system::ControllerActionArgs>) -> Result<CallToolResult, McpError> {
        let s = a.change.describe();
        self.run("controller_action", s, opencomposer_core::system::controller_action(&self.app, a, self.source)).await
    }

    #[tool(description = "Whether the controller itself can reach a host (and TCP port), in its own words. With no \
        host it checks its own default targets. Changes nothing.",
        annotations(read_only_hint = true))]
    async fn controller_net_test(&self, Parameters(a): Parameters<opencomposer_core::system::NetTestArgs>) -> Result<CallToolResult, McpError> {
        let s = a.host.clone().unwrap_or_default();
        self.run("controller_net_test", s, opencomposer_core::system::controller_net_test(&self.app, a)).await
    }

    #[tool(description = "Run a shell command on the controller as root (its BusyBox `sh`), over openComposer's own SSH key \
        from the takeover, and get stdout, stderr and the exit code. `cwd` runs it in a folder; `timeout_seconds` \
        (default 30) and `max_bytes` (default 64 KB per stream) bound it; `session` runs it in a session from \
        controller_shell_session so `cd` and variables carry over. Plainly read-only commands (ls, cat, head, tail, \
        grep, ps, df, free, uptime, uname, find without -delete/-exec, du, ip/ifconfig listing…, no redirection or \
        `;`) run at once; anything else needs approval on an Approve Director, with the whole command on the card. \
        Commands naming the flash, eMMC or bootloader devices are refused. Prefer the dedicated tools when one fits: \
        controller_system for processes, services and disks, log_level for logging, the file tools for files (their \
        changes can be undone; a shell command can't). Needs the controller taken over from this computer.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn controller_shell(&self, Parameters(a): Parameters<opencomposer_core::shell::ShellArgs>) -> Result<CallToolResult, McpError> {
        // Logged by the action itself, with the exit code.
        result(opencomposer_core::shell::controller_shell(&self.app, a, self.source).await)
    }

    #[tool(description = "Open, close or list persistent shell sessions for controller_shell (`action`: open, close or \
        list). A session keeps one `sh` running, so `cd`, variables and functions carry over between commands. No \
        terminal: full-screen programs don't work. Closed after 15 minutes unused; at most 4 at once.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn controller_shell_session(&self, Parameters(a): Parameters<opencomposer_core::shell::SessionArgs>) -> Result<CallToolResult, McpError> {
        result(opencomposer_core::shell::controller_shell_session(&self.app, a, self.source).await)
    }

    #[tool(description = "List a folder on the controller (default `/`): names, kinds (file, folder, link), sizes, \
        modes, owners and link targets, over openComposer's SSH key. Reads only.",
        annotations(read_only_hint = true))]
    async fn list_controller_files(&self, Parameters(a): Parameters<opencomposer_core::files::ListFilesArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone().unwrap_or_else(|| "/".into());
        self.run("list_controller_files", s, opencomposer_core::files::list_controller_files(&self.app, a)).await
    }

    #[tool(description = "Read a text file on the controller, up to `max_bytes` (default 64 KB, at most 1 MB). Binary \
        files come back as their size only; download them instead. Reads only.",
        annotations(read_only_hint = true))]
    async fn read_controller_file(&self, Parameters(a): Parameters<opencomposer_core::files::ReadFileArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone();
        self.run("read_controller_file", s, opencomposer_core::files::read_controller_file(&self.app, a)).await
    }

    #[tool(description = "Save a file from the controller on this computer at `to` (a file path, or a folder to save it \
        in). A folder comes as a .tar.gz. Changes nothing on the controller.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn download_controller_file(&self, Parameters(a): Parameters<opencomposer_core::files::DownloadFileArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → {}", a.path, a.to);
        self.run("download_controller_file", s, opencomposer_core::files::download_controller_file(&self.app, a)).await
    }

    #[tool(description = "Change a file on the controller (needs approval like any change): `write` text to a file (new \
        or replacing), `upload` a file from this computer into a folder, `delete` a file or folder, `rename` (or \
        move), or `new_folder`. openComposer keeps a copy of whatever is replaced or deleted, so undo_change puts it \
        back. /dev, /proc, /sys, /boot, the SSH keys and top-level system folders are refused.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn change_controller_file(&self, Parameters(a): Parameters<opencomposer_core::files::ChangeFileArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?}", a.change).chars().take(160).collect();
        self.run("change_controller_file", s, opencomposer_core::files::change_controller_file(&self.app, a, self.source)).await
    }

    #[tool(description = "What the controller's MQTT broker has carried: each topic with its message count, when it \
        was last seen and its latest payloads (JSON pretty-printed, capped at payload_cap characters). Reads the MQTT \
        page's live watch when one runs (`seconds` then limits it to topics seen in that window); otherwise listens \
        on # for `seconds` (default 5). Reads only: it never publishes.", annotations(read_only_hint = true))]
    async fn mqtt_snapshot(&self, Parameters(a): Parameters<opencomposer_core::mqtt::SnapshotArgs>) -> Result<CallToolResult, McpError> {
        let s = a.filter.clone().unwrap_or_default();
        self.run("mqtt_snapshot", s, opencomposer_core::mqtt::snapshot(&self.app, a)).await
    }

    #[tool(description = "Subscribe to an MQTT topic filter on the controller's broker (`#` everything, `+` one \
        level) and wait up to `seconds` (default 10, at most 60) for messages; returns every topic that carried one \
        (retained messages arrive at once) with its latest payloads. Reads only.", annotations(read_only_hint = true))]
    async fn mqtt_subscribe(&self, Parameters(a): Parameters<opencomposer_core::mqtt::SubscribeArgs>) -> Result<CallToolResult, McpError> {
        let s = a.filter.clone().unwrap_or_else(|| "#".into());
        self.run("mqtt_subscribe", s, opencomposer_core::mqtt::subscribe(&self.app, a)).await
    }

    #[tool(description = "Publish one message on the controller's MQTT broker (needs approval; the card shows the \
        topic, the message and whether it is retained). A sent message can't be taken back, so there is no undo; a \
        retained one stays on the broker until replaced. Look with mqtt_snapshot first.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn mqtt_publish(&self, Parameters(a): Parameters<opencomposer_core::mqtt::PublishArgs>) -> Result<CallToolResult, McpError> {
        let s = a.topic.clone();
        self.run("mqtt_publish", s, opencomposer_core::mqtt::publish(&self.app, a, self.source)).await
    }

    #[tool(description = "Scan this computer's local network beyond SDDP: a gentle TCP connect probe of a few ports \
        on private subnets (default this computer's own; at most a /22 each), the neighbour (ARP) table and an \
        mDNS/Bonjour browse. Each host comes with its IP, MAC and vendor when known, hostname, open ports, mDNS \
        services, SDDP answer, a likely kind (Control4 controller, Sonos speaker, Apple TV…), a control4 flag, and \
        the project devices identified at that address. Options: subnets, ports, rate, mdns, sddp. Discovery only: \
        no logins, nothing sent past a connect. Takes 10-40 s.", annotations(read_only_hint = true))]
    async fn network_scan(&self, Parameters(a): Parameters<opencomposer_core::netscan::ScanArgs>) -> Result<CallToolResult, McpError> {
        let s = a.subnets.join(", ");
        self.run("network_scan", s, opencomposer_core::netscan::scan(&self.app, a)).await
    }

    #[tool(description = "Measure how well this computer reaches the controller and the internet. target \
        `controller`: latency from timed TCP connects to Director's port, and download/upload throughput over \
        openComposer's SSH login (read-only commands: `head -c` from /dev/zero, `wc -c`; nothing installed or \
        written), latency only without that login. target `internet`: HTTP latency, download and upload against \
        the public endpoint chosen in Settings (no account). Default both. Results (ms, Mbit/s) are kept in a \
        short history per site and returned with it. Takes 20-40 s.", annotations(read_only_hint = true))]
    async fn speed_test(&self, Parameters(a): Parameters<opencomposer_core::speedtest::SpeedTestArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?}", a.target).to_lowercase();
        self.run("speed_test", s, opencomposer_core::speedtest::speed_test(&self.app, a)).await
    }

    #[tool(description = "Nearby Wi-Fi as this computer hears it (macOS system_profiler, Windows netsh, Linux nmcli \
        or iw; no admin rights), each network's band, channel, width and signal in dBm (estimated from a percentage on \
        Windows and nmcli), against the Zigbee channel of every mesh Director runs. findings says, one sentence each, \
        where a 2.4 GHz Wi-Fi channel overlaps a Zigbee channel, or sits strongly next to one; clear_zigbee_channels \
        lists the Zigbee channels none of it reaches. Hears what this computer hears, not the controller. Read-only.",
        annotations(read_only_hint = true))]
    async fn wifi_channels(&self, Parameters(a): Parameters<opencomposer_core::wifi::WifiArgs>) -> Result<CallToolResult, McpError> {
        self.run("wifi_channels", String::new(), opencomposer_core::wifi::wifi_channels(&self.app, a)).await
    }

    #[tool(description = "Health checks for the controller and openComposer, each pass, warn, fail or skip with a \
        plain explanation and a fix where there is one: reach, director_version, certificates (client certificate \
        and takeover CA expiry), clock (drift against this computer), storage, memory, driver_updates, devices \
        (offline or not identified), zigbee, backups (older than backup_days), approvals (pending), mcp (port), \
        app_version (against the latest release). Runs all, or the ones named in `checks`. Reads only.",
        annotations(read_only_hint = true))]
    async fn doctor(&self, Parameters(a): Parameters<opencomposer_core::doctor::DoctorArgs>) -> Result<CallToolResult, McpError> {
        let s = a.checks.join(", ");
        self.run("doctor", s, opencomposer_core::doctor::doctor(&self.app, a)).await
    }

    #[tool(description = "Run the doctor's checks (all, or the named ones) and save the report as Markdown or JSON \
        at `path` on this computer. Reads the controller only; writes just that file.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn doctor_export(&self, Parameters(a): Parameters<opencomposer_core::doctor::ExportArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone();
        self.run("doctor_export", s, opencomposer_core::doctor::export(&self.app, a)).await
    }

    #[tool(description = "Driver files in openComposer's library (imported, from backups, or Composer's folders on this PC).",
        annotations(read_only_hint = true))]
    async fn library_drivers(&self) -> Result<CallToolResult, McpError> {
        self.run("library_drivers", String::new(), async { Ok(actions::library_drivers(&self.app)) }).await
    }

    #[tool(description = "Copy a .c4z/.c4i from this computer into openComposer's driver library.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn import_driver(&self, Parameters(a): Parameters<ImportDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone();
        self.run("import_driver", s, async { actions::import_driver(&self.app, a) }).await
    }

    #[tool(description = "Browse Control4's driver database and the Open C4 Drivers registry by manufacturer, category \
        and model (and free text), a page at a time (`page` from 0, `rows` per source). Each result says whether the \
        driver library already has it (`in_library`, `library_version`) and, for Control4's, whether that copy is \
        `current`. facets=true also lists the manufacturers and categories to filter by, with counts per source; the two \
        sources' category names match each other (Audio/Video = av). Read-only.",
        annotations(read_only_hint = true))]
    async fn browse_drivers(&self, Parameters(a): Parameters<opencomposer_core::driver_library::BrowseArgs>) -> Result<CallToolResult, McpError> {
        let s = [a.manufacturer.as_str(), a.category.as_str(), a.model.as_str(), a.text.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", ");
        self.run("browse_drivers", s, opencomposer_core::driver_library::browse(&self.app, a)).await
    }

    #[tool(description = "Download drivers into openComposer's driver library on this computer: the browse_drivers results \
        named in `drivers` ({source, filename, id, version, md5} as the results give them), or with all=true every result \
        of the filter (manufacturer, category, model, text, source; at most 5000 a run). Runs in the background, two \
        downloads at a time per source, paced, and backing off when a source is busy. Files the library already has at \
        the listed version are skipped, and each file is checked against its source's checksum. Writes nothing to a \
        controller. Follow it with driver_downloads.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn download_drivers(&self, Parameters(a): Parameters<opencomposer_core::driver_library::DownloadArgs>) -> Result<CallToolResult, McpError> {
        let s = if a.all { format!("all of {} {} {}", a.manufacturer, a.category, a.model).trim().to_string() } else { format!("{} driver(s)", a.drivers.len()) };
        self.run("download_drivers", s, opencomposer_core::driver_library::download(&self.app, a)).await
    }

    #[tool(description = "The driver library download's progress: counts (done, skipped, pending, failed) and what failed \
        with why. action=cancel stops after the downloads in flight; action=resume runs what is pending or failed again \
        (after a cancel, a dropped network or a restart). items=true lists every driver in the job.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn driver_downloads(&self, Parameters(a): Parameters<opencomposer_core::driver_library::StatusArgs>) -> Result<CallToolResult, McpError> {
        let s = a.action.clone().unwrap_or_default();
        self.run("driver_downloads", s, opencomposer_core::driver_library::status(&self.app, a)).await
    }

    #[tool(description = "Add a device to a room from a driver file, installing the file first when the controller \
        doesn't have it (from the library, another Director or Control4's driver database, checksum verified, as \
        Composer does; or from `from`, e.g. a search result's `install_from` such as `registry:<id>`) and optionally \
        identifying it on the network, in one approval. Use this rather than propose_changes when adding drivers.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn add_driver(&self, Parameters(a): Parameters<AddDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → #{}", a.filename, a.room);
        self.run("add_driver", s, actions::add_driver(&self.app, a, self.source)).await
    }

    #[tool(description = "What the openComposer window is showing right now: view, selected item (id, name, path), \
        inspector tab. Use it to resolve \"this\", \"here\", \"the selected device\".", annotations(read_only_hint = true))]
    async fn ui_context(&self) -> Result<CallToolResult, McpError> {
        self.run("ui_context", String::new(), async { Ok(actions::ui_context(&self.app)) }).await
    }

    #[tool(description = "Steer the openComposer window: switch view, select an item in the project tree, pick the \
        inspector tab, or open the approvals drawer. Use it to show the user what you're talking about.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn ui_show(&self, Parameters(a): Parameters<UiShowArgs>) -> Result<CallToolResult, McpError> {
        self.run("ui_show", format!("{:?} {:?} {:?}", a.view, a.item, a.tab), async { actions::ui_show(&self.app, a) }).await
    }

    #[tool(description = "What Composer's own editor shows for a built-in agent: Scheduler events \
        (time, repeat, next run, the programming under each), Advanced Lighting scenes with their lights' steps, \
        announcements, Wake/Sleep room defaults, push/email notifications, timers (interval, whether each runs, the programming under its events), \
        macros (each with its steps: the programming under event = macro id), Media Sessions (volume threshold, room groups), Media Scenes, Access (the code is never shown), \
        Communication (intercom groups and devices, SIP passwords masked) \
        and Identity users, plus the choices an editor offers \
        (lights, rooms, screens, media sources, snapshot providers). Entries carry a `spec` (scenes: `settings`, members: `options`) to start a change from. \
        Change them with propose_changes: *_schedule_entry, *_lighting_scene, set/remove_scene_light, set_scene_settings, set_scene_member_options, *_announcement, \
        *_wake_sleep_room, *_push_notification, *_email_template, *_timer, add/remove_macro, set_media_session_volume, *_room_group, add/remove_intercom_group.",
        annotations(read_only_hint = true))]
    async fn agent_view(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        self.run("agent_view", format!("#{}", a.id), actions::agent_view(&self.app, a)).await
    }

    #[tool(description = "Control4's built-in agents openComposer knows (kind, title, driver file) and the item id \
        of each the project has (null when missing). Add a missing one with propose_changes add_agent {kind, name}.",
        annotations(read_only_hint = true))]
    async fn agent_catalog(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("agent_catalog", String::new(), actions::agent_catalog(&self.app, a)).await
    }

    #[tool(description = "A device's variables right now (power, level, input…): its live state.",
        annotations(read_only_hint = true))]
    async fn device_state(&self, Parameters(a): Parameters<StateArgs>) -> Result<CallToolResult, McpError> {
        self.run("device_state", format!("#{}", a.device), actions::device_state(&self.app, a)).await
    }

    #[tool(description = "Drive a driver's own UI page (its setup or web tab) the way the page does: send the \
        command the page sends, then return what the driver pushed back to its UI (replies and progress, JSON \
        params parsed) once `reply` arrives or the wait ends. For a page that sends base64 JSON, give the request \
        as `data` and read the matching answer from `reply`. Like send_command it runs at once, so send only what \
        the user asked for; a read-only Director refuses it.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn ui_request(&self, Parameters(a): Parameters<actions::UiRequestArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → #{}", a.command, a.device);
        self.run("ui_request", s, actions::ui_request(&self.app, a)).await
    }

    #[tool(description = "Every device running the given driver files (all .c4z devices when empty): name, room, \
        driver file, the version Director reports, and the property values you name (e.g. Driver Status). Reads \
        the project fresh, so it shows an update's result.",
        annotations(read_only_hint = true))]
    async fn driver_instances(&self, Parameters(a): Parameters<actions::InstancesArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} file(s)", a.filenames.len());
        self.run("driver_instances", s, actions::driver_instances(&self.app, a)).await
    }

    #[tool(description = "A printable report of the project, as Composer Pro's Reports: kind = connections (every \
        device's inputs and outputs and what each is wired to, by room, plus network addresses), programming (every \
        programmed event with its script), lighting (loads, keypad buttons with names and LED colours, the keycap \
        engraving list, scenes) or system (controllers, OS version, devices and drivers with versions, Zigbee, agents). \
        format = markdown (default) or csv (every table, or one by `table` id, e.g. engraving for a keycap order). \
        Reads only.", annotations(read_only_hint = true))]
    async fn project_report(&self, Parameters(a): Parameters<opencomposer_core::reports::ReportArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{:?} {:?}", a.kind, a.format);
        self.run("project_report", s, opencomposer_core::reports::project_report(&self.app, a)).await
    }

    #[tool(description = "Set a driver property to a secret (a token, a password) read from a private file \
        (absolute path, mode 0600, optionally one JSON string field), so the value is never typed into a call or \
        shown in a reply. Approved like set_property.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn set_property_from_file(&self, Parameters(a): Parameters<actions::PropertyFromFileArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} on #{}", a.name, a.device);
        self.run("set_property_from_file", s, actions::set_property_from_file(&self.app, a, self.source)).await
    }

    #[tool(description = "Read a device/room/proxy with a GET_*/IS_* command and get its reply. This is how Composer \
        browses a room's audio media (GET_AUDIO_MEDIA, to find and play a station into a room) or reads live \
        settings (GET_VOLUME_LEVEL, IS_MUTED). Read-only, no approval. Non-read commands go through send_command.",
        annotations(read_only_hint = true))]
    async fn device_read(&self, Parameters(a): Parameters<DeviceReadArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → #{}", a.command, a.device);
        // A camera proxy's GET_PROPERTIES carries its password; keep it from the assistant.
        let f = async move { actions::device_read(&self.app, a).await.map(|mut v| { opencomposer_core::cameras::hide_passwords(&mut v); v }) };
        self.run("device_read", s, f).await
    }

    #[tool(description = "A camera's settings as Composer's Camera Properties shows them: address, HTTP/HTTPS/RTSP ports, \
        snapshot refresh rate, publicly accessible, HTTPS, authentication (type, username, whether a password is set) and \
        aspect ratio, plus what its driver says it has (streams in `modes`, pan/tilt/zoom). `id` is the camera device or \
        its camera proxy. The password itself is never returned.",
        annotations(read_only_hint = true))]
    async fn camera(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("camera #{}", a.id);
        let f = async move { opencomposer_core::cameras::camera(&self.app, a).await.map(|mut v| { opencomposer_core::cameras::hide_passwords(&mut v); v }) };
        self.run("camera", s, f).await
    }

    #[tool(description = "Set legacy switch or dimmer paddle LEDs in one approval. Read light_leds on the physical device with get_item first. \
        Give the device or light proxy id and only the colors to change (six RGB hex digits). Set attached only when explicitly requested. \
        This does not operate the load. Recheck the device colors with get_item after applying. Attachment has no color-variable readback.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_light_leds(&self, Parameters(a): Parameters<opencomposer_core::light_leds::LightLedArgs>) -> Result<CallToolResult, McpError> {
        self.run("set_light_leds", format!("#{}", a.id), opencomposer_core::light_leds::set_light_leds(&self.app, a, self.source)).await
    }

    #[tool(description = "Set a button's LED on one of Control4's older keypads (control4_keypad_kpz-…), as Composer's LED \
        properties do: on_color, off_color (six RGB hex digits) and follow_bound_color, in one approval. Read keypad_leds with \
        get_item first, for each button's `button` and its settings, and again after applying. With follow_bound_color on, the \
        device the button is linked to replaces the colors. This does not turn the LED on or off or press the button. For a \
        keypad with a keypad_proxy use keypad_buttons.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_keypad_leds(&self, Parameters(a): Parameters<opencomposer_core::keypad_leds::KeypadLedArgs>) -> Result<CallToolResult, McpError> {
        self.run("set_keypad_leds", format!("#{}", a.id), opencomposer_core::keypad_leds::set_keypad_leds(&self.app, a, self.source)).await
    }

    #[tool(description = "Change a camera's settings, as Composer's Camera Properties does: address, http_port, \
        https_port, rtsp_port (only for a camera with H.264), snapshot_refresh_rate (seconds), publicly_accessible, \
        use_https, authentication_required (True/False), authentication_type (BASIC or DIGEST), username, password, \
        aspect_ratio (one of the camera's, e.g. 16x9). `id` is the camera device or its camera proxy; all the changes \
        go in one approval. Settings already at the value are skipped. Undo puts old values back, except the password.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_camera(&self, Parameters(a): Parameters<opencomposer_core::cameras::SetCameraArgs>) -> Result<CallToolResult, McpError> {
        let names: Vec<&str> = a.changes.iter().map(|c| c.setting.label()).collect();
        let s = format!("{} on camera #{}", names.join(", "), a.id);
        self.run("set_camera", s, opencomposer_core::cameras::set_camera(&self.app, a, self.source)).await
    }

    #[tool(description = "A camera stream's URL as Composer's Camera Test makes it: `snapshot` (a JPEG), `mjpeg` or \
        `video` (H.264, when the camera's modes include it), at a size and frame rate. The camera's driver answers with \
        the path; the address and port come from its settings. Logins in the URL are masked.",
        annotations(read_only_hint = true))]
    async fn camera_url(&self, Parameters(a): Parameters<opencomposer_core::cameras::CameraStreamArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} for camera #{}", a.stream, a.id);
        let f = async move { opencomposer_core::cameras::camera_url(&self.app, a).await.map(opencomposer_core::cameras::for_assistant) };
        self.run("camera_url", s, f).await
    }

    #[tool(description = "A camera's current snapshot, as an image: what its snapshot URL serves right now, fetched \
        from this computer with the camera's login (the one saved in openComposer, else the one in its settings). Use it \
        to see what a camera shows or whether it works. `id` is the camera device or its camera proxy. Read-only.",
        annotations(read_only_hint = true))]
    async fn camera_snapshot(&self, Parameters(a): Parameters<opencomposer_core::cameras::CameraSnapshotArgs>) -> Result<CallToolResult, McpError> {
        let summary = format!("snapshot of camera #{}", a.id);
        let t = Instant::now();
        let r = opencomposer_core::cameras::snapshot_image(&self.app, a).await;
        let detail = match &r {
            Ok(_) => summary,
            Err(e) => format!("{summary}: {e}"),
        };
        self.app.log(self.source, "camera_snapshot", detail, r.is_ok(), t.elapsed().as_millis() as u64);
        Ok(match r {
            Ok((img, info)) => {
                use base64::Engine as _;
                let data = base64::engine::general_purpose::STANDARD.encode(&img.bytes);
                CallToolResult::success(vec![ContentBlock::image(data, img.kind), ContentBlock::text(info.to_string())])
            }
            Err(e) => CallToolResult::structured_error(json!({ "error": e.to_string() })),
        })
    }

    #[tool(description = "The History agent's records, newest first: what Composer's History Agent › History Data and \
        the app's History list show (lock and door changes with who did them, sign-ins, driver updates). Filter by \
        device, category or start time. Read-only.",
        annotations(read_only_hint = true))]
    async fn history(&self, Parameters(a): Parameters<actions::HistoryArgs>) -> Result<CallToolResult, McpError> {
        let s = a.device.map(|d| format!("#{d}")).unwrap_or_else(|| "all".into());
        self.run("history", s, actions::history(&self.app, a)).await
    }

    #[tool(description = "What a room's navigators (touch screens, on-screen, the app) show and hide, menu by menu: \
        Watch, Listen, Lights, Lighting scenes, Comfort, Security, Cameras, Shades… Each menu lists its devices in the order \
        navigators show them; each entry has `hidden` and `order` (null when never ordered by hand). To show or hide one, \
        propose the `set_room_visibility` op with the menu's `list` (or ALL). To reorder a menu, propose `set_room_menu_order` \
        {room, list, devices: every device it lists, first shown first}; hidden ones stay hidden and go last. Pass the room id.",
        annotations(read_only_hint = true))]
    async fn room_navigator(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room #{}", a.id);
        self.run("room_navigator", s, actions::room_navigator(&self.app, a)).await
    }

    #[tool(description = "The menus a room's navigators show right now, as the controller hands them out: each menu \
        (watch, listen, lights, comfort, security, cameras…) with its sources in order, hidden devices and sources that \
        can't reach the room already left out. Compare with room_navigator to see why a device isn't showing. Pass the room id.",
        annotations(read_only_hint = true))]
    async fn room_live_menus(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room #{}", a.id);
        self.run("room_live_menus", s, actions::room_live_menus(&self.app, a)).await
    }

    #[tool(description = "What a room's touch screen shows, as a person standing in the room sees it: the home screen's \
        menus in order (`home`: Watch, Listen, Lights, Comfort, Security…) and, for each, its items with the house's own \
        names, the room an item is in when it isn't this one, and what a tap does (`tap`, `sends`). From the controller's own \
        lists when its web API answers (`from`: controller), else worked out from the project. Read-only: it presses nothing. \
        Pass the room id.",
        annotations(read_only_hint = true))]
    async fn room_touch_screen(&self, Parameters(a): Parameters<ItemArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room #{}", a.id);
        self.run("room_touch_screen", s, opencomposer_core::touch_screen::room_touch_screen(&self.app, a)).await
    }

    #[tool(description = "What a room's sources offer, as its navigators' Watch and Listen menus list them: each source \
        with its artwork, the apps wired to it (universal minidrivers on a player's App inputs, such as a Roku's), a tuner's \
        channels and stations from the media database, and the room's pinned favorites. Each item has a `key`, an \
        `artwork` key for source_artwork and the `steps` picking it sends. Pass a room, or a device (with a room for its \
        steps). A media service's own screens (`browse`, such as a Roku's app grid) are filled by the device and only listed. \
        To pick one, use play_source_content.", annotations(read_only_hint = true))]
    async fn list_source_content(&self, Parameters(a): Parameters<opencomposer_core::sources::SourceContentArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room {:?} device {:?}", a.room, a.device);
        self.run("list_source_content", s, opencomposer_core::sources::list_source_content(&self.app, a)).await
    }

    #[tool(description = "Get a source's or app's artwork into openComposer's artwork cache and say where it is: pass an \
        `artwork` key from list_source_content, or an item id for the picture navigators show for it. Returns the file \
        `path`, `mime` and size in `bytes` (`art` null when the item has none). Pictures only, size-limited; the bytes \
        come back as a data URL only with inline.", annotations(read_only_hint = true))]
    async fn source_artwork(&self, Parameters(a): Parameters<opencomposer_core::sources::SourceArtworkArgs>) -> Result<CallToolResult, McpError> {
        let s = a.art.clone().or(a.item.map(|i| format!("#{i}"))).unwrap_or_default();
        self.run("source_artwork", s, opencomposer_core::sources::source_artwork(&self.app, a)).await
    }

    #[tool(description = "Play a source in a room, or an app, channel or station in it, as a navigator does: the room \
        selects the source (an app's minidriver hands the room to its player and opens the app), then a tuner is tuned \
        with SET_CHANNEL. `content` is a key from list_source_content; omit it to just select the source. Like \
        send_command it acts on real equipment at once, without an approval card: play only what the user asked for. \
        Refused when the Director is read-only.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn play_source_content(&self, Parameters(a): Parameters<opencomposer_core::sources::PlaySourceArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} in room #{}", a.content.as_deref().unwrap_or("source"), a.room);
        self.run("play_source_content", s, opencomposer_core::sources::play_source_content(&self.app, a, self.source)).await
    }

    #[tool(description = "Wallpapers rooms can use: Control4's own (stock) and those added to this controller (custom). \
        Each `path` is what set_room_wallpaper takes.",
        annotations(read_only_hint = true))]
    async fn wallpapers(&self, Parameters(a): Parameters<actions::DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("wallpapers", String::new(), actions::wallpapers(&self.app, a)).await
    }

    #[tool(description = "Set the wallpaper a room's touch screens, on-screen menu and app show, as Composer's UI \
        Configuration agent does: a `path` from wallpapers, or none to clear it. Needs approval; undo puts back the old one.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_room_wallpaper(&self, Parameters(a): Parameters<actions::SetRoomWallpaperArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room #{}", a.room);
        self.run("set_room_wallpaper", s, actions::set_room_wallpaper(&self.app, a, self.source)).await
    }

    #[tool(description = "The project's settings: its location as Director keeps it (postcode, latitude, longitude, \
        time zone and country, which the Scheduler's sunrise and sunset follow; today's sunrise and sunset there), and \
        what openComposer keeps beside it: the town, the owner's name, phone, email and address, and notes.",
        annotations(read_only_hint = true))]
    async fn project_settings(&self, Parameters(a): Parameters<opencomposer_core::project_settings::ProjectSettingsArgs>) -> Result<CallToolResult, McpError> {
        self.run("project_settings", String::new(), opencomposer_core::project_settings::project_settings(&self.app, a)).await
    }

    #[tool(description = "Look a ZIP or postcode up in openComposer's built-in table (US, Canada, UK, Australia, \
        New Zealand; no outside service is asked): the town, coordinates and the time zone of the nearest town. UK \
        and Canadian codes match on their first part. Pass what it finds to set_project_settings.",
        annotations(read_only_hint = true))]
    async fn find_postcode(&self, Parameters(a): Parameters<opencomposer_core::project_settings::FindPostcodeArgs>) -> Result<CallToolResult, McpError> {
        let s = a.postcode.clone();
        self.run("find_postcode", s, opencomposer_core::project_settings::find_postcode_action(a)).await
    }

    #[tool(description = "Change the project's settings. Location fields (postcode, latitude, longitude, time_zone, \
        country) are Director's: those that differ go on one approval card, and undo puts back the old values. They \
        move the Scheduler's sunrise and sunset times; the controller's own clock zone is controller_action's \
        set_timezone. town, owner and notes are openComposer's, saved on this computer at once. Omit what stays.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_project_settings(&self, Parameters(a): Parameters<opencomposer_core::project_settings::SetProjectSettingsArgs>) -> Result<CallToolResult, McpError> {
        self.run("set_project_settings", String::new(), opencomposer_core::project_settings::set_project_settings(&self.app, a, self.source)).await
    }

    #[tool(description = "The project's lighting defaults: the LED colours (legacy dimmers' paddles, keypad buttons) \
        and ramp rates new dimmers and keypads get, kept by openComposer per project, beside the colours Director keeps \
        in the project (which it gives newer dimmers itself), and whether they are offered after add_driver.",
        annotations(read_only_hint = true))]
    async fn lighting_defaults(&self, Parameters(a): Parameters<opencomposer_core::lighting_defaults::LightingDefaultsArgs>) -> Result<CallToolResult, McpError> {
        self.run("lighting_defaults", String::new(), opencomposer_core::lighting_defaults::lighting_defaults(&self.app, a)).await
    }

    #[tool(description = "Keep new lighting defaults for the project (the whole set; saved on this computer, nothing is \
        sent). Colours are six hex digits; rates are milliseconds, at most 65535, a click rate no longer than the hold \
        rate. offer_on_add puts them on an approval card right after add_driver adds a dimmer or keypad.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_lighting_defaults(&self, Parameters(a): Parameters<opencomposer_core::lighting_defaults::SetLightingDefaultsArgs>) -> Result<CallToolResult, McpError> {
        self.run("set_lighting_defaults", String::new(), opencomposer_core::lighting_defaults::set_lighting_defaults(&self.app, a)).await
    }

    #[tool(description = "Bring dimmers, switches and keypads to the project's lighting defaults: one approval card with \
        the LED and rate commands for those that differ. Omit devices for every one in the project. Newer dimmers \
        (light_v2) take only the rates; Director gives them its own project colours.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn apply_lighting_defaults(&self, Parameters(a): Parameters<opencomposer_core::lighting_defaults::ApplyLightingDefaultsArgs>) -> Result<CallToolResult, McpError> {
        self.run("apply_lighting_defaults", String::new(), opencomposer_core::lighting_defaults::apply_lighting_defaults(&self.app, a, self.source)).await
    }

    #[tool(description = "Add a wallpaper image (a .jpg or .png on this computer, best 1920×1080) to the controller, \
        as Composer's Add Dealer Image does, so any room can use it; with `room`, that room shows it at once. Needs approval.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn add_wallpaper(&self, Parameters(a): Parameters<actions::AddWallpaperArgs>) -> Result<CallToolResult, McpError> {
        let s = a.name.clone();
        self.run("add_wallpaper", s, actions::add_wallpaper(&self.app, a, self.source)).await
    }

    #[tool(description = "Delete a wallpaper added to the controller (a custom `name` from wallpapers); rooms showing it \
        go back to none. Needs approval.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn remove_wallpaper(&self, Parameters(a): Parameters<actions::RemoveWallpaperArgs>) -> Result<CallToolResult, McpError> {
        let s = a.name.clone();
        self.run("remove_wallpaper", s, actions::remove_wallpaper(&self.app, a, self.source)).await
    }

    #[tool(description = "What a room can play: its Watch/Listen source lists from the controller (the same lists Control4's \
        navigator and real Composer show). Audio sources like TuneIn are under listen_devices. Pass the room id.",
        annotations(read_only_hint = true))]
    async fn media_sources(&self, Parameters(a): Parameters<MediaArgs>) -> Result<CallToolResult, McpError> {
        self.run("media_sources", format!("room #{}", a.room), actions::media_sources(&self.app, a)).await
    }

    #[tool(description = "The navigators' favorites, room by room in order: what each room's touch screens and apps pin \
        (a device, a room menu like watch or lights, wake up / good night, or a lighting scene). Each has the controller's \
        id, its room, path, menu and a name; `users` lists who has favorites. Pass `room` for one room. Change every room's \
        with update_favorites, reset_favorites or clear_user_favorites. The `set_favorites` op models an edit of one \
        room's list but stays refused: Composer has no per-room favorites edit (the navigators save their own), and the \
        Identity agent's room preferences don't hold them.", annotations(read_only_hint = true))]
    async fn favorites(&self, Parameters(a): Parameters<opencomposer_core::navigators::FavoritesArgs>) -> Result<CallToolResult, McpError> {
        let s = a.room.map(|r| format!("room #{r}")).unwrap_or_default();
        self.run("favorites", s, opencomposer_core::navigators::favorites(&self.app, a)).await
    }

    #[tool(description = "Add experience favorites (custom_buttons, services, history, goodnight, wakeup, intercom, \
        security, comfort, shades, lights, listen, watch; empty: all) to every room they apply to, as Composer's Update \
        Favorites does (the UI Configuration agent's UPDATE_FAVORITES). Needs approval; no undo. Accepted by the Virtual \
        Director, which keeps no favorites, so the result is unverified.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn update_favorites(&self, Parameters(a): Parameters<opencomposer_core::navigators::UpdateFavoritesArgs>) -> Result<CallToolResult, McpError> {
        let s = a.experiences.join(",");
        self.run("update_favorites", s, opencomposer_core::navigators::update_favorites(&self.app, a, self.source)).await
    }

    #[tool(description = "Clear every user's favorites in every room and put each room's navigator icons back to its \
        defaults, as Composer's Reset Favorites does (RESET_FAVORITES). Needs approval and CAN'T BE UNDONE: say so before \
        proposing it. Accepted by the Virtual Director; the result is unverified.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn reset_favorites(&self, Parameters(a): Parameters<opencomposer_core::navigators::RefreshArgs>) -> Result<CallToolResult, McpError> {
        self.run("reset_favorites", String::new(), opencomposer_core::navigators::reset_favorites(&self.app, a, self.source)).await
    }

    #[tool(description = "Clear one user's favorites in every room (the Identity agent's CLEAR_LOCATION_FAVORITES): \
        `primaryuser` is the default user, others are in favorites' `users`. Needs approval; can't be undone. Accepted \
        by the Virtual Director; the result is unverified.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn clear_user_favorites(&self, Parameters(a): Parameters<opencomposer_core::navigators::ClearUserFavoritesArgs>) -> Result<CallToolResult, McpError> {
        let s = a.username.clone();
        self.run("clear_user_favorites", s, opencomposer_core::navigators::clear_user_favorites(&self.app, a, self.source)).await
    }

    #[tool(description = "Copy one room's navigator menus to other rooms in one approval, as Composer's Apply To does: each \
        device both rooms list takes the room's shown/hidden setting. `rooms` may name floors, buildings or the project for \
        every room in them; `lists` picks menus (empty: all). `order` copies the display order too. Rooms Director has stored no menus for are skipped and listed.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn copy_room_navigator(&self, Parameters(a): Parameters<opencomposer_core::navigators::CopyNavigatorArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("room #{} to {:?}", a.room, a.rooms);
        self.run("copy_room_navigator", s, opencomposer_core::navigators::copy_room_navigator(&self.app, a, self.source)).await
    }

    #[tool(description = "Have every navigator (touch screens, remotes, on-screen menus, apps) load its configuration again, \
        as Composer's File > Refresh Navigators does, so menu and favorites changes show at once. Needs approval; changes \
        no project data.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn refresh_navigators(&self, Parameters(a): Parameters<opencomposer_core::navigators::RefreshArgs>) -> Result<CallToolResult, McpError> {
        self.run("refresh_navigators", String::new(), opencomposer_core::navigators::refresh_navigators(&self.app, a, self.source)).await
    }

    #[tool(description = "The Custom Buttons agent (custom menus of up to six buttons on navigators, up to four per room, \
        for one room or every room): its id and its menus, each button with its press_event and release_event (events of \
        the agent that programming can use; add_code with device = the agent). Change them with the add_button_menu \
        {agent, menu: {room (null: every room), name, buttons: [up to six names, \"\" leaves a place empty]}}, \
        modify_button_menu {agent, room, name, menu} (buttons keep their events by place; a cleared one goes with its \
        programming) and remove_button_menu {agent, room, name} ops. Names are up to 30 characters. To add the agent, \
        propose add_agent with kind custom_buttons. `agent` is null when the project has none.", annotations(read_only_hint = true))]
    async fn custom_buttons(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("custom_buttons", String::new(), opencomposer_core::navigators::custom_buttons(&self.app, a)).await
    }

    #[tool(description = "Press a Control4 remote's button for a room, as an SR-250, SR-260, Neeo Remote or Halo bound \
        to it would: room_off, watch or listen (the room's last source, or `source`, one of its Watch or Listen sources), \
        volume_up, volume_down, mute, the d-pad (up, down, left, right, ok, back), menu, guide, info, prev, page and \
        channel up/down, playback (play, pause, stop, rewind, fast_forward, skip_back, skip_forward, record, dvr), control4, \
        digits, star, pound and dash. The colour keys (red, green, yellow, blue) and custom_1 to custom_3 only fire the \
        room's events of that name, for its programming. The room is given by id or name. Every press goes to the room: \
        volume, mute and room off are its own, and it passes the other keys on to the source it has selected. Like send_command it acts on \
        real equipment at once, without an approval card: press only what the user asked for. Refused when the \
        Director is read-only.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn room_remote(&self, Parameters(a): Parameters<opencomposer_core::remotes::RoomRemoteArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} in {}", a.button, a.room);
        self.run("room_remote", s, opencomposer_core::remotes::room_remote(&self.app, a, self.source)).await
    }

    #[tool(description = "A room's live now-playing and selected-source state from the controller's REST variable bus. \
        Pass the room id.", annotations(read_only_hint = true))]
    async fn now_playing(&self, Parameters(a): Parameters<MediaArgs>) -> Result<CallToolResult, McpError> {
        self.run("now_playing", format!("room #{}", a.room), actions::now_playing(&self.app, a)).await
    }

    #[tool(description = "Send a command to a device now (e.g. ON, SET_LEVEL with LEVEL=50, SET_VOLUME_LEVEL, \
        SELECT_AUDIO_DEVICE, MUTE_TOGGLE). It runs at once, without an approval card, and acts on real equipment: \
        send only what the user asked for. Refused when the Director is read-only. Commands \
        come from get_item → commands. A built-in proxy's commands (ON, SET_LEVEL_TARGET…) go to the proxy's id; \
        a DriverWorks driver's own go to its device under the name get_item shows there (e.g. `Turn On`, or \
        `Set Option` with an `Option` param). A built-in proxy lists its commands there without their params \
        (light_v2) or not at all (thermostatV2), nor the settings Composer's property pages send, which are \
        commands too. \
        Verified live: ON and OFF (light_v2, fan), LOCK and UNLOCK (lock), PLAY and PAUSE (media_service) take \
        no params; light_v2 SET_BRIGHTNESS_RATE_DEFAULT (LIGHT_BRIGHTNESS_RATE_DEFAULT in ms, \
        Composer's Default Brightness and Color Rate); thermostatV2 SET_SETPOINT_HEAT and SET_SETPOINT_SINGLE \
        (CELSIUS or FAHRENHEIT), SET_SETPOINT_DEHUMIDIFY (SETPOINT); blind SET_LEVEL_TARGET (LEVEL_TARGET, \
        0–100; SET_LEVEL doesn't move a blind); security PARTITION_ARM (ArmType, UserCode, InterfaceID) and \
        PARTITION_DISARM (UserCode, InterfaceID); ARM_AWAY and the like are ignored; the Timer agent StartTimer, StopTimer, RestartTimer, \
        ResetTimer, PauseTimer and ResumeTimer (id, INTEGER, from agent_view). For any other, make the \
        change once in Composer: director.log in a log snapshot (download_logs) shows each command Composer sent \
        to the device, with its params when the log is detailed enough. Returns what the driver answered, if \
        anything (as JSON when it is XML). \
        For GET_*/IS_* reads (media browse, current state) use device_read instead. With watch_seconds it then \
        watches watch_devices (default the device) and returns a `timeline` of the variable changes and Lua output \
        that followed, each with `ms` after sending, to see what a command set off and in what order. \
        For amplifier zone isolation use MUTE_ON with one OUTPUT integer binding and mute_seconds. Wait for restore before testing the next output. Commands are sent at once. To run Lua in a driver, as Composer's Lua tab does, send LUA_COMMANDS to its \
        device with the code in a COMMANDS param; set watch_seconds to get what it prints. Lua can do anything in the \
        driver, so on an Approve controller it waits for the user's approval (a denied or expired run returns that \
        status and nothing is sent); on Auto or Bypass it runs at once. The project isn't re-read after Lua: call \
        refresh_project if it may have changed it.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn send_command(&self, Parameters(a): Parameters<CommandArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} → #{}", a.command, a.device);
        self.run("send_command", s, actions::send_command(&self.app, a, self.source)).await
    }

    #[tool(description = "Replace the Director's whole project with a backup from the library (Composer's Load Project). \
        Custom wallpapers in the backup that the controller lacks go back in the same approval. The media and identity \
        databases, images and announcements are not put back (listed in `not_restored`). Needs approval; a restore \
        point of the current project is saved first.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn load_backup(&self, Parameters(a): Parameters<LoadBackupArgs>) -> Result<CallToolResult, McpError> {
        let s = a.backup.clone();
        self.run("load_backup", s, actions::load_backup(&self.app, a, self.source)).await
    }

    #[tool(description = "Undo a change that was applied (by approval_id from its result): proposes the changes that \
        take the project back, which the user approves like any change. Removed items and programming lines, \
        commands and driver installs can't be undone this way; the result says what wasn't put back \
        (load_backup with the change's restore_point covers those).",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn undo_change(&self, Parameters(a): Parameters<UndoArgs>) -> Result<CallToolResult, McpError> {
        let s = a.approval_id.clone();
        self.run("undo_change", s, actions::undo_change(&self.app, a, self.source)).await
    }

    #[tool(description = "Export Advanced Lighting scenes (all, or those named) as a file: each scene's lights by room \
        and name with their steps, so import_scenes can bring them into this or another project.",
        annotations(read_only_hint = true))]
    async fn export_scenes(&self, Parameters(mut a): Parameters<ExportScenesArgs>) -> Result<CallToolResult, McpError> {
        a.path = None; // MCP clients get the file back; only the app's Save dialog writes to disk.
        let s = format!("{} scene(s)", a.scenes.len());
        self.run("export_scenes", s, actions::export_scenes(&self.app, a)).await
    }

    #[tool(description = "Import Advanced Lighting scenes from a file export_scenes made (from this or another \
        project), as one approval: scenes that don't exist are added, ones that do (by name) get the file's \
        lights. Lights are matched by room and name; the result lists any that weren't found.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn import_scenes(&self, Parameters(mut a): Parameters<ImportScenesArgs>) -> Result<CallToolResult, McpError> {
        a.path = None; // the file comes in the call; only the app's Open dialog reads from disk.
        let s = a.file.as_ref().map(|f| format!("{} scene(s)", f.scenes.len())).unwrap_or_default();
        self.run("import_scenes", s, actions::import_scenes(&self.app, a, self.source)).await
    }

    #[tool(description = "Plan replacing one device with another that runs a different driver (an IR .c4i \
        with an IP .c4z, one maker's driver with another's): how each wired connection maps across, by \
        meaning rather than id, with a confidence and reason; settings that carry; the names; programming \
        lines that name the old device (not moved). Add the new device to the same room first (add_driver). \
        Read-only; apply_driver_swap proposes it.",
        annotations(read_only_hint = true))]
    async fn plan_driver_swap(&self, Parameters(a): Parameters<DriverSwapArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} -> {}", a.old, a.new);
        self.run("plan_driver_swap", s, actions::plan_driver_swap(&self.app, a)).await
    }

    #[tool(description = "Propose a driver swap as one approval: unwire the old device, wire the new one the \
        way plan_driver_swap mapped it (with any overrides), carry matching settings, give the new device \
        the old one's name and rename the old one \"(old)\". The old device stays in the project.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn apply_driver_swap(&self, Parameters(a): Parameters<DriverSwapArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} -> {}", a.old, a.new);
        self.run("apply_driver_swap", s, actions::apply_driver_swap(&self.app, a, self.source)).await
    }

    #[tool(description = "Read an installer's proposal or quote PDF (an equipment list by room) into a draft \
        project plan: rooms, each item's maker, model, quantity, kind and keypad buttons, the driver matched to it \
        from the controller, the driver library, Control4's database and Open C4 Drivers with a confidence (high, \
        medium, low, none; items with no driver are `unmatched`), and suggested connections (sources to the \
        receiver or TV, the receiver to the TV, amplifier outputs to rooms), none accepted. Speakers, mounts, \
        cable, labour and the controller are skipped. agent=true has the in-app agent read the text instead of \
        the built-in reader. Reads only. Edit the plan (driver, name, quantity, skip, room names, accepted) and \
        pass it to load_plan.",
        annotations(read_only_hint = true))]
    async fn plan_from_proposal(&self, Parameters(a): Parameters<opencomposer_core::proposal::PlanFromProposalArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone();
        self.run("plan_from_proposal", s, Box::pin(opencomposer_core::proposal::plan_from_proposal(&self.app, a))).await
    }

    #[tool(description = "Propose loading a plan from plan_from_proposal: one approval card for its rooms and \
        devices (and any driver files the controller lacks), then, once they exist, one for the connections whose \
        `accepted` is true, wired to the drivers' real ports. Items that are skipped or have no driver aren't \
        added. mode `add` (default) adds to the current project and reuses rooms that exist by name; mode `new` \
        takes a full backup, clears the project on a card of its own (confirm = the project's name, when it has \
        rooms) and builds the plan in it. Answers with each card's outcome and the connections that couldn't be \
        matched to ports.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn load_plan(&self, Parameters(a): Parameters<opencomposer_core::proposal::LoadPlanArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} from {}", if a.mode == opencomposer_core::proposal::LoadMode::New { "new project" } else { "add" }, a.plan.source);
        self.run("load_plan", s, Box::pin(opencomposer_core::proposal::load_plan(&self.app, a, self.source))).await
    }

    #[tool(description = "Empty the whole project, as Composer's Clear Project does: every room, device, connection \
        and line of programming goes. One approval; a restore point is taken first, and load_backup with it puts \
        everything back. Take a backup_project first.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn clear_project(&self, Parameters(a): Parameters<ClearProjectArgs>) -> Result<CallToolResult, McpError> {
        self.run("clear_project", String::new(), actions::clear_project(&self.app, a, self.source)).await
    }

    #[tool(description = "Plan moving a project to another controller (an upgrade such as an HC-800 to an EA-5 or \
        CORE, or a replacement). source: live, live:<director> or backup:<file>; target: a saved Director. Returns \
        the OS check (a target on an older OS is refused), whether the target's project must be confirmed by \
        name, the controller swap, every wired controller port and where it goes (status same, moved, check or \
        reassign, with options and a suggestion), identities and addresses rebound, custom drivers to upload, \
        channel lists to copy, the checklist of what doesn't move (Zigbee, Z-Wave, licences, account, remote \
        access, touch screens) and the steps. Pass ports {old id: new id or null} to change the mapping. \
        Read-only; apply_migration does it.",
        annotations(read_only_hint = true))]
    async fn plan_migration(&self, Parameters(a): Parameters<opencomposer_core::migration::MigrationArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} -> {}", a.source, a.target);
        self.run("plan_migration", s, opencomposer_core::migration::plan_migration(&self.app, a)).await
    }

    #[tool(description = "Move a project to another controller as plan_migration planned it (same arguments; give \
        confirm = the target's name when its project isn't empty). Backs the target up first, then one approval \
        covers the whole move: upload custom drivers, Clear Project and load the project, add the new controller \
        device, move the wiring and identity onto it, copy channel lists, Refresh Navigators. Stops at the first \
        step that fails; `undo` names the target's backup, which load_backup puts back. Returns the steps, what \
        didn't survive the load, and a printable summary.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn apply_migration(&self, Parameters(a): Parameters<opencomposer_core::migration::MigrationArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} -> {}", a.source, a.target);
        self.run("apply_migration", s, opencomposer_core::migration::apply_migration(&self.app, a, self.source)).await
    }

    // ---- driver development (opencomposer_core::driver_dev) ----

    #[tool(description = "The user's driver projects (folders on this computer openComposer builds, pushes and tests): \
        how each builds (its own make package, a set command, or openComposer's packager for a plain folder), the last \
        build, whether watch mode is on, how many saved tests it has, and the devices running its driver when the \
        Director is connected.", annotations(read_only_hint = true))]
    async fn driver_projects(&self, Parameters(a): Parameters<DirectorArg>) -> Result<CallToolResult, McpError> {
        self.run("driver_projects", String::new(), driver_dev::driver_projects(&self.app, a)).await
    }

    #[tool(description = "What driver development needs on this computer: copier/uvx/pipx (new projects), make (template \
        builds), git and gh (registry forks and pull requests), each found or not with where to get it; plus the Finite \
        Labs template's link, credit and licence (AGPL-3.0) to tell the user.", annotations(read_only_hint = true))]
    async fn driver_dev_tools(&self) -> Result<CallToolResult, McpError> {
        self.run("driver_dev_tools", String::new(), async { Ok(driver_dev::driver_dev_tools()) }).await
    }

    #[tool(description = "Start a new driver project from Finite Labs' Copier template (the only template openComposer \
        offers), run with the user's own copier or uvx copier into folder/project_name. First call without run: it \
        answers with the exact command and the licence note (the template, and drivers made from it, are AGPL-3.0; \
        credit Finite Labs). Show both to the user; call again with run=true only once they agree (copier --trust runs \
        the template's own setup). Without copier it says how to install it. The project is then in driver_projects; \
        it builds with make init then make package.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn new_driver_project(&self, Parameters(a): Parameters<driver_dev::NewDriverArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} in {}", a.answers.project_name, a.folder);
        self.run("new_driver_project", s, driver_dev::new_driver_project(&self.app, a)).await
    }

    #[tool(description = "Add an existing driver folder to the projects, or change one's build command or driver file \
        name. Local only.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn add_driver_project(&self, Parameters(a): Parameters<driver_dev::AddProjectArgs>) -> Result<CallToolResult, McpError> {
        let s = a.path.clone();
        self.run("add_driver_project", s, async { driver_dev::add_driver_project(&self.app, a) }).await
    }

    #[tool(description = "Take a project off the list (its folder isn't touched; watch mode stops).",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn remove_driver_project(&self, Parameters(a): Parameters<driver_dev::ProjectArg>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("remove_driver_project", s, async { driver_dev::remove_driver_project(&self.app, a) }).await
    }

    #[tool(description = "Build a driver project into a .c4z: its own build command or make package (make init first \
        when needed), or for a folder with no build, openComposer's packager (a plain unencrypted zip with driver.xml at \
        the root, version kept, modified date stamped). Returns the package, its version and the last lines of output \
        (driver_build_log has all of it). Changes nothing on a controller.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn build_driver(&self, Parameters(a): Parameters<driver_dev::ProjectArg>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("build_driver", s, driver_dev::build_driver(&self.app, a)).await
    }

    #[tool(description = "A project's build output: lines after `after` (an earlier answer's last_seq), whether a build \
        is running, and the last build's result.", annotations(read_only_hint = true))]
    async fn driver_build_log(&self, Parameters(a): Parameters<driver_dev::BuildLogArgs>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("driver_build_log", s, async { driver_dev::driver_build_log(&self.app, a) }).await
    }

    #[tool(description = "Build a project and put it on the controller: devices already running the driver are moved \
        onto the new file and reloaded (even at the same version), otherwise the file is installed. Needs approval on an \
        Approve controller. A reloaded driver loses the event tap; turn it on again.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn push_driver(&self, Parameters(a): Parameters<driver_dev::PushArgs>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("push_driver", s, driver_dev::push_driver(&self.app, a, self.source)).await
    }

    #[tool(description = "Watch mode on or off for a project: on each save in its folder, rebuild and push it \
        (push_driver). Every push is still an approval on an Approve controller.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn watch_driver(&self, Parameters(a): Parameters<driver_dev::WatchArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} {}", a.project, if a.on { "on" } else { "off" });
        self.run("watch_driver", s, driver_dev::watch_driver(&self.app, a, self.source)).await
    }

    #[tool(description = "Turn the event tap on in a driver (its protocol device): Director doesn't report the events a \
        driver fires, so this runs a little Lua in the driver that prints each one; driver_bench and run_driver_tests \
        then see them. Lasts until the driver reloads. Runs Lua, so it's an approval on an Approve controller.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn driver_event_tap(&self, Parameters(a): Parameters<driver_dev::EventTapArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.device);
        self.run("driver_event_tap", s, driver_dev::driver_event_tap(&self.app, a, self.source)).await
    }

    #[tool(description = "The test bench for one driver device since the last read: its Lua output, the events it fired \
        (with the event tap on), and its variable changes with names. Pass the last answer's last_lua and \
        last_variable as after_lua / after_variable to follow it.", annotations(read_only_hint = true))]
    async fn driver_bench(&self, Parameters(a): Parameters<driver_dev::BenchArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("#{}", a.device);
        self.run("driver_bench", s, driver_dev::driver_bench(&self.app, a)).await
    }

    #[tool(description = "A project's saved tests (opencomposer-tests.json in its folder): each test's steps.",
        annotations(read_only_hint = true))]
    async fn driver_tests(&self, Parameters(a): Parameters<driver_dev::ProjectArg>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("driver_tests", s, async { driver_dev::driver_tests(&self.app, a) }).await
    }

    #[tool(description = "Add a step to a saved test (made if new). Steps (`kind`): send_command {command, params \
        [{name, value, type}], to_proxy}, wait_event {event, timeout_ms}, wait_variable {variable, value, contains, \
        timeout_ms}, lua_contains {text, timeout_ms}, delay {ms}. Timeouts default to 5000 ms. Waits count what \
        happened since the last command. Writes the project's opencomposer-tests.json only.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn add_driver_test_step(&self, Parameters(a): Parameters<driver_dev::AddStepArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} / {}", a.project, a.test);
        self.run("add_driver_test_step", s, async { driver_dev::add_driver_test_step(&self.app, a) }).await
    }

    #[tool(description = "Replace a project's whole saved test file (tests: {version: 1, tests: [{name, steps}]}).",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn save_driver_tests(&self, Parameters(a): Parameters<driver_dev::SaveTestsArgs>) -> Result<CallToolResult, McpError> {
        let s = a.project.clone();
        self.run("save_driver_tests", s, async { driver_dev::save_driver_tests(&self.app, a) }).await
    }

    #[tool(description = "Run a project's saved tests (all, or `test`) on a device running its driver (omit device when \
        there's one) and report pass or fail per step. Commands are sent at once, as send_command sends them; a test \
        that waits for an event turns the event tap on first (an approval on an Approve controller).",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn run_driver_tests(&self, Parameters(a): Parameters<driver_dev::RunTestsArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} {:?}", a.project, a.test);
        self.run("run_driver_tests", s, driver_dev::run_driver_tests(&self.app, a, self.source)).await
    }

    #[tool(description = "Work on an Open C4 Drivers driver: clone its GitHub repository into folder and, with the \
        user's gh signed in, fork it (the fork becomes origin, the original upstream); with plain git it only clones. \
        It becomes a driver project with its own build. Makes a fork under the user's GitHub account, so do it when \
        they asked to fix that driver.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn work_on_registry_driver(&self, Parameters(a): Parameters<driver_dev::WorkOnArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{} -> {}", a.id, a.folder);
        self.run("work_on_registry_driver", s, driver_dev::work_on_registry_driver(&self.app, a)).await
    }

    #[tool(description = "Prepare a pull request for a registry driver project: make a branch and commit the changes, \
        locally only, and hand back the push and gh pr create --web commands and GitHub's compare page. Nothing is \
        pushed or posted: the user opens the pull request themselves (Open a pull request in openComposer, which opens \
        the form in their browser, or the commands).", annotations(read_only_hint = false, destructive_hint = false))]
    async fn prepare_driver_pull_request(&self, Parameters(a): Parameters<driver_dev::PreparePrArgs>) -> Result<CallToolResult, McpError> {
        let s = format!("{}: {}", a.project, a.title);
        self.run("prepare_driver_pull_request", s, driver_dev::prepare_driver_pull_request(&self.app, a)).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for OpenComposerMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("openComposer", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// The MCP token, or one issued through sign-in, as a bearer header or `?token=`. The server's
/// browser API uses it too.
pub async fn require_token(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let expected = app.config.read().unwrap().mcp.token.clone();
    let header = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    let query = req.uri().query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_string)
    });
    let given = header.or(query).unwrap_or_default();
    // The fixed token (stdio bridge, in-app agent, header-configured clients) or one issued
    // through sign-in.
    if constant_time_eq(given.as_bytes(), expected.as_bytes()) || (!given.is_empty() && crate::oauth::valid(&app, &given)) {
        return next.run(req).await;
    }
    // Tell MCP clients where to sign in (they then open the browser to /authorize).
    let challenge = crate::oauth::challenge(req.headers());
    (StatusCode::UNAUTHORIZED, [(axum::http::header::WWW_AUTHENTICATE, challenge)]).into_response()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

static RUNNING: OnceLock<Mutex<Option<tokio::task::AbortHandle>>> = OnceLock::new();

/// Off unless [`serve_events`] was called: the container server turns it on, the window doesn't.
static EVENTS: AtomicBool = AtomicBool::new(false);

/// More routes for this port, behind the same token (the container server's site list).
static EXTRA: OnceLock<Mutex<Option<axum::Router>>> = OnceLock::new();

/// Also serve `routes` on this port, behind the same token as `/mcp`. Call before [`restart`].
pub fn also_serve(routes: axum::Router) {
    *EXTRA.get_or_init(Default::default).lock().unwrap() = Some(routes);
}

/// Also serve the health and change events (`GET /events`) on this port, behind the same token
/// as `/mcp`. Call before [`restart`].
pub fn serve_events() {
    EVENTS.store(true, Ordering::Relaxed);
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    /// Only this site's events.
    #[serde(default)]
    site: Option<String>,
    /// Start after this event number (what `Last-Event-ID` says on a reconnect).
    #[serde(default)]
    after: Option<u64>,
}

/// Server-sent events, one per [`opencomposer_core::events::Stamped`] as JSON, with `id` its
/// number and `event` its kind. A stream rather than a tool: a tool answers once, so a watcher
/// would have to poll it. A client that reconnects with `Last-Event-ID` (or `?after=`) first
/// gets the kept events it missed. ponytail: one that falls a few hundred events behind skips
/// ahead; resume from the last id seen to fill the gap from what's kept.
async fn events(State(app): State<Arc<App>>, headers: axum::http::HeaderMap, axum::extract::Query(q): axum::extract::Query<EventsQuery>) -> impl IntoResponse {
    use futures_util::StreamExt;
    use tokio::sync::broadcast::error::RecvError;
    // Subscribe before reading the backlog so nothing falls between them.
    let rx = app.events.subscribe();
    let after = headers.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).or(q.after);
    let backlog = after.map(|n| app.events.since(n)).unwrap_or_default();
    let last = backlog.last().map(|e| e.seq).or(after).unwrap_or(0);
    let live = futures_util::stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(e) if e.seq > last => return Some((e, rx)),
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    });
    let site = q.site;
    let stream = futures_util::stream::iter(backlog)
        .chain(live)
        .filter(move |e| std::future::ready(site.as_deref().is_none_or(|s| s == e.site)))
        .map(|e| {
            let data = serde_json::to_string(&e).unwrap_or_default();
            Ok::<_, std::convert::Infallible>(sse::Event::default().id(e.seq.to_string()).event(e.event.kind()).data(data))
        });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// (Re)start the server with the current settings.
pub async fn restart(app: Arc<App>) {
    if let Some(h) = RUNNING.get_or_init(Default::default).lock().unwrap().take() {
        h.abort();
    }
    let cfg = app.config().mcp;
    let ip = if cfg.lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
    let addr = SocketAddr::from((ip, cfg.port));
    let url = format!("http://{}:{}/mcp", if cfg.lan { lan_ip().unwrap_or_else(|| "127.0.0.1".into()) } else { "127.0.0.1".into() }, cfg.port);
    // If the port is taken (another openComposer, a test server…), still serve the in-app
    // agent on a free loopback port, and say so: external clients need the configured one.
    let (listener, fallback) = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => (l, None),
        Err(e) => match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await {
            Ok(l) => (l, Some(format!("port {} is in use ({e}); external MCP clients can't connect until it's free", cfg.port))),
            Err(e2) => {
                mcp_status::set(&app, McpStatus { listening: false, url, lan: cfg.lan, error: Some(format!("can't listen on {addr}: {e}; no fallback either: {e2}")), port: 0 });
                return;
            }
        },
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
    let service = |source: &'static str| {
        let app = app.clone();
        StreamableHttpService::new(
            move || Ok(OpenComposerMcp::new(app.clone(), source)),
            LocalSessionManager::default().into(),
            {
                let mut c = StreamableHttpServerConfig::default();
                c.legacy_session_mode = false;
                c.json_response = true;
                // The token is the gate; LAN clients reach us by IP or hostname.
                c.allowed_hosts = vec![];
                c
            },
        )
    };
    let mut router = axum::Router::new()
        .nest_service("/mcp", service("MCP client"))
        .nest_service("/agent/mcp", service("In-app agent"));
    if EVENTS.load(Ordering::Relaxed) {
        router = router.merge(axum::Router::new().route("/events", axum::routing::get(events)).with_state(app.clone()));
    }
    if let Some(extra) = EXTRA.get_or_init(Default::default).lock().unwrap().clone() {
        router = router.merge(extra);
    }
    let router = router
        .layer(middleware::from_fn_with_state(app.clone(), require_token))
        // Driver web tabs: guarded by a per-launch key in the path, not the bearer token.
        .merge(opencomposer_core::webui::router(app.clone()))
        // Camera live views: guarded by a per-view token in the path.
        .merge(opencomposer_core::camera_live::router())
        // Sign-in for MCP clients; approval happens in the app window.
        .merge(crate::oauth::router(app.clone()));
    mcp_status::set(&app, McpStatus { listening: true, url, lan: cfg.lan, error: fallback, port });
    let task = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            tracing::error!("MCP server stopped: {e}");
        }
    });
    *RUNNING.get_or_init(Default::default).lock().unwrap() = Some(task.abort_handle());
}

/// This machine's LAN address, for the URL shown to other machines.
pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}
