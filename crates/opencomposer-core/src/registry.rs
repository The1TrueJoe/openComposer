//! Every action, defined once: its name, who may call it, its arguments, whether it changes
//! anything, and the code that runs it. The app's `action` command ([`ui_action`], what the
//! window and the server's browser pages call), its scope checks ([`crate::scope`]), the
//! generated list the UI is typed against (`ui/src/api/actions.gen.ts`) and the MCP server's
//! tools (`opencomposer-mcp`, through [`Registrar`]) all come from [`register`].
//!
//! Each handler is a boxed future in a function of its own, so no dispatch holds every
//! action's future side by side on one stack (what overflowed a Windows thread in #120 and
//! #143).
//!
//! What it is not: the commands about the app rather than a project (settings, certificates,
//! the assistant): those are in [`crate::commands`].

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use self::Hints::{Destructive, ReadOnly, Writes};
use self::Scope::{Server, Site};
use crate::actions::{self, *};
use crate::approvals::UI_SOURCE;
use crate::driver_dev;
use crate::state::{App, AppResult};

/// A running action.
pub type Fut = Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>;
/// An action's handler.
pub type Run<T> = fn(Arc<App>, T, Via) -> Fut;
/// The handler of an action without arguments.
pub type RunBare = fn(Arc<App>, Via) -> Fut;
/// A tool that answers with an image (and a description of it as JSON) instead of JSON.
pub type ImageFut = Pin<Box<dyn Future<Output = AppResult<(crate::cameras::Image, Value)>> + Send>>;

/// Arguments an action can take.
pub trait Args: DeserializeOwned + Send + 'static {}
impl<T: DeserializeOwned + Send + 'static> Args for T {}

/// Who called: the app (its window or a browser page) or an MCP client (Claude Code, the
/// in-app agent), named as approval cards and the activity log show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Ui,
    Mcp(&'static str),
}

impl Via {
    pub fn source(self) -> &'static str {
        match self {
            Via::Ui => UI_SOURCE,
            Via::Mcp(s) => s,
        }
    }

    pub fn is_mcp(self) -> bool {
        matches!(self, Via::Mcp(_))
    }
}

/// What a page pinned to one site may call ([`crate::scope`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Works on one site.
    Site,
    /// About this computer or the whole server: its network, relay, driver library and driver
    /// projects, and files it writes.
    Server,
}

/// What an MCP tool tells clients about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hints {
    ReadOnly,
    /// Changes something, but takes nothing away.
    Writes,
    Destructive,
}

impl Hints {
    /// `(read_only_hint, destructive_hint)`.
    pub fn annotations(self) -> (bool, Option<bool>) {
        match self {
            ReadOnly => (true, None),
            Writes => (false, Some(false)),
            Destructive => (false, Some(true)),
        }
    }
}

/// How the app offers an action.
pub struct Ui<T> {
    pub scope: Scope,
    /// What no arguments at all (`null`) mean; `None` when they are required.
    pub defaults: Option<fn() -> T>,
    /// The app's calls go in the activity log: changes, and reads that write files.
    pub logged: bool,
    /// Arguments that name a file on the server or an address it would dial itself: a pinned
    /// page must leave them out.
    pub server_args: &'static [&'static str],
    /// What an action only the app offers does, as [`Def::does`] says; a tool's hints say it
    /// for both.
    pub does: Option<Hints>,
}

/// How the MCP server offers an action.
pub struct Tool<T> {
    pub hints: Hints,
    pub description: &'static str,
    /// The activity log's line for a call.
    pub summary: Option<fn(&T) -> String>,
    /// The handler logs the call itself, so the server doesn't.
    pub logs_itself: bool,
    /// For MCP clients, answer with this image in place of the handler's JSON.
    pub image: Option<fn(Arc<App>, T) -> ImageFut>,
}

/// One action: [`Def::ui`] for the app, [`Def::tool`] for MCP clients, or both.
pub struct Def<T> {
    pub name: &'static str,
    pub ui: Option<Ui<T>>,
    pub tool: Option<Tool<T>>,
}

impl<T> Def<T> {
    pub fn new(name: &'static str) -> Self {
        Def { name, ui: None, tool: None }
    }

    /// The app offers it; its arguments are required.
    pub fn ui(mut self, scope: Scope) -> Self {
        self.ui = Some(Ui { scope, defaults: None, logged: false, server_args: &[], does: None });
        self
    }

    /// The app offers it; no arguments mean the defaults.
    pub fn ui_defaults(mut self, scope: Scope) -> Self
    where
        T: Default,
    {
        self.ui = Some(Ui { scope, defaults: Some(T::default as fn() -> T), logged: false, server_args: &[], does: None });
        self
    }

    pub fn logged(mut self) -> Self {
        self.ui.as_mut().expect("ui() before logged()").logged = true;
        self
    }

    pub fn server_args(mut self, args: &'static [&'static str]) -> Self {
        self.ui.as_mut().expect("ui() before server_args()").server_args = args;
        self
    }

    /// What an action only the app offers does: `ReadOnly`, `Writes` or `Destructive`, as a
    /// tool's hints would say. Menus grey out what changes something on a read-only controller,
    /// so when in doubt it `Writes`.
    pub fn does(mut self, hints: Hints) -> Self {
        self.ui.as_mut().expect("ui() before does()").does = Some(hints);
        self
    }

    /// An MCP tool, with what it tells the model.
    pub fn tool(mut self, hints: Hints, description: &'static str) -> Self {
        self.tool = Some(Tool { hints, description, summary: None, logs_itself: false, image: None });
        self
    }

    pub fn summary(mut self, f: fn(&T) -> String) -> Self {
        self.tool.as_mut().expect("tool() before summary()").summary = Some(f);
        self
    }

    pub fn logs_itself(mut self) -> Self {
        self.tool.as_mut().expect("tool() before logs_itself()").logs_itself = true;
        self
    }

    pub fn image(mut self, f: fn(Arc<App>, T) -> ImageFut) -> Self {
        self.tool.as_mut().expect("tool() before image()").image = Some(f);
        self
    }
}

impl Def<()> {
    /// An action without arguments.
    pub fn bare(name: &'static str) -> Self {
        Def::new(name)
    }
}

/// What [`register`] hands every action to: the app's table here, the MCP server's tool
/// router in `opencomposer-mcp`.
pub trait Registrar {
    /// An action that can be an MCP tool, so its arguments have a schema.
    fn add<T: Args + JsonSchema>(&mut self, d: Def<T>, run: Run<T>);
    /// An action only the app offers.
    fn add_ui<T: Args>(&mut self, d: Def<T>, run: Run<T>);
    fn bare(&mut self, d: Def<()>, run: RunBare);
}

/// A handler: `run!(|app, a, via| …)`, or `run!(|app, via| …)` without arguments. The body is
/// an async block's, with `app` an `Arc<App>`; it returns `AppResult<Value>`.
macro_rules! run {
    (|$app:pat_param, $a:pat_param, $via:pat_param| $body:expr) => {
        |$app: Arc<App>, $a, $via: Via| -> Fut {
            Box::pin(async move {
                let r: AppResult<Value> = $body;
                r
            })
        }
    };
    (|$app:pat_param, $via:pat_param| $body:expr) => {
        |$app: Arc<App>, $via: Via| -> Fut {
            Box::pin(async move {
                let r: AppResult<Value> = $body;
                r
            })
        }
    };
}

/// Every action. To add one, add it here: see CONTRIBUTING.md.
pub fn register(r: &mut impl Registrar) {
    r.bare(
        Def::bare("list_directors")
            .tool(ReadOnly, "List the Control4 Directors set up in openComposer, which is active, and their access mode."),
        run!(|app, _via| {
            let connected = app.connected().await;
            Ok(actions::list_directors(&app, &connected))
        }),
    );
    r.add(
        Def::<DirectorArg>::new("director_info")
            .ui_defaults(Site)
            .tool(ReadOnly, "Connect to a Director (if needed) and return its name, OS version and access mode.")
            .summary(|a| a.director.clone().unwrap_or_default()),
        run!(|app, a, _via| actions::director_info(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("project_overview")
            .ui_defaults(Site)
            .tool(ReadOnly, "Rooms with their devices (ids, names, driver files), agents, and project counts. Start here."),
        run!(|app, a, _via| actions::overview(&app, a).await),
    );
    r.add_ui(
        Def::<DirectorArg>::new("project_tree")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| actions::tree(&app, a).await),
    );
    r.add(
        Def::<FindArgs>::new("find_items")
            .ui(Site)
            .tool(ReadOnly, "Find items by name, driver file name or room name.")
            .summary(|a| format!("“{}”", a.query)),
        run!(|app, a, _via| actions::find_items(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("get_item")
            .ui(Site)
            .tool(ReadOnly, "Everything about one item: driver/manufacturer/model, properties with their types and options, \
        actions, every connection and what it is connected to, network identity, variables, events with programming, proxies. \
        X4 routines include editable list, integer, time and text settings in routine.")
            .summary(|a| format!("#{}", a.id)),
        run!(|app, a, _via| actions::get_item(&app, a).await),
    );
    r.add(
        Def::<ConnectionsArgs>::new("list_connections")
            .ui_defaults(Site)
            .tool(ReadOnly, "Connection (binding) definitions across the project with what each is connected to. \
        Filter by device, class (HDMI, IR_OUT, STEREO…) or only unconnected ones.")
            .summary(|a| format!("{:?} {:?}", a.device, a.class)),
        run!(|app, a, _via| actions::connections(&app, a).await),
    );
    r.add(
        Def::<ProgrammingArgs>::new("get_programming")
            .ui_defaults(Site)
            .tool(ReadOnly, "Programming: each event and the lines of code under it, optionally for one device or agent. \
        A project variable's \"When the variable … changes\" event is listed under device 100001 (Variables) with event = the variable's id.")
            .summary(|a| format!("{:?}", a.device)),
        run!(|app, a, _via| actions::programming(&app, a).await),
    );
    r.add(
        Def::<VariablesArgs>::new("get_variables")
            .ui_defaults(Site)
            .tool(ReadOnly, "Variables programming can test and set (If/While conditions, add_variable_command): \
        each with its owner device, type (String, Number, Float, Boolean…), whether it's read-only, and its value.")
            .summary(|a| format!("{:?}", a.device)),
        run!(|app, a, _via| actions::variables(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("network_status")
            .ui_defaults(Site)
            .tool(ReadOnly, "Network identities (SDDP/IP/Zigbee bindings) in the project and every device Director has \
        discovered, including devices outside the project. Inspect diagnostics for changed addresses. Review non-null repair operations before using propose_changes."),
        run!(|app, a, _via| actions::network(&app, a).await),
    );
    r.add(
        Def::<SddpArgs>::new("discover_sddp")
            .ui_defaults(Server)
            .tool(ReadOnly, "Listen for SDDP announcements on this computer's network: device type, IP, manufacturer, \
        model and the driver file each device names."),
        run!(|_app, a, _via| actions::discover_sddp(a).await),
    );
    r.bare(
        Def::bare("detect_sidecar")
            .ui(Server)
            .tool(ReadOnly, "Detect a Composer Pro remote-support session on this computer (its 10.123.x.y relay adapter) \
        and return the local address a controller is reachable at through it. Read-only: inspects this machine's \
        network interfaces and probes the Director port with a plain TCP connect. Add a reported director_addr as a \
        Director to connect through the session as a standard client."),
        run!(|_app, _via| actions::detect_sidecar().await),
    );
    r.add(
        Def::<ReachArgs>::new("check_reach")
            .ui_defaults(Site)
            .server_args(&["host"])
            .tool(ReadOnly, "Check which of a controller's services answer from here over the current network path: \
        Director (5021 or the given port), the web API (443) and the system manager (5810). Use it for a controller \
        reached through a path to its site (site VPN, WireGuard or Tailscale route, SSH or port forward, Composer \
        remote session) before connecting, or when a connection fails, to tell a path that's down from one that \
        forwards only some ports. Give host (and web_api_addr for a forwarded Director), or a saved director. Plain \
        TCP connects only: no TLS, no certificate, nothing written, no remote session opened.")
            .summary(|a| a.host.clone().or_else(|| a.director.clone()).unwrap_or_default()),
        run!(|app, a, _via| actions::check_reach(&app, a).await),
    );
    r.bare(
        Def::bare("relay_status")
            .ui(Server)
            .tool(ReadOnly, "openComposer's own relay (an OpenVPN server the dealer runs, not Control4's remote access): \
        where controllers dial it, which Directors are enrolled, whether each is connected, and its tunnel address, \
        which is what to connect to. Reads the relay folder only."),
        run!(|app, _via| actions::relay_status(&app)),
    );
    r.add_ui(
        Def::<RelayInitArgs>::new("relay_init")
            .ui(Server)
            .does(Writes),
        run!(|app, a, _via| actions::relay_init(&app, a)),
    );
    r.add(
        Def::<RelayDirectorArgs>::new("relay_enrol")
            .ui_defaults(Server)
            .tool(Writes, "Enrol a controller in openComposer's relay (needs approval): installs a separate OpenVPN \
        client on it, over openComposer's SSH key from Set up access, that keeps a tunnel open to the dealer's relay, so \
        the controller is reachable from the relay's side with no port forward. Leaves Control4's remote access alone. \
        Run it while the controller is reachable (on its LAN or another path); then relay_status gives its address.")
            .summary(|a| a.director.clone().unwrap_or_default()),
        run!(|app, a, via| actions::relay_enrol(&app, a, via.source()).await),
    );
    r.add(
        Def::<RelayDirectorArgs>::new("relay_unenrol")
            .ui_defaults(Server)
            .tool(Destructive, "Take a controller out of openComposer's relay (needs approval): removes its OpenVPN client \
        and has the relay refuse its certificate.")
            .summary(|a| a.director.clone().unwrap_or_default()),
        run!(|app, a, via| actions::relay_unenrol(&app, a, via.source()).await),
    );
    r.add(
        Def::<ZigbeeArgs>::new("zigbee")
            .ui(Site)
            .tool(ReadOnly, "One raw Zigbee answer from a controller's zserver: server, mesh, nodes or zaps, as the \
        controller's XML turned into JSON (ids are EUI-64s as little-endian decimal; zigbee_overview decodes them). \
        `server` picks the controller (device id; default the Director's own). Keys are blanked. To manage the mesh \
        (permit-join to pair, remove a node, flash an access point) propose a zigbee_control op whose iddevice is \
        that server. Permit-join only opens the mesh, for up to 254 seconds: ask the user to press the device's own \
        pairing buttons in that time, since nothing joins without it. To pair a joined device to its driver use add_network_binding type 3.")
            .summary(|a| format!("{:?}{}", a.query, a.server.map(|id| format!(" @{id}")).unwrap_or_default())),
        run!(|app, a, _via| actions::zigbee(&app, a).await),
    );
    r.add(
        Def::<ZigbeeOverviewArgs>::new("zigbee_overview")
            .ui_defaults(Site)
            .tool(ReadOnly, "Every Zigbee mesh in the project: one per controller that runs a Zigbee server. For each: \
        the server's state, channel and PAN ids, its access points, and its nodes with the project device bound to \
        each (by Zigbee address), firmware, online state, signal (RSSI/LQI), counters, failure and reboot rates, \
        and a health verdict with reasons; plus project devices whose Zigbee address no mesh reports. Start here \
        for any Zigbee question. Never includes the mesh keys.")
            .summary(|a| a.server.map(|id| id.to_string()).unwrap_or_default()),
        run!(|app, a, _via| actions::zigbee_overview(&app, a).await),
    );
    r.add(
        Def::<DriverSearchArgs>::new("search_drivers")
            .ui_defaults(Site)
            .tool(ReadOnly, "Search for a driver across Control4's online database (~25k drivers) and the open \
        registry (Open C4 Drivers) at once, by text; or by SDDP search type (Control4 only). Returns `drivers` \
        with each result's `source` (control4 | openc4drivers) and `install_from` token to pass to \
        install_driver/add_driver (`online` for Control4, `registry:<id>` for the registry), plus file names, \
        proxies, and for registry drivers the GitHub `repo_url`, `issues_url`, `releases_url` and star count. For a registry driver's full \
        details, version history and bundled docs, call registry_driver with its id.")
            .summary(|a| format!("“{}” {:?}", a.text, a.search_type)),
        run!(|app, a, _via| actions::search_drivers(&app, a).await),
    );
    r.add(
        Def::<crate::service_status::StatusArgs>::new("service_status")
            .ui_defaults(Site)
            .tool(ReadOnly, "Snap One service status: what Snap One's public status page reports about its cloud \
        services. `summary` lists the components that aren't operational, open incidents and maintenance; with \
        `area` (drivers, updates, remote, account), `notes` says in sentences what affects that area. Use it when the \
        driver database, a driver download or an OS update fails. `available` false: the page couldn't be read; \
        `enabled` false: turned off in Settings. Cached for five minutes."),
        run!(|app, a, _via| crate::service_status::status(&app, a).await),
    );
    r.add(
        Def::<RegistryDriverArgs>::new("registry_driver")
            .ui_defaults(Site)
            .tool(ReadOnly, "Full record of one Open C4 Drivers registry driver, by its id (from a search_drivers \
        result): version history (each with release notes and a download), what it works with and requires, the \
        bundled documentation (HTML/text), and its GitHub `repo_url`, `issues_url` and `releases_url`. Install it with \
        install_driver/add_driver using from `registry:<id>` (or `registry:<id>@<tag>` for a specific release).")
            .summary(|a| a.id.clone()),
        run!(|app, a, _via| actions::registry_driver(&app, a).await),
    );
    r.bare(
        Def::bare("list_backups")
            .ui(Site)
            .tool(ReadOnly, "Backups (.c4p) in openComposer's library, including restore points taken before each approved change."),
        // A directory walk and file reads: off the async runtime.
        run!(|app, _via| Ok(crate::scope::blocking(move || actions::list_backups(&app)).await)),
    );
    r.add(
        Def::<BackupArgs>::new("backup_project")
            .ui_defaults(Site)
            .logged()
            .tool(ReadOnly, "Save the live project to the backup library as a .c4p (only reads). It holds the project, \
        the driver files and custom wallpapers (web API), and the media database (mm.db), identity database \
        (identity.db), images and announcements, copied over SSH when openComposer can log in as root (its key from a \
        takeover, or the stock login on OS 4.1 and older). `extras_notes` says what was left out and why. \
        With zwave_memory, the controller first saves its Z-Wave memory, as Composer's full backup does (one approval; \
        the memory stays on the controller; untested)."),
        run!(|app, a, via| actions::backup_now(&app, a, via.source()).await),
    );
    r.add(
        Def::<ZwaveArgs>::new("zwave")
            .ui_defaults(Site)
            .tool(ReadOnly, "Z-Wave, as Composer's Z-Wave view shows it: the Z-Wave agent's controllers (status, whether \
        Z-Wave is enabled, mesh id, node count, S2), whether the mesh can be changed and why not, the nodes bound to \
        project devices, what the agent pushed lately (each with what it means) and what it is waiting for (an S2 PIN, or \
        whether to restore a saved network). Changes nothing. Untested: no controller with Z-Wave has answered it."),
        run!(|app, a, _via| actions::zwave(&app, a).await),
    );
    r.add(
        Def::<ZwaveControlArgs>::new("zwave_control")
            .ui(Site)
            .logged()
            .tool(Destructive, "Change the Z-Wave mesh through the Z-Wave agent, one approval each: action = \
        {zwave: add_to_mesh, operation: enter|abort} (include a device), {zwave: remove_from_mesh, operation: enter|abort} \
        (exclude one), {zwave: add_dsk, pin, remainder} (the 5-digit S2 PIN printed on the device, while zwave says it is \
        waiting for one; remainder as zwave shows it), {zwave: remove_failed, node} (a failed node no device uses; it must be \
        factory reset to join again), {zwave: neighbor_update, node}, {zwave: manage_nvm, operation: save|restore} (the \
        controller's Z-Wave memory) or {zwave: authorize_nvm, restore} (answer the agent's restore question). Returns the \
        agent's answers. Bind a joined node to its device with zwave_bind. Untested on a controller with Z-Wave.")
            .summary(|a| a.action.command().to_string()),
        run!(|app, a, via| actions::zwave_control(&app, a, via.source()).await),
    );
    r.add(
        Def::<ZwaveBindArgs>::new("zwave_bind")
            .ui(Site)
            .logged()
            .tool(Writes, "Bind a Z-Wave node (its address from zwave or network_status) to a project device, as Composer's \
        identify does: a network binding of address type 8. One approval. A node already bound is refused. Untested.")
            .summary(|a| format!("#{} {}", a.device, a.node)),
        run!(|app, a, via| actions::zwave_bind(&app, a, via.source()).await),
    );
    r.add(
        Def::<DiagnosticsIgnoreArgs>::new("diagnostics_ignore")
            .ui(Site)
            .logged()
            .tool(Writes, "Leave devices out of Composer's diagnostics pages (Network, Zigbee Health), or put them back \
        (ignore false). The list is Composer's own project variable CP-DiagnosticsIgnoredDevices; network_status and \
        zigbee_overview show it. One approval.")
            .summary(|a| format!("{:?} {}", a.devices, a.ignore)),
        run!(|app, a, via| actions::diagnostics_ignore(&app, a, via.source()).await),
    );
    r.add(
        Def::<ResetZigbeeCountersArgs>::new("reset_zigbee_counters")
            .ui_defaults(Site)
            .logged()
            .tool(Destructive, "Zero a Zigbee server's node health counters (reboots, outbound and inbound route failures), as \
        Composer's Zigbee Health page does. One approval. Untested on a controller."),
        run!(|app, a, via| actions::reset_zigbee_counters(&app, a, via.source()).await),
    );
    r.add(
        Def::<CompareArgs>::new("compare_projects")
            .ui(Site)
            .tool(ReadOnly, "Semantic diff with counts by change type and possible matches across changed IDs. Use summary_only for a short investigation. Sources: `live`, `live:<director>` or `backup:<file>`.")
            .summary(|a| format!("{} → {}", a.from, a.to)),
        run!(|app, a, _via| actions::compare(&app, a).await),
    );
    r.add(
        Def::<ReadArgs>::new("director_read")
            .ui(Site)
            .tool(ReadOnly, "Call any read-only Director method (Get*/Is*) directly, for data the other tools don't cover.")
            .summary(|a| a.method.clone()),
        run!(|app, a, _via| actions::director_read(&app, a).await),
    );
    r.add(
        Def::<ProposeArgs>::new("propose_changes")
            .ui(Site)
            .logged()
            .tool(Destructive, "Change the project. Give an ordered list of ops (add_device, add_room, add_location (site/building/floor), remove_item, rename_item, \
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
        (passwords and codes are never shown back), add_agent {kind, name} for a built-in, add_driver_agent {driver, name, from_library?} for a DriverWorks agent (use agent_catalog, one of each per project), keypad_button {keypad (the keypad's proxy), change: {action: add, button (top slot, 0 = top), name, slots 1-3, led_behavior?, on_color?, off_color?} | \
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
        project diff and approves or declines; this call waits for that and returns what happened, including new item ids.")
            .summary(|a| format!("{} change(s)", a.ops.len())),
        run!(|app, a, via| actions::propose(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::run_programming::RunProgrammingArgs>::new("run_programming")
            .ui(Site)
            .logged()
            .tool(Destructive, "Run programming now, as if its event had fired: one line (`line`, a command) or the whole \
        script of an event (device + event, from get_programming). It really moves the devices the script names, so \
        say so before running it. openComposer runs it itself, one command after another (Director has no call that \
        runs a script): Delays wait, comments and switched-off lines are skipped, Stop ends the run. A script with \
        If/While, a variable being set, a parameter taken from a variable, or more than 120 s of delays is refused \
        with the line named and nothing is sent; run its lines one at a time instead. On an Approve controller it \
        waits for the user's approval card. Returns each step and whether it was sent; the run stops at the first \
        command a driver refuses.")
            .summary(|a| match a.line {
                Some(l) => format!("#{} event {} line {l}", a.device, a.event),
                None => format!("#{} event {}", a.device, a.event),
            }),
        run!(|app, a, via| crate::run_programming::run_programming(&app, a, via.source()).await),
    );
    r.add(
        Def::<LoadBackupArgs>::new("load_backup")
            .ui(Site)
            .logged()
            .tool(Destructive, "Replace the Director's whole project with a backup from the library (Composer's Load Project). \
        Custom wallpapers in the backup that the controller lacks go back in the same approval. The media and identity \
        databases, images and announcements are not put back (listed in `not_restored`). Needs approval; a restore \
        point of the current project is saved first.")
            .summary(|a| a.backup.clone()),
        run!(|app, a, via| actions::load_backup(&app, a, via.source()).await),
    );
    r.add(
        Def::<UndoArgs>::new("undo_change")
            .ui(Site)
            .logged()
            .tool(Destructive, "Undo a change that was applied (by approval_id from its result): proposes the changes that \
        take the project back, which the user approves like any change. Removed items and programming lines, \
        commands and driver installs can't be undone this way; the result says what wasn't put back \
        (load_backup with the change's restore_point covers those).")
            .summary(|a| a.approval_id.clone()),
        run!(|app, a, via| actions::undo_change(&app, a, via.source()).await),
    );
    r.add(
        Def::<ExportScenesArgs>::new("export_scenes")
            .ui_defaults(Site)
            .logged()
            .server_args(&["path"])
            .tool(ReadOnly, "Export Advanced Lighting scenes (all, or those named) as a file: each scene's lights by room \
        and name with their steps, so import_scenes can bring them into this or another project.")
            .summary(|a| format!("{} scene(s)", a.scenes.len())),
        run!(|app, mut a, via| {
            if via.is_mcp() {
                a.path = None; // MCP clients get the file back; only the app's Save dialog writes to disk.
            }
            actions::export_scenes(&app, a).await
        }),
    );
    r.add(
        Def::<ImportScenesArgs>::new("import_scenes")
            .ui(Site)
            .logged()
            .server_args(&["path"])
            .tool(Writes, "Import Advanced Lighting scenes from a file export_scenes made (from this or another \
        project), as one approval: scenes that don't exist are added, ones that do (by name) get the file's \
        lights. Lights are matched by room and name; the result lists any that weren't found.")
            .summary(|a| a.file.as_ref().map(|f| format!("{} scene(s)", f.scenes.len())).unwrap_or_default()),
        run!(|app, mut a, via| {
            if via.is_mcp() {
                a.path = None; // the file comes in the call; only the app's Open dialog reads from disk.
            }
            actions::import_scenes(&app, a, via.source()).await
        }),
    );
    // A proposal PDF on the server, and a plan written next to it.
    // Boxed: these futures are large, and the match holds the largest arm inline.
    r.add(
        Def::<crate::proposal::PlanFromProposalArgs>::new("plan_from_proposal")
            .ui(Server)
            .tool(ReadOnly, "Read an installer's proposal or quote PDF (an equipment list by room) into a draft \
        project plan: rooms, each item's maker, model, quantity, kind and keypad buttons, the driver matched to it \
        from the controller, the driver library, Control4's database and Open C4 Drivers with a confidence (high, \
        medium, low, none; items with no driver are `unmatched`), and suggested connections (sources to the \
        receiver or TV, the receiver to the TV, amplifier outputs to rooms), none accepted. Speakers, mounts, \
        cable, labour and the controller are skipped. agent=true has the in-app agent read the text instead of \
        the built-in reader. Reads only. Edit the plan (driver, name, quantity, skip, room names, accepted) and \
        pass it to load_plan.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| crate::proposal::plan_from_proposal(&app, a).await),
    );
    r.add_ui(
        Def::<crate::proposal::MatchPlanArgs>::new("match_plan")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::proposal::match_plan(&app, a).await),
    );
    r.add(
        Def::<crate::proposal::LoadPlanArgs>::new("load_plan")
            .ui(Site)
            .logged()
            .tool(Destructive, "Propose loading a plan from plan_from_proposal: one approval card for its rooms and \
        devices (and any driver files the controller lacks), then, once they exist, one for the connections whose \
        `accepted` is true, wired to the drivers' real ports. Items that are skipped or have no driver aren't \
        added. mode `add` (default) adds to the current project and reuses rooms that exist by name; mode `new` \
        takes a full backup, clears the project on a card of its own (confirm = the project's name, when it has \
        rooms) and builds the plan in it. Answers with each card's outcome and the connections that couldn't be \
        matched to ports.")
            .summary(|a| format!("{} from {}", if a.mode == crate::proposal::LoadMode::New { "new project" } else { "add" }, a.plan.source)),
        run!(|app, a, via| crate::proposal::load_plan(&app, a, via.source()).await),
    );
    r.add_ui(
        Def::<crate::proposal::ExportPlanArgs>::new("export_plan")
            .ui(Server)
            .logged()
            .does(Writes),
        run!(|_app, a, _via| crate::proposal::export_plan(a)),
    );
    r.add(
        Def::<DriverSwapArgs>::new("plan_driver_swap")
            .ui(Site)
            .tool(ReadOnly, "Plan replacing one device with another that runs a different driver (an IR .c4i \
        with an IP .c4z, one maker's driver with another's): how each wired connection maps across, by \
        meaning rather than id, with a confidence and reason; settings that carry; the names; programming \
        lines that name the old device (not moved; plan_repoint_programming moves them afterwards when the two \
        share a proxy type). Add the new device to the same room first (add_driver). \
        Read-only; apply_driver_swap proposes it.")
            .summary(|a| format!("{} -> {}", a.old, a.new)),
        run!(|app, a, _via| actions::plan_driver_swap(&app, a).await),
    );
    r.add(
        Def::<DriverSwapArgs>::new("apply_driver_swap")
            .ui(Site)
            .logged()
            .tool(Writes, "Propose a driver swap as one approval: unwire the old device, wire the new one the \
        way plan_driver_swap mapped it (with any overrides), carry matching settings, give the new device \
        the old one's name and rename the old one \"(old)\". The old device stays in the project.")
            .summary(|a| format!("{} -> {}", a.old, a.new)),
        run!(|app, a, via| actions::apply_driver_swap(&app, a, via.source()).await),
    );
    r.add(
        Def::<RepointArgs>::new("plan_repoint_programming")
            .ui(Site)
            .tool(ReadOnly, "Plan re-pointing programming from one device to another of the same type (same driver \
        or proxy, e.g. two light_v2 dimmers): every line that acts on `from` or its proxies (commands, If and While \
        tests, AND/OR parts, lines that set, copy or test its variables) with the event it sits under, its text now \
        and after, or why it stays (the new device lacks that command, test or variable; the line only names the \
        device as a value). Refused when the two share no type. Leave `to` out to list the devices that share a \
        type with `from` (`candidates`). The old device's own events keep their scripts. Read-only; \
        repoint_programming proposes it.")
            .summary(|a| match a.to {
                Some(to) => format!("{} -> {to}", a.from),
                None => format!("{} -> ?", a.from),
            }),
        run!(|app, a, _via| actions::plan_repoint_programming(&app, a).await),
    );
    r.add(
        Def::<RepointArgs>::new("repoint_programming")
            .ui(Site)
            .logged()
            .tool(Writes, "Propose re-pointing programming from one device to another of the same type, as \
        plan_repoint_programming plans it, as one approval: each line changes in place (same id, place, nesting \
        and enabled state) and undo_change puts every line back. Lines that can't move stay as they are and are \
        listed under `skipped`.")
            .summary(|a| format!("{} -> {}", a.from, a.to.unwrap_or_default())),
        run!(|app, a, via| actions::repoint_programming(&app, a, via.source()).await),
    );
    r.add(
        Def::<ClearProjectArgs>::new("clear_project")
            .ui_defaults(Site)
            .logged()
            .tool(Destructive, "Empty the whole project, as Composer's Clear Project does: every room, device, connection \
        and line of programming goes. One approval; a restore point is taken first, and load_backup with it puts \
        everything back. Take a backup_project first."),
        run!(|app, a, via| actions::clear_project(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::migration::MigrationArgs>::new("plan_migration")
            .ui(Site)
            .tool(ReadOnly, "Plan moving a project to another controller (an upgrade such as an HC-800 to an EA-5 or \
        CORE, or a replacement). source: live, live:<director> or backup:<file>; target: a saved Director. Returns \
        the OS check (a target on an older OS is refused), whether the target's project must be confirmed by \
        name, the controller swap, every wired controller port and where it goes (status same, moved, check or \
        reassign, with options and a suggestion), identities and addresses rebound, custom drivers to upload, \
        channel lists to copy, the checklist of what doesn't move (Zigbee, Z-Wave, licences, account, remote \
        access, touch screens) and the steps. Pass ports {old id: new id or null} to change the mapping. \
        Read-only; apply_migration does it.")
            .summary(|a| format!("{} -> {}", a.source, a.target)),
        run!(|app, a, _via| crate::migration::plan_migration(&app, a).await),
    );
    r.add(
        Def::<crate::migration::MigrationArgs>::new("apply_migration")
            .ui(Site)
            .logged()
            .tool(Destructive, "Move a project to another controller as plan_migration planned it (same arguments; give \
        confirm = the target's name when its project isn't empty). Backs the target up first, then one approval \
        covers the whole move: upload custom drivers, Clear Project and load the project, add the new controller \
        device, move the wiring and identity onto it, copy channel lists, Refresh Navigators. Stops at the first \
        step that fails; `undo` names the target's backup, which load_backup puts back. Returns the steps, what \
        didn't survive the load, and a printable summary.")
            .summary(|a| format!("{} -> {}", a.source, a.target)),
        run!(|app, a, via| crate::migration::apply_migration(&app, a, via.source()).await),
    );
    r.add(
        Def::<DriverArgs>::new("driver_status")
            .ui(Site)
            .tool(ReadOnly, "Whether a driver file (e.g. roku.c4z) is on the controller, with its version and details. \
        For isAgent files, check agent_catalog to see whether the project has an instance.")
            .summary(|a| a.filename.clone()),
        run!(|app, a, _via| actions::driver_status(&app, a).await),
    );
    r.add(
        Def::<InstallDriverArgs>::new("install_driver")
            .ui(Site)
            .logged()
            .tool(Writes, "Install a driver or DriverWorks agent file on the controller. This only stages the file. \
        To create an agent, use agent_catalog then propose_changes with add_driver_agent. The file comes from \
        `path:<absolute path>`, `backup:<library file>`, `director:<another Director>`, `online` (Control4's \
        driver database, checksum verified, as Composer downloads a driver) or `registry:<id>` (the Open C4 \
        Drivers registry, checksum verified; id from search_drivers). Needs approval.")
            .summary(|a| format!("{} from {}", a.filename, a.from)),
        run!(|app, a, via| actions::install_driver(&app, a, via.source()).await),
    );
    r.add(
        Def::<UpdateDriverArgs>::new("update_driver")
            .ui(Site)
            .logged()
            .tool(Destructive, "Update a driver or DriverWorks agent file in place. Existing project items keep their ids. \
        For a new agent, check agent_catalog separately to add the project instance. \
        The controller's Driver Update agent is asked first; if versions are equal or older nothing happens unless force=true. \
        The file comes from `path:<absolute path>`, `backup:<library file>`, `director:<another Director>`, \
        `online` (Control4's driver database, checksum verified) or `registry:<id>` (the Open C4 Drivers \
        registry, checksum verified). Needs approval \
        (a restore point is made). Returns the agent's evaluation and the installed version a few seconds later; with \
        wait_secs it waits through any Director restart until every device running the file (and `also` files) reports \
        the new version, and returns them.")
            .summary(|a| format!("{} from {}", a.filename, a.from)),
        run!(|app, a, via| actions::update_driver(&app, a, via.source()).await),
    );
    r.add(
        Def::<DirectorArg>::new("check_driver_updates")
            .ui_defaults(Site)
            .tool(ReadOnly, "Check every driver the project's devices run for a newer version in Control4's driver \
        database and the Open C4 Drivers registry. Lists each update with the current and newest version, the source, \
        the `from` to update it with, the devices using it and whether it can be updated in place (.c4z). Changes nothing."),
        run!(|app, a, _via| actions::check_driver_updates(&app, a).await),
    );
    r.add(
        Def::<UpdateDriversArgs>::new("update_drivers")
            .ui_defaults(Site)
            .logged()
            .tool(Destructive, "Update several drivers in one approval through the controller's Driver Update agent, as \
        update_driver does for one. `drivers` lists {filename, from} (from check_driver_updates); empty updates every \
        driver check_driver_updates finds that can be updated in place. Call it with preview=true first: that fetches \
        and checks each file and lists, per driver, the current and new version, the devices it moves and what is flagged \
        (`restart`: Director restarts; risky ones: `newer_os` needs a newer controller OS, `forced` isn't newer), and changes \
        nothing. Without preview it is one approval card for the whole batch (a restore point is made first); a file that \
        won't upload is left out and the rest carry on. Returns `report`: per driver updated, waiting (devices don't report \
        the new version yet), failed, skipped or not_sent, with why; wait_secs waits up to that long for devices to report. \
        Files the agent refuses, or that aren't newer (unless force), are in `skipped` and left alone.")
            .summary(|a| if a.drivers.is_empty() { "all".to_string() } else { a.drivers.iter().map(|d| d.filename.as_str()).collect::<Vec<_>>().join(", ") }),
        run!(|app, a, via| actions::update_drivers(&app, a, via.source()).await),
    );
    r.add(
        Def::<LuaOutputArgs>::new("lua_output")
            .ui(Site)
            .tool(ReadOnly, "What a driver printed (the Lua output Composer shows) for a device id: lines buffered since \
        openComposer connected (up to 500 per device). Answers at once; pass `seconds` (max 60) to also wait for new \
        lines, which come back with new=true. Optional `contains` filter (any case); pass `after` = an earlier \
        answer's `last_seq` to get only what came since. Most drivers only print with their Debug Mode property on.")
            .summary(|a| format!("#{}", a.iddevice)),
        run!(|app, a, _via| actions::lua_output(&app, a).await),
    );
    r.add(
        Def::<KeypadButtonsArgs>::new("keypad_buttons")
            .ui(Site)
            .tool(ReadOnly, "A keypad's buttons, top first, as Composer's Assembled Keypad shows them: each button's id \
        (its top slot), name, height in slots, LED behavior, colors and the BUTTON_LINK connection other drivers' \
        button links wire to. `keypad` is the keypad's proxy (get_item on the keypad → children). Change buttons \
        with propose_changes op keypad_button.")
            .summary(|a| format!("#{}", a.keypad)),
        run!(|app, a, _via| actions::keypad_buttons(&app, a).await),
    );
    r.add(
        Def::<WatchVariablesArgs>::new("watch_variables")
            .ui(Site)
            .tool(ReadOnly, "Variable changes in the order Director reported them, for devices you name (device, \
        proxy or room ids; empty = every device, without names): what is buffered since openComposer connected (up \
        to 500 per device) plus what arrives within `seconds` (max 60), marked new=true. To see what a command \
        changed, read once for `last_seq`, send the command, then read with `after` set to it. Optional `variable` \
        filters by name (any case). For current values use get_variables.")
            .summary(|a| format!("{:?}", a.devices)),
        run!(|app, a, _via| actions::watch_variables(&app, a).await),
    );
    r.add(
        Def::<crate::event_feed::EventFeedArgs>::new("event_feed")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::event_feed::event_feed(&app, a).await),
    );
    r.add(
        Def::<crate::event_feed::CaptureEventsArgs>::new("capture_events")
            .ui_defaults(Site)
            .tool(ReadOnly, "Listen to the house for `seconds` (default 10, max 60) and return what Director pushed: variable \
        changes, driver output, driver and proxy data, and devices going online or offline, each with its device, room, a \
        one-line `summary` and the programmed events it may set off or that use the variable. Director doesn't report \
        programming events firing, so press a button or run a scene during the capture to see what it changes; a driver \
        with driver_event_tap on also shows each event it fires (`fired`). Filters: `devices` (a device matches its \
        proxies, a room everything in it), `rooms`, `types` (event, variable, output, data, network, other), `contains`. Stops at `max` matches (default 200, max 1000); pass `after` = an earlier \
        answer's `last_seq` to include what came since then.")
            .summary(|a| format!("{}s", a.seconds.unwrap_or(10).min(60))),
        run!(|app, a, _via| crate::event_feed::capture_events(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("controller_drivers")
            .ui_defaults(Site)
            .tool(ReadOnly, "Driver files installed on the controller (manufacturer, model, version, SDDP search types). \
        Use agent_catalog for isAgent files and their project ids."),
        run!(|app, a, _via| actions::controller_drivers(&app, a).await),
    );
    r.add(
        Def::<DownloadLogsArgs>::new("download_logs")
            .ui_defaults(Site)
            .logged()
            .server_args(&["path"])
            .tool(ReadOnly, "Download a controller snapshot: a zip of its logs (director.log, driver_debug.log, broker.log and their \
        rotated copies), the file Composer's Tools > Device Logs > Download saves. Logs in RAM are lost on a reboot, so take it first. \
        The controller builds it on request (about 15-20 s). With `device` (from log_sources), another device's logs instead (a \
        touch screen, a secondary controller): the controller fetches them from that device and passes them on (untested on a \
        touch screen). Saved under logs/ in openComposer's data folder; returns the path."),
        run!(|app, mut a, via| {
            if via.is_mcp() {
                a.path = None; // MCP clients get logs/ in the data folder; only the app's Save dialog picks a path.
            }
            actions::download_logs(&app, a).await
        }),
    );
    r.add(
        Def::<OsUpdatesArgs>::new("os_updates")
            .ui_defaults(Site)
            .tool(ReadOnly, "The system's controllers and touch screens with their OS versions and update state, the \
        controller OS releases Control4's update catalogs offer, and which devices each would update. Read-only.")
            .summary(|a| a.release.clone().unwrap_or_default()),
        run!(|app, a, _via| actions::os_updates(&app, a).await),
    );
    r.add(
        Def::<StartOsUpdateArgs>::new("start_os_update")
            .ui(Site)
            .logged()
            .tool(Destructive, "Install a controller OS release from os_updates' `available` on every device not already on \
        it, as Composer's Update Manager does. Needs approval; the devices download it, update and restart, and \
        can't be taken back to the old version from here. Returns once the agent accepts or refuses it.")
            .summary(|a| a.release.clone()),
        run!(|app, a, via| actions::start_os_update(&app, a, via.source()).await),
    );
    r.add(
        Def::<OsUpdateCheckArgs>::new("os_update_check")
            .ui(Site)
            .tool(ReadOnly, "Before start_os_update: ask the controller's Update Manager agent whether the system can move to \
        `release` (from os_updates' `available`), as Composer does. Returns can_update, each check it ran, and the drivers \
        the release doesn't allow, with their devices. Changes nothing. Untested: no controller has answered it yet, so \
        `answered: false` can mean the controller doesn't know the question.")
            .summary(|a| a.release.clone()),
        run!(|app, a, _via| actions::os_update_check(&app, a).await),
    );
    r.add(
        Def::<CancelOsUpdateArgs>::new("cancel_os_update")
            .ui_defaults(Site)
            .logged()
            .tool(Writes, "Cancel an OS update that is waiting to start (Composer's Update Manager Cancel). Needs \
        approval. Untested on a controller."),
        run!(|app, a, via| actions::cancel_os_update(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::os_update::OsUpdateStatusArgs>::new("os_update_status")
            .ui(Site)
            .tool(ReadOnly, "Where an OS update stands: every device the controller's Update Manager agent updates \
        (controllers, touch screens, remotes) by name, kind, model, version, online, state (Idle, Downloading, Updating, \
        Failed, Complete, Rebooting…) and percent done, plus the agent's state (idle, updating, pending), packages \
        fetched and installed, and its messages. Touch screen and remote firmware comes with the system update \
        (start_os_update); there's no separate install. `ask` false only reads what the agent pushed since (for \
        following an update). Read-only. Checked on a 3.3.3 controller while idle; progress during an update is untested."),
        run!(|app, a, _via| crate::os_update::os_update_status(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("log_sources")
            .ui_defaults(Site)
            .tool(ReadOnly, "The devices download_logs can fetch logs from: the controller, and every controller and touch \
        screen identified in the project, with its address, system-manager id and whether it's online."),
        run!(|app, a, _via| actions::device_log_sources(&app, a).await),
    );
    r.add(
        Def::<MediaChannelsArgs>::new("media_channels")
            .ui(Site)
            .tool(ReadOnly, "A tuner's channel list (AM/FM radio, cable, satellite or UHF/VHF TV), as Composer's Media > \
        Channels shows it: each channel's id, number (`channel`), name, genre, description and kind (audio = stations, \
        video = TV channels), from Director's media database. `device` is the tuner, or a device whose only proxy is one; \
        get_item says `channels` for items that keep a list. Change it with propose_changes op media_channel.")
            .summary(|a| format!("#{}", a.device)),
        run!(|app, a, _via| actions::media_channels(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("media_scan_settings")
            .ui_defaults(Site)
            .tool(ReadOnly, "The controller's digital-media scan settings (Composer's Media > Scanning): when it scans, \
        which storage devices, file extensions and options, plus the storage devices it could scan. Change them, scan now \
        or stop with propose_changes op media_scan. Untested on a controller (a Virtual Director doesn't serve it)."),
        run!(|app, a, _via| actions::media_scan_settings(&app, a).await),
    );
    r.add(
        Def::<LogLevelArgs>::new("log_level")
            .ui_defaults(Site)
            .logged()
            .tool(Writes, "The controller's log levels, as Composer's controller Logging tab shows them: every logger \
        (name, type, level, set or defaulted, destination), or one `logger`'s rows. With `level`, sets that logger \
        (needs approval; takes effect at once, changes no project data). `director` is Director's log; \
        `driver_debug_nl` is drivers' debug output. Trace makes Director's log roll over within minutes.")
            .summary(|a| format!("{} {}", a.logger.clone().unwrap_or_default(), a.level.clone().unwrap_or_default()).trim().to_string()),
        run!(|app, a, via| actions::log_level(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::reports::ReportArgs>::new("project_report")
            .ui(Site)
            .tool(ReadOnly, "A printable report of the project, as Composer Pro's Reports: kind = connections (every \
        device's inputs and outputs and what each is wired to, by room, plus network addresses), programming (every \
        programmed event with its script), lighting (loads, keypad buttons with names and LED colours, the keycap \
        engraving list, scenes), system (controllers, OS version, devices and drivers with versions, Zigbee, agents) \
        or homeowner (a guide for the people who live there, in plain words: room by room what's there and what each \
        keypad button does, then lighting scenes and schedules). \
        format = markdown (default) or csv (every table, or one by `table` id, e.g. engraving for a keycap order). \
        Reads only.")
            .summary(|a| format!("{:?} {:?}", a.kind, a.format)),
        run!(|app, a, _via| crate::reports::project_report(&app, a).await),
    );
    r.add(
        Def::<crate::media_grid::MediaGridArgs>::new("media_grid")
            .ui(Site)
            .tool(ReadOnly, "Every room against every Watch and Listen source in the house: whether the room can play it, \
        and if not, why (no end-point, no connection path and how far the signal goes, the room hides it, or the \
        controller doesn't offer it). Paths come from the project's connections; when the controller's web API answers, \
        its own menus confirm each cell (`from`). format = text (default: per room, what plays, what's hidden and the \
        gaps with reasons), csv (one menu as a matrix, `menu` = watch or listen) or json (every cell). Read-only.")
            .summary(|a| format!("{:?}", a.format)),
        run!(|app, a, _via| crate::media_grid::media_grid(&app, a).await),
    );
    r.add(
        Def::<PropertyFromFileArgs>::new("set_property_from_file")
            .tool(Destructive, "Set a driver property to a secret (a token, a password) read from a private file \
        (absolute path, mode 0600, optionally one JSON string field), so the value is never typed into a call or \
        shown in a reply. Approved like set_property.")
            .summary(|a| format!("{} on #{}", a.name, a.device)),
        run!(|app, a, via| actions::set_property_from_file(&app, a, via.source()).await),
    );
    r.add(
        Def::<DeviceReadArgs>::new("device_read")
            .tool(ReadOnly, "Read a device/room/proxy with a GET_*/IS_* command and get its reply. This is how Composer \
        browses a room's audio media (GET_AUDIO_MEDIA, to find and play a station into a room) or reads live \
        settings (GET_VOLUME_LEVEL, IS_MUTED). Read-only, no approval. Non-read commands go through send_command.")
            .summary(|a| format!("{} → #{}", a.command, a.device)),
        run!(|app, a, _via| {
            let mut v = actions::device_read(&app, a).await?;
            // A camera proxy's GET_PROPERTIES carries its password; keep it from the assistant.
            crate::cameras::hide_passwords(&mut v);
            Ok(v)
        }),
    );
    r.add(
        Def::<crate::system::SystemArgs>::new("controller_system")
            .ui_defaults(Site)
            .tool(ReadOnly, "Read controller details. Use `maintenance` for secondary reboot operations to pass to propose_changes individually or together, and `recovery` for reboot progress during disconnect. Other parts: `overview` (default: model, \
        OS version, clock, load, memory, disks, services and the busiest processes), `live` (load, memory, every \
        process with its memory and CPU), `about`, `services` (boot state, possible symptom and restart impact for each installed service), \
        `system` (disks, interfaces, sockets, process details, installed packages, kernel log), `timezones`, or \
        `logs` (loggers and log files). Use `driver_memory` for driver growth trends from a log snapshot (can take a minute), with memory \
        totals, shares and 14-day history per category and per room (`group`: `category` or `room` for one). Reads only.")
            .summary(|a| a.part.clone().unwrap_or_default()),
        run!(|app, a, _via| crate::system::controller_system(&app, a).await),
    );
    r.add(
        Def::<crate::system::ControllerActionArgs>::new("controller_action")
            .ui(Site)
            .logged()
            .tool(Destructive, "Ask the controller's system manager to start, stop, restart, pause or continue a service, \
        set the clock from its time server, change the time zone, or restart the controller. Needs approval; \
        changes no project data and can't be undone from here. A stopped service stays stopped, boot included, \
        until started. Stopping director stops the project; restarting mosquitto can leave Zigbee off until the \
        controller restarts; pausing freezes a service in place. A controller restart takes it away for a few minutes.")
            .summary(|a| a.change.describe()),
        run!(|app, a, via| crate::system::controller_action(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::system::NetTestArgs>::new("controller_net_test")
            .ui_defaults(Site)
            .tool(ReadOnly, "Whether the controller itself can reach a host (and TCP port), in its own words. With no \
        host it checks its own default targets. Changes nothing.")
            .summary(|a| a.host.clone().unwrap_or_default()),
        run!(|app, a, _via| crate::system::controller_net_test(&app, a).await),
    );
    r.add(
        Def::<crate::files::ListFilesArgs>::new("list_controller_files")
            .ui_defaults(Site)
            .tool(ReadOnly, "List a folder on the controller (default `/`): names, kinds (file, folder, link), sizes, \
        modes, owners and link targets, over openComposer's SSH key. Reads only.")
            .summary(|a| a.path.clone().unwrap_or_else(|| "/".into())),
        run!(|app, a, _via| crate::files::list_controller_files(&app, a).await),
    );
    r.add(
        Def::<crate::files::ReadFileArgs>::new("read_controller_file")
            .ui(Site)
            .tool(ReadOnly, "Read a text file on the controller, up to `max_bytes` (default 64 KB, at most 1 MB). Binary \
        files come back as their size only; download them instead. Reads only.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| crate::files::read_controller_file(&app, a).await),
    );
    r.add(
        Def::<crate::files::DownloadFileArgs>::new("download_controller_file")
            .ui(Server)
            .logged()
            .tool(Writes, "Save a file from the controller on this computer at `to` (a file path, or a folder to save it \
        in). A folder comes as a .tar.gz. Changes nothing on the controller.")
            .summary(|a| format!("{} → {}", a.path, a.to)),
        run!(|app, a, _via| crate::files::download_controller_file(&app, a).await),
    );
    r.add(
        Def::<crate::files::ChangeFileArgs>::new("change_controller_file")
            .ui(Site)
            .logged()
            .tool(Destructive, "Change a file on the controller (needs approval like any change): `write` text to a file (new \
        or replacing), `upload` a file from this computer into a folder, `delete` a file or folder, `rename` (or \
        move), or `new_folder`. openComposer keeps a copy of whatever is replaced or deleted, so undo_change puts it \
        back. /dev, /proc, /sys, /boot, the SSH keys and top-level system folders are refused.")
            .summary(|a| format!("{:?}", a.change).chars().take(160).collect()),
        run!(|app, a, via| crate::files::change_controller_file(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::shell::ShellArgs>::new("controller_shell")
            .ui(Site)
            .tool(Destructive, "Run a shell command on the controller as root (its BusyBox `sh`), over openComposer's own SSH key \
        from the takeover, and get stdout, stderr and the exit code. `cwd` runs it in a folder; `timeout_seconds` \
        (default 30) and `max_bytes` (default 64 KB per stream) bound it; `session` runs it in a session from \
        controller_shell_session so `cd` and variables carry over. Plainly read-only commands (ls, cat, head, tail, \
        grep, ps, df, free, uptime, uname, find without -delete/-exec, du, ip/ifconfig listing…, no redirection or \
        `;`) run at once; anything else needs approval on an Approve Director, with the whole command on the card. \
        Commands naming the flash, eMMC or bootloader devices are refused. Prefer the dedicated tools when one fits: \
        controller_system for processes, services and disks, log_level for logging, the file tools for files (their \
        changes can be undone; a shell command can't). Needs the controller taken over from this computer.")
            .logs_itself(),
        run!(|app, a, via| crate::shell::controller_shell(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::shell::SessionArgs>::new("controller_shell_session")
            .ui(Site)
            .tool(Writes, "Open, close or list persistent shell sessions for controller_shell (`action`: open, close or \
        list). A session keeps one `sh` running, so `cd`, variables and functions carry over between commands. No \
        terminal: full-screen programs don't work. Closed after 15 minutes unused; at most 4 at once.")
            .logs_itself(),
        run!(|app, a, via| crate::shell::controller_shell_session(&app, a, via.source()).await),
    );
    r.add_ui(
        Def::<crate::mqtt::WatchArgs>::new("mqtt_watch")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::mqtt::watch(&app, a).await),
    );
    r.add(
        Def::<crate::mqtt::SnapshotArgs>::new("mqtt_snapshot")
            .ui_defaults(Site)
            .tool(ReadOnly, "What the controller's MQTT broker has carried: each topic with its message count, when it \
        was last seen and its latest payloads (JSON pretty-printed, capped at payload_cap characters). Reads the MQTT \
        page's live watch when one runs (`seconds` then limits it to topics seen in that window); otherwise listens \
        on # for `seconds` (default 5). Reads only: it never publishes.")
            .summary(|a| a.filter.clone().unwrap_or_default()),
        run!(|app, a, _via| crate::mqtt::snapshot(&app, a).await),
    );
    r.add(
        Def::<crate::mqtt::SubscribeArgs>::new("mqtt_subscribe")
            .ui_defaults(Site)
            .tool(ReadOnly, "Subscribe to an MQTT topic filter on the controller's broker (`#` everything, `+` one \
        level) and wait up to `seconds` (default 10, at most 60) for messages; returns every topic that carried one \
        (retained messages arrive at once) with its latest payloads. Reads only.")
            .summary(|a| a.filter.clone().unwrap_or_else(|| "#".into())),
        run!(|app, a, _via| crate::mqtt::subscribe(&app, a).await),
    );
    r.add(
        Def::<crate::mqtt::PublishArgs>::new("mqtt_publish")
            .ui(Site)
            .logged()
            .tool(Destructive, "Publish one message on the controller's MQTT broker (needs approval; the card shows the \
        topic, the message and whether it is retained). A sent message can't be taken back, so there is no undo; a \
        retained one stays on the broker until replaced. Look with mqtt_snapshot first.")
            .summary(|a| a.topic.clone()),
        run!(|app, a, via| crate::mqtt::publish(&app, a, via.source()).await),
    );
    // UI only, like the takeover: no assistant tool changes a controller's trust.
    r.add_ui(
        Def::<crate::takeover::HealthArgs>::new("takeover_health")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::takeover::health(&app, a).await),
    );
    r.add_ui(
        Def::<crate::takeover::TrustBrokerArgs>::new("trust_broker")
            .ui_defaults(Site)
            .logged()
            .does(Writes),
        run!(|app, a, via| crate::takeover::trust_broker(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::netscan::ScanArgs>::new("network_scan")
            .ui_defaults(Server)
            .tool(ReadOnly, "Scan this computer's local network beyond SDDP: a gentle TCP connect probe of a few ports \
        on private subnets (default this computer's own; at most a /22 each), the neighbour (ARP) table and an \
        mDNS/Bonjour browse. Each host comes with its IP, MAC and vendor when known, hostname, open ports, mDNS \
        services, SDDP answer, a likely kind (Control4 controller, Sonos speaker, Apple TV…), a control4 flag, and \
        the project devices identified at that address. Options: subnets, ports, rate, mdns, sddp. Discovery only: \
        no logins, nothing sent past a connect. Takes 10-40 s.")
            .summary(|a| a.subnets.join(", ")),
        run!(|app, a, _via| crate::netscan::scan(&app, a).await),
    );
    r.bare(
        Def::bare("network_scan_stop")
            .ui(Server)
            .does(ReadOnly),
        run!(|_app, _via| Ok(crate::netscan::stop())),
    );
    r.add(
        Def::<crate::speedtest::SpeedTestArgs>::new("speed_test")
            .ui_defaults(Site)
            .tool(ReadOnly, "Measure how well this computer reaches the controller and the internet. target \
        `controller`: latency from timed TCP connects to Director's port, and download/upload throughput over \
        openComposer's SSH login (read-only commands: `head -c` from /dev/zero, `wc -c`; nothing installed or \
        written), latency only without that login. target `internet`: HTTP latency, download and upload against \
        the public endpoint chosen in Settings (no account). Default both. Results (ms, Mbit/s) are kept in a \
        short history per site and returned with it. Takes 20-40 s.")
            .summary(|a| format!("{:?}", a.target).to_lowercase()),
        run!(|app, a, _via| crate::speedtest::speed_test(&app, a).await),
    );
    r.add_ui(
        Def::<crate::speedtest::HistoryArgs>::new("speed_test_history")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::speedtest::history(&app, a)),
    );
    r.add_ui(
        Def::<crate::speedtest::SettingsArgs>::new("speed_test_settings")
            .ui(Server)
            .does(Writes),
        run!(|app, a, _via| crate::speedtest::settings(&app, a)),
    );
    r.add(
        Def::<crate::wifi::WifiArgs>::new("wifi_channels")
            .ui_defaults(Server)
            .tool(ReadOnly, "Nearby Wi-Fi as this computer hears it (macOS system_profiler, Windows netsh, Linux nmcli \
        or iw; no admin rights), each network's band, channel, width and signal in dBm (estimated from a percentage on \
        Windows and nmcli), against the Zigbee channel of every mesh Director runs. findings says, one sentence each, \
        where a 2.4 GHz Wi-Fi channel overlaps a Zigbee channel, or sits strongly next to one; clear_zigbee_channels \
        lists the Zigbee channels none of it reaches. Hears what this computer hears, not the controller. Read-only."),
        run!(|app, a, _via| crate::wifi::wifi_channels(&app, a).await),
    );
    r.add_ui(
        Def::<crate::lan_terminal::OpenArgs>::new("lan_terminal_open")
            .ui(Server)
            .does(Writes),
        run!(|app, a, _via| crate::lan_terminal::open(&app, a).await),
    );
    r.add_ui(
        Def::<crate::lan_terminal::InputArgs>::new("lan_terminal_input")
            .ui(Server)
            .does(Writes),
        run!(|_app, a, _via| crate::lan_terminal::input(a)),
    );
    r.add_ui(
        Def::<crate::lan_terminal::ResizeArgs>::new("lan_terminal_resize")
            .ui(Server)
            .does(ReadOnly),
        run!(|_app, a, _via| crate::lan_terminal::resize(a)),
    );
    r.add_ui(
        Def::<crate::lan_terminal::CloseArgs>::new("lan_terminal_close")
            .ui(Server)
            .does(ReadOnly),
        run!(|_app, a, _via| crate::lan_terminal::close(a)),
    );
    r.bare(
        Def::bare("lan_logins")
            .ui(Server)
            .does(ReadOnly),
        run!(|app, _via| crate::lan_terminal::logins(&app)),
    );
    r.add_ui(
        Def::<crate::lan_terminal::ForgetLogin>::new("forget_lan_login")
            .ui(Server)
            .does(Writes),
        run!(|app, a, _via| crate::lan_terminal::forget_login(&app, a)),
    );
    r.add_ui(
        Def::<crate::lan_terminal::ForgetHostKey>::new("forget_host_key")
            .ui(Server)
            .does(Writes),
        run!(|app, a, _via| crate::lan_terminal::forget_host_key(&app, a)),
    );
    r.add(
        Def::<crate::doctor::DoctorArgs>::new("doctor")
            .ui_defaults(Site)
            .tool(ReadOnly, "Health checks for the controller and openComposer, each pass, warn, fail or skip with a \
        plain explanation and a fix where there is one: reach, director_version, certificates (client certificate \
        and takeover CA expiry), clock (drift against this computer), storage, memory, driver_updates, devices \
        (offline or not identified), zigbee, backups (older than backup_days), approvals (pending), mcp (port), \
        app_version (against the latest release). Runs all, or the ones named in `checks`. Reads only.")
            .summary(|a| a.checks.join(", ")),
        run!(|app, a, _via| crate::doctor::doctor(&app, a).await),
    );
    r.add(
        Def::<crate::doctor::ExportArgs>::new("doctor_export")
            .ui(Server)
            .tool(Writes, "Run the doctor's checks (all, or the named ones) and save the report as Markdown or JSON \
        at `path` on this computer. Reads the controller only; writes just that file.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| crate::doctor::export(&app, a).await),
    );
    r.add(
        Def::<crate::handover::HandoverArgs>::new("project_handover_check")
            .ui_defaults(Site)
            .tool(ReadOnly, "The project handover check: what is unfinished in the project before it goes to the \
        homeowner, each check pass, warn, fail or skip with every finding, the items it is about and where to fix it \
        (an item in Design and its inspector tab, an event in Programming, or a change to propose): network_address \
        (network devices with no address), control_inputs (wired devices whose IR, serial, relay or contact input isn't \
        connected), room_sources (rooms with nothing to watch or listen to), removed_devices (programming lines that \
        use a device no longer in the project), empty_programming (events where nothing runs, empty If/While/Else), \
        unused_drivers (.c4z files no device uses; each finding carries a remove_driver_file op), keypad_buttons \
        (buttons with no programming and no button link). Separate from doctor, which checks the controller. Runs \
        all, or the ones named in `checks`. Reads only.")
            .summary(|a| a.checks.join(", ")),
        run!(|app, a, _via| crate::handover::handover(&app, a).await),
    );
    r.add(
        Def::<crate::handover::ExportArgs>::new("project_handover_export")
            .ui(Server)
            .tool(Writes, "Run the project handover check (all, or the named checks) and save the report at `path` \
        on this computer: Markdown, CSV (one row per finding) or JSON. Reads the project only; writes just that file.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| crate::handover::export(&app, a).await),
    );
    // The server's driver library: shared driver files, no site's data.
    r.bare(
        Def::bare("library_drivers")
            .ui(Site)
            .tool(ReadOnly, "Driver files in openComposer's library (imported, from backups, or Composer's folders on this PC)."),
        // A directory walk and file reads: off the async runtime.
        run!(|app, _via| Ok(crate::scope::blocking(move || actions::library_drivers(&app)).await)),
    );
    r.add(
        Def::<ImportDriverArgs>::new("import_driver")
            .ui(Server)
            .logged()
            .tool(Writes, "Copy a .c4z/.c4i from this computer into openComposer's driver library. \
        For a DriverWorks agent, refresh agent_catalog and use the resulting driver_agents entry to propose add_driver_agent.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| actions::import_driver(&app, a)),
    );
    r.add(
        Def::<crate::driver_library::BrowseArgs>::new("browse_drivers")
            .ui_defaults(Site)
            .tool(ReadOnly, "Browse Control4's driver database and the Open C4 Drivers registry by manufacturer, category \
        and model (and free text), a page at a time (`page` from 0, `rows` per source). Each result says whether the \
        driver library already has it (`in_library`, `library_version`) and, for Control4's, whether that copy is \
        `current`. facets=true also lists the manufacturers and categories to filter by, with counts per source; the two \
        sources' category names match each other (Audio/Video = av). Read-only.")
            .summary(|a| [a.manufacturer.as_str(), a.category.as_str(), a.model.as_str(), a.text.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", ")),
        run!(|app, a, _via| crate::driver_library::browse(&app, a).await),
    );
    r.add(
        Def::<crate::driver_library::DownloadArgs>::new("download_drivers")
            .ui_defaults(Server)
            .logged()
            .tool(Writes, "Download drivers into openComposer's driver library on this computer: the browse_drivers results \
        named in `drivers` ({source, filename, id, version, md5} as the results give them), or with all=true every result \
        of the filter (manufacturer, category, model, text, source; at most 5000 a run). Runs in the background, two \
        downloads at a time per source, paced, and backing off when a source is busy. Files the library already has at \
        the listed version are skipped, and each file is checked against its source's checksum. Writes nothing to a \
        controller. Follow it with driver_downloads.")
            .summary(|a| if a.all { format!("all of {} {} {}", a.manufacturer, a.category, a.model).trim().to_string() } else { format!("{} driver(s)", a.drivers.len()) }),
        run!(|app, a, _via| crate::driver_library::download(&app, a).await),
    );
    r.add(
        Def::<crate::driver_library::StatusArgs>::new("driver_downloads")
            .ui_defaults(Server)
            .tool(Writes, "The driver library download's progress: counts (done, skipped, pending, failed) and what failed \
        with why. action=cancel stops after the downloads in flight; action=resume runs what is pending or failed again \
        (after a cancel, a dropped network or a restart). items=true lists every driver in the job.")
            .summary(|a| a.action.clone().unwrap_or_default()),
        run!(|app, a, _via| crate::driver_library::status(&app, a).await),
    );
    r.add(
        Def::<AddDriverArgs>::new("add_driver")
            .ui(Site)
            .logged()
            .tool(Writes, "Add a device to a room from a driver file, installing the file first when the controller \
        doesn't have it (from the library, another Director or Control4's driver database, checksum verified, as \
        Composer does; or from `from`, e.g. a search result's `install_from` such as `registry:<id>`) and optionally \
        identifying it on the network, in one approval. For a project agent use agent_catalog and propose_changes with add_driver_agent.")
            .summary(|a| format!("{} → #{}", a.filename, a.room)),
        run!(|app, a, via| actions::add_driver(&app, a, via.source()).await),
    );
    r.bare(
        Def::bare("ui_context")
            .tool(ReadOnly, "What the openComposer window is showing right now: view, selected item (id, name, path), \
        inspector tab. Use it to resolve \"this\", \"here\", \"the selected device\"."),
        run!(|app, _via| Ok(actions::ui_context(&app))),
    );
    r.add(
        Def::<UiShowArgs>::new("ui_show")
            .tool(Writes, "Steer the openComposer window: switch view, select an item in the project tree, pick the \
        inspector tab, or open the approvals drawer. Use it to show the user what you're talking about.")
            .summary(|a| format!("{:?} {:?} {:?}", a.view, a.item, a.tab)),
        run!(|app, a, _via| actions::ui_show(&app, a)),
    );
    r.add_ui(
        Def::<IconsArgs>::new("driver_icons")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| actions::driver_icons(&app, a).await),
    );
    r.add(
        Def::<CommandArgs>::new("send_command")
            .ui(Site)
            .logged()
            .tool(Destructive, "Send a command to a device now (e.g. ON, SET_LEVEL with LEVEL=50, SET_VOLUME_LEVEL, \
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
        refresh_project if it may have changed it.")
            .summary(|a| format!("{} → #{}", a.command, a.device)),
        run!(|app, a, via| actions::send_command(&app, a, via.source()).await),
    );
    r.add(
        Def::<StateArgs>::new("device_state")
            .ui(Site)
            .tool(ReadOnly, "A device's variables right now (power, level, input…): its live state.")
            .summary(|a| format!("#{}", a.device)),
        run!(|app, a, _via| actions::device_state(&app, a).await),
    );
    r.add(
        Def::<UiRequestArgs>::new("ui_request")
            .tool(Destructive, "Drive a driver's own UI page (its setup or web tab) the way the page does: send the \
        command the page sends, then return what the driver pushed back to its UI (replies and progress, JSON \
        params parsed) once `reply` arrives or the wait ends. For a page that sends base64 JSON, give the request \
        as `data` and read the matching answer from `reply`. Like send_command it runs at once, so send only what \
        the user asked for; a read-only Director refuses it.")
            .summary(|a| format!("{} → #{}", a.command, a.device)),
        run!(|app, a, _via| actions::ui_request(&app, a).await),
    );
    r.add(
        Def::<InstancesArgs>::new("driver_instances")
            .tool(ReadOnly, "Every device or agent running the given driver files (all .c4z items when empty): name, room, \
        driver file, the version Director reports, and the property values you name (e.g. Driver Status). Reads \
        the project fresh, so it shows an update's result.")
            .summary(|a| format!("{} file(s)", a.filenames.len())),
        run!(|app, a, _via| actions::driver_instances(&app, a).await),
    );
    r.add_ui(
        Def::<TabsArgs>::new("driver_tabs")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| actions::driver_tabs(&app, a).await),
    );
    r.add(
        Def::<DriverDocsArgs>::new("driver_docs")
            .ui(Site)
            .tool(ReadOnly, "An installed driver's own documentation, read from its file (the controller's copy, else \
        the driver library): `documentation` {path, format html | markdown | text | pdf, content (empty for a PDF)} as the driver wrote it \
        (RTF comes back as simple HTML), or null with a `hint` when it has none. A proxy reads its device's driver. \
        For a driver from Open C4 Drivers, `registry` has its GitHub repo_url, issues_url and releases_url.")
            .summary(|a| format!("#{}", a.device)),
        run!(|app, mut a, via| {
            if via.is_mcp() {
                a.images = false; // data URLs are for the app's Documentation tab, not a model's context
            }
            actions::driver_docs(&app, a).await
        }),
    );
    r.add(
        Def::<DirectorArg>::new("refresh_project")
            .ui_defaults(Site)
            .tool(ReadOnly, "Re-read the project from Director now. openComposer doesn't re-read it after Lua run with \
        send_command LUA_COMMANDS; call this when that Lua may have changed the project (C4:Set… calls and the like) \
        before reading items, properties or programming again.")
            .summary(|a| a.director.clone().unwrap_or_default()),
        run!(|app, a, _via| actions::refresh_project(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("agent_view")
            .ui(Site)
            .tool(ReadOnly, "What Composer's own editor shows for a built-in agent: Scheduler events \
        (time, repeat, next run, the programming under each), Advanced Lighting scenes with their lights' steps, \
        announcements, Wake/Sleep room defaults, push/email notifications, timers (interval, whether each runs, the programming under its events), \
        macros (each with its steps: the programming under event = macro id), Media Sessions (volume threshold, room groups), Media Scenes, Access (the code is never shown), \
        Communication (intercom groups and devices, SIP passwords masked) \
        and Identity users, plus the choices an editor offers \
        (lights, rooms, screens, media sources, snapshot providers). Entries carry a `spec` (scenes: `settings`, members: `options`) to start a change from. \
        Change them with propose_changes: *_schedule_entry, *_lighting_scene, set/remove_scene_light, set_scene_settings, set_scene_member_options, *_announcement, \
        *_wake_sleep_room, *_push_notification, *_email_template, *_timer, add/remove_macro, set_media_session_volume, *_room_group, add/remove_intercom_group.")
            .summary(|a| format!("#{}", a.id)),
        run!(|app, a, _via| actions::agent_view(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("agent_catalog")
            .ui_defaults(Site)
            .tool(ReadOnly, "Built-in agents (agents) and packaged DriverWorks agents (driver_agents) on the controller or in the library. \
        Each has a title, driver filename and id (null when missing). Use propose_changes add_agent {kind, name} for a built-in \
        or add_driver_agent {driver, name, from_library} for a package. Copy from_library from the entry to include any install on the same approval. \
        Check driver_error for unavailable or conflicting packages. Import missing local .c4z files with import_driver. \
        Add each agent once per project. Confirm the id here after approval. Call refresh_project first after changes outside openComposer. \
        Use update_driver for later file updates."),
        run!(|app, a, _via| actions::agent_catalog(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("room_navigator")
            .ui(Site)
            .tool(ReadOnly, "What a room's navigators (touch screens, on-screen, the app) show and hide, menu by menu: \
        Watch, Listen, Lights, Lighting scenes, Comfort, Security, Cameras, Shades… Each menu lists its devices in the order \
        navigators show them; each entry has `hidden` and `order` (null when never ordered by hand). To show or hide one, \
        propose the `set_room_visibility` op with the menu's `list` (or ALL). To reorder a menu, propose `set_room_menu_order` \
        {room, list, devices: every device it lists, first shown first}; hidden ones stay hidden and go last. Pass the room id.")
            .summary(|a| format!("room #{}", a.id)),
        run!(|app, a, _via| actions::room_navigator(&app, a).await),
    );
    r.add_ui(
        Def::<ItemArgs>::new("room_wallpaper")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| actions::room_wallpaper(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("room_live_menus")
            .ui(Site)
            .tool(ReadOnly, "The menus a room's navigators show right now, as the controller hands them out: each menu \
        (watch, listen, lights, comfort, security, cameras…) with its sources in order, hidden devices and sources that \
        can't reach the room already left out. Compare with room_navigator to see why a device isn't showing. Pass the room id.")
            .summary(|a| format!("room #{}", a.id)),
        run!(|app, a, _via| actions::room_live_menus(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("room_touch_screen")
            .ui(Site)
            .tool(ReadOnly, "What a room's touch screen shows, as a person standing in the room sees it: the home screen's \
        menus in order (`home`: Watch, Listen, Lights, Comfort, Security…) and, for each, its items with the house's own \
        names, the room an item is in when it isn't this one, and what a tap does (`tap`, `sends`). From the controller's own \
        lists when its web API answers (`from`: controller), else worked out from the project. Read-only: it presses nothing. \
        Pass the room id.")
            .summary(|a| format!("room #{}", a.id)),
        run!(|app, a, _via| crate::touch_screen::room_touch_screen(&app, a).await),
    );
    r.add(
        Def::<crate::sources::SourceContentArgs>::new("list_source_content")
            .ui(Site)
            .tool(ReadOnly, "What a room's sources offer, as its navigators' Watch and Listen menus list them: each source \
        with its artwork, the apps wired to it (universal minidrivers on a player's App inputs, such as a Roku's), a tuner's \
        channels and stations from the media database, and the room's pinned favorites. Each item has a `key`, an \
        `artwork` key for source_artwork and the `steps` picking it sends. Pass a room, or a device (with a room for its \
        steps). A media service's own screens (`browse`, such as a Roku's app grid) are filled by the device and only listed. \
        To pick one, use play_source_content.")
            .summary(|a| format!("room {:?} device {:?}", a.room, a.device)),
        run!(|app, a, _via| crate::sources::list_source_content(&app, a).await),
    );
    r.add(
        Def::<crate::sources::SourceArtworkArgs>::new("source_artwork")
            .ui(Site)
            .tool(ReadOnly, "Get a source's or app's artwork into openComposer's artwork cache and say where it is: pass an \
        `artwork` key from list_source_content, or an item id for the picture navigators show for it. Returns the file \
        `path`, `mime` and size in `bytes` (`art` null when the item has none). Pictures only, size-limited; the bytes \
        come back as a data URL only with inline.")
            .summary(|a| a.art.clone().or(a.item.map(|i| format!("#{i}"))).unwrap_or_default()),
        run!(|app, a, _via| crate::sources::source_artwork(&app, a).await),
    );
    r.add(
        Def::<crate::sources::PlaySourceArgs>::new("play_source_content")
            .ui(Site)
            .tool(Writes, "Play a source in a room, or an app, channel or station in it, as a navigator does: the room \
        selects the source (an app's minidriver hands the room to its player and opens the app), then a tuner is tuned \
        with SET_CHANNEL. `content` is a key from list_source_content; omit it to just select the source. Like \
        send_command it acts on real equipment at once, without an approval card: play only what the user asked for. \
        Refused when the Director is read-only.")
            .summary(|a| format!("{} in room #{}", a.content.as_deref().unwrap_or("source"), a.room)),
        run!(|app, a, via| crate::sources::play_source_content(&app, a, via.source()).await),
    );
    r.add_ui(
        Def::<crate::remotes::RemoteInfoArgs>::new("room_remote_info")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::remotes::room_remote_info(&app, a).await),
    );
    r.add(
        Def::<crate::navigators::CopyNavigatorArgs>::new("copy_room_navigator")
            .ui(Site)
            .logged()
            .tool(Writes, "Copy one room's navigator menus to other rooms in one approval, as Composer's Apply To does: each \
        device both rooms list takes the room's shown/hidden setting. `rooms` may name floors, buildings or the project for \
        every room in them; `lists` picks menus (empty: all). `order` copies the display order too. Rooms Director has stored no menus for are skipped and listed.")
            .summary(|a| format!("room #{} to {:?}", a.room, a.rooms)),
        run!(|app, a, via| crate::navigators::copy_room_navigator(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::navigators::RefreshArgs>::new("refresh_navigators")
            .ui_defaults(Site)
            .logged()
            .tool(Writes, "Have every navigator (touch screens, remotes, on-screen menus, apps) load its configuration again, \
        as Composer's File > Refresh Navigators does, so menu and favorites changes show at once. Needs approval; changes \
        no project data."),
        run!(|app, a, via| crate::navigators::refresh_navigators(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::navigators::FavoritesArgs>::new("favorites")
            .ui_defaults(Site)
            .tool(ReadOnly, "The navigators' favorites, room by room in order: what each room's touch screens and apps pin \
        (a device, a room menu like watch or lights, wake up / good night, or a lighting scene). Each has the controller's \
        id, its room, path, menu and a name; `users` lists who has favorites. Pass `room` for one room. Change every room's \
        with update_favorites, reset_favorites or clear_user_favorites. The `set_favorites` op models an edit of one \
        room's list but stays refused: Composer has no per-room favorites edit (the navigators save their own), and the \
        Identity agent's room preferences don't hold them.")
            .summary(|a| a.room.map(|r| format!("room #{r}")).unwrap_or_default()),
        run!(|app, a, _via| crate::navigators::favorites(&app, a).await),
    );
    r.add(
        Def::<crate::navigators::UpdateFavoritesArgs>::new("update_favorites")
            .ui_defaults(Site)
            .logged()
            .tool(Writes, "Add experience favorites (custom_buttons, services, history, goodnight, wakeup, intercom, \
        security, comfort, shades, lights, listen, watch; empty: all) to every room they apply to, as Composer's Update \
        Favorites does (the UI Configuration agent's UPDATE_FAVORITES). Needs approval; no undo. Accepted by the Virtual \
        Director, which keeps no favorites, so the result is unverified.")
            .summary(|a| a.experiences.join(",")),
        run!(|app, a, via| crate::navigators::update_favorites(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::navigators::RefreshArgs>::new("reset_favorites")
            .ui_defaults(Site)
            .logged()
            .tool(Destructive, "Clear every user's favorites in every room and put each room's navigator icons back to its \
        defaults, as Composer's Reset Favorites does (RESET_FAVORITES). Needs approval and CAN'T BE UNDONE: say so before \
        proposing it. Accepted by the Virtual Director; the result is unverified."),
        run!(|app, a, via| crate::navigators::reset_favorites(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::navigators::ClearUserFavoritesArgs>::new("clear_user_favorites")
            .ui(Site)
            .logged()
            .tool(Destructive, "Clear one user's favorites in every room (the Identity agent's CLEAR_LOCATION_FAVORITES): \
        `primaryuser` is the default user, others are in favorites' `users`. Needs approval; can't be undone. Accepted \
        by the Virtual Director; the result is unverified.")
            .summary(|a| a.username.clone()),
        run!(|app, a, via| crate::navigators::clear_user_favorites(&app, a, via.source()).await),
    );
    r.add(
        Def::<DirectorArg>::new("custom_buttons")
            .ui_defaults(Site)
            .tool(ReadOnly, "The Custom Buttons agent (custom menus of up to six buttons on navigators, up to four per room, \
        for one room or every room): its id and its menus, each button with its press_event and release_event (events of \
        the agent that programming can use; add_code with device = the agent). Change them with the add_button_menu \
        {agent, menu: {room (null: every room), name, buttons: [up to six names, \"\" leaves a place empty]}}, \
        modify_button_menu {agent, room, name, menu} (buttons keep their events by place; a cleared one goes with its \
        programming) and remove_button_menu {agent, room, name} ops. Names are up to 30 characters. To add the agent, \
        propose add_agent with kind custom_buttons. `agent` is null when the project has none."),
        run!(|app, a, _via| crate::navigators::custom_buttons(&app, a).await),
    );
    r.add(
        Def::<crate::remotes::RoomRemoteArgs>::new("room_remote")
            .tool(Writes, "Press a Control4 remote's button for a room, as an SR-250, SR-260, Neeo Remote or Halo bound \
        to it would: room_off, watch or listen (the room's last source, or `source`, one of its Watch or Listen sources), \
        volume_up, volume_down, mute, the d-pad (up, down, left, right, ok, back), menu, guide, info, prev, page and \
        channel up/down, playback (play, pause, stop, rewind, fast_forward, skip_back, skip_forward, record, dvr), control4, \
        digits, star, pound and dash. The colour keys (red, green, yellow, blue) and custom_1 to custom_3 only fire the \
        room's events of that name, for its programming. The room is given by id or name. Every press goes to the room: \
        volume, mute and room off are its own, and it passes the other keys on to the source it has selected. Like send_command it acts on \
        real equipment at once, without an approval card: press only what the user asked for. Refused when the \
        Director is read-only.")
            .summary(|a| format!("{} in {}", a.button, a.room)),
        run!(|app, a, via| crate::remotes::room_remote(&app, a, via.source()).await),
    );
    r.add(
        Def::<MediaArgs>::new("now_playing")
            .tool(ReadOnly, "A room's live now-playing and selected-source state from the controller's REST variable bus. \
        Pass the room id.")
            .summary(|a| format!("room #{}", a.room)),
        run!(|app, a, _via| actions::now_playing(&app, a).await),
    );
    r.add(
        Def::<DirectorArg>::new("wallpapers")
            .ui(Site)
            .tool(ReadOnly, "Wallpapers rooms can use: Control4's own (stock) and those added to this controller (custom). \
        Each `path` is what set_room_wallpaper takes."),
        run!(|app, a, _via| actions::wallpapers(&app, a).await),
    );
    r.add_ui(
        Def::<WallpaperArgs>::new("wallpaper_image")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| actions::wallpaper_image(&app, a).await),
    );
    r.add(
        Def::<SetRoomWallpaperArgs>::new("set_room_wallpaper")
            .ui(Site)
            .tool(Writes, "Set the wallpaper a room's touch screens, on-screen menu and app show, as Composer's UI \
        Configuration agent does: a `path` from wallpapers, or none to clear it. Needs approval; undo puts back the old one.")
            .summary(|a| format!("room #{}", a.room)),
        run!(|app, a, via| actions::set_room_wallpaper(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::project_settings::ProjectSettingsArgs>::new("project_settings")
            .ui_defaults(Site)
            .tool(ReadOnly, "The project's settings: its location as Director keeps it (postcode, latitude, longitude, \
        time zone and country, which the Scheduler's sunrise and sunset follow; today's sunrise and sunset there), and \
        what openComposer keeps beside it: the town, the owner's name, phone, email and address, and notes."),
        run!(|app, a, _via| crate::project_settings::project_settings(&app, a).await),
    );
    r.add(
        Def::<crate::project_settings::FindPostcodeArgs>::new("find_postcode")
            .ui(Site)
            .tool(ReadOnly, "Look a ZIP or postcode up in openComposer's built-in table (US, Canada, UK, Australia, \
        New Zealand; no outside service is asked): the town, coordinates and the time zone of the nearest town. UK \
        and Canadian codes match on their first part. Pass what it finds to set_project_settings.")
            .summary(|a| a.postcode.clone()),
        run!(|_app, a, _via| crate::project_settings::find_postcode_action(a).await),
    );
    r.add(
        Def::<crate::project_settings::SetProjectSettingsArgs>::new("set_project_settings")
            .ui(Site)
            .logged()
            .tool(Writes, "Change the project's settings. Location fields (postcode, latitude, longitude, time_zone, \
        country) are Director's: those that differ go on one approval card, and undo puts back the old values. They \
        move the Scheduler's sunrise and sunset times; the controller's own clock zone is controller_action's \
        set_timezone. town, owner and notes are openComposer's, saved on this computer at once. Omit what stays."),
        run!(|app, a, via| crate::project_settings::set_project_settings(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::lighting_defaults::LightingDefaultsArgs>::new("lighting_defaults")
            .ui_defaults(Site)
            .tool(ReadOnly, "The project's lighting defaults: the LED colours (legacy dimmers' paddles, keypad buttons) \
        and ramp rates new dimmers and keypads get, kept by openComposer per project, beside the colours Director keeps \
        in the project (which it gives newer dimmers itself), and whether they are offered after add_driver."),
        run!(|app, a, _via| crate::lighting_defaults::lighting_defaults(&app, a).await),
    );
    r.add(
        Def::<crate::lighting_defaults::SetLightingDefaultsArgs>::new("set_lighting_defaults")
            .ui(Site)
            .logged()
            .tool(Writes, "Keep new lighting defaults for the project (the whole set; saved on this computer, nothing is \
        sent). Colours are six hex digits; rates are milliseconds, at most 65535, a click rate no longer than the hold \
        rate. offer_on_add puts them on an approval card right after add_driver adds a dimmer or keypad."),
        run!(|app, a, _via| crate::lighting_defaults::set_lighting_defaults(&app, a).await),
    );
    r.add(
        Def::<crate::lighting_defaults::ApplyLightingDefaultsArgs>::new("apply_lighting_defaults")
            .ui_defaults(Site)
            .logged()
            .tool(Writes, "Bring dimmers, switches and keypads to the project's lighting defaults: one approval card with \
        the LED and rate commands for those that differ. Omit devices for every one in the project. Newer dimmers \
        (light_v2) take only the rates; Director gives them its own project colours.")
            .summary(|a| a.devices.as_ref().map_or("every device".into(), |d| format!("{} device(s)", d.len()))),
        run!(|app, a, via| crate::lighting_defaults::apply_lighting_defaults(&app, a, via.source()).await),
    );
    r.add(
        Def::<AddWallpaperArgs>::new("add_wallpaper")
            .ui(Site)
            .server_args(&["file"])
            .tool(Writes, "Add a wallpaper image (a .jpg or .png on this computer, best 1920×1080) to the controller, \
        as Composer's Add Dealer Image does, so any room can use it; with `room`, that room shows it at once. Needs approval.")
            .summary(|a| a.name.clone()),
        run!(|app, a, via| actions::add_wallpaper(&app, a, via.source()).await),
    );
    r.add(
        Def::<RemoveWallpaperArgs>::new("remove_wallpaper")
            .ui(Site)
            .tool(Destructive, "Delete a wallpaper added to the controller (a custom `name` from wallpapers); rooms showing it \
        go back to none. Needs approval.")
            .summary(|a| a.name.clone()),
        run!(|app, a, via| actions::remove_wallpaper(&app, a, via.source()).await),
    );
    r.add(
        Def::<MediaArgs>::new("media_sources")
            .tool(ReadOnly, "What a room can play: its Watch/Listen source lists from the controller (the same lists Control4's \
        navigator and real Composer show). Audio sources like TuneIn are under listen_devices. Pass the room id.")
            .summary(|a| format!("room #{}", a.room)),
        run!(|app, a, _via| actions::media_sources(&app, a).await),
    );
    r.add(
        Def::<HistoryArgs>::new("history")
            .ui(Site)
            .tool(ReadOnly, "The History agent's records, newest first: what Composer's History Agent › History Data and \
        the app's History list show (lock and door changes with who did them, sign-ins, driver updates). Filter by \
        device, category or start time. Read-only.")
            .summary(|a| a.device.map(|d| format!("#{d}")).unwrap_or_else(|| "all".into())),
        run!(|app, a, _via| actions::history(&app, a).await),
    );
    r.add(
        Def::<ItemArgs>::new("camera")
            .ui(Site)
            .tool(ReadOnly, "A camera's settings as Composer's Camera Properties shows them: address, HTTP/HTTPS/RTSP ports, \
        snapshot refresh rate, publicly accessible, HTTPS, authentication (type, username, whether a password is set) and \
        aspect ratio, plus what its driver says it has (streams in `modes`, pan/tilt/zoom). `id` is the camera device or \
        its camera proxy. The password itself is never returned.")
            .summary(|a| format!("camera #{}", a.id)),
        run!(|app, a, via| {
            let mut v = crate::cameras::camera(&app, a).await?;
            // A camera proxy's settings carry its password; keep it from the assistant.
            if via.is_mcp() {
                crate::cameras::hide_passwords(&mut v);
            }
            Ok(v)
        }),
    );
    r.add(
        Def::<crate::cameras::CameraStreamArgs>::new("camera_url")
            .ui(Site)
            .tool(ReadOnly, "A camera stream's URL as Composer's Camera Test makes it: `snapshot` (a JPEG), `mjpeg` or \
        `video` (H.264, when the camera's modes include it), at a size and frame rate. The camera's driver answers with \
        the path; the address and port come from its settings. Logins in the URL are masked.")
            .summary(|a| format!("{} for camera #{}", a.stream, a.id)),
        run!(|app, a, via| {
            let v = crate::cameras::camera_url(&app, a).await?;
            Ok(if via.is_mcp() { crate::cameras::for_assistant(v) } else { v })
        }),
    );
    r.add(
        Def::<crate::cameras::CameraSnapshotArgs>::new("camera_snapshot")
            .ui(Site)
            .tool(ReadOnly, "A camera's current snapshot, as an image: what its snapshot URL serves right now, fetched \
        from this computer with the camera's login (the one saved in openComposer, else the one in its settings). Use it \
        to see what a camera shows or whether it works. `id` is the camera device or its camera proxy. Read-only.")
            .summary(|a| format!("snapshot of camera #{}", a.id))
            .image(|app: Arc<App>, a| -> ImageFut { Box::pin(async move { crate::cameras::snapshot_image(&app, a).await }) }),
        // The app gets the picture as a data URL in JSON.
        run!(|app, a, _via| {
            let a = crate::cameras::CameraStreamArgs { director: a.director, id: a.id, stream: "snapshot".into(), width: a.width, height: a.height, fps: None };
            crate::cameras::camera_snapshot(&app, a).await
        }),
    );
    r.add_ui(
        Def::<DirectorArg>::new("cameras")
            .ui_defaults(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::camera_live::cameras(&app, a).await),
    );
    r.add_ui(
        Def::<crate::cameras::CameraStreamArgs>::new("camera_live")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::camera_live::camera_live(&app, a).await),
    );
    r.add_ui(
        Def::<ItemArgs>::new("camera_check")
            .ui(Site)
            .does(ReadOnly),
        run!(|app, a, _via| crate::camera_live::camera_check(&app, a).await),
    );
    r.add_ui(
        Def::<crate::camera_live::CameraLoginArgs>::new("camera_login")
            .ui(Site)
            .does(Writes),
        run!(|app, a, _via| crate::camera_live::camera_login(&app, a).await),
    );
    r.add_ui(
        Def::<ItemArgs>::new("camera_forget_login")
            .ui(Site)
            .does(Writes),
        run!(|app, a, _via| crate::camera_live::camera_forget_login(&app, a).await),
    );
    r.add_ui(
        Def::<crate::camera_live::LiveStopArgs>::new("camera_live_stop")
            .ui(Site)
            .does(ReadOnly),
        run!(|_app, a, _via| Ok(crate::camera_live::camera_live_stop(a))),
    );
    r.add(
        Def::<crate::keypad_leds::KeypadLedArgs>::new("set_keypad_leds")
            .ui(Site)
            .logged()
            .tool(Writes, "Set a button's LED on one of Control4's older keypads (control4_keypad_kpz-…), as Composer's LED \
        properties do: on_color, off_color (six RGB hex digits) and follow_bound_color, in one approval. Read keypad_leds with \
        get_item first, for each button's `button` and its settings, and again after applying. With follow_bound_color on, the \
        device the button is linked to replaces the colors. This does not turn the LED on or off or press the button. For a \
        keypad with a keypad_proxy use keypad_buttons.")
            .summary(|a| format!("#{}", a.id)),
        run!(|app, a, via| crate::keypad_leds::set_keypad_leds(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::routines::RoutineArgs>::new("set_routine_field")
            .ui(Site)
            .logged()
            .tool(Writes, "Edit one visible X4 routine list, integer, time (HHMM) or text setting. Read get_item.routine first. \
        Pass the current value as expected and the complete desired selection as comma-separated choice values. Sends one \
        setting and checks its saved value after approval. Read get_item again after mode changes.")
            .summary(|a| format!("#{}", a.id)),
        run!(|app, a, via| crate::routines::set_routine_field(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::light_leds::LightLedArgs>::new("set_light_leds")
            .ui(Site)
            .logged()
            .tool(Writes, "Set legacy switch or dimmer paddle LEDs in one approval. Read light_leds on the physical device with get_item first. \
        Give the device or light proxy id and only the colors to change (six RGB hex digits). Set attached only when explicitly requested. \
        This does not operate the load. Recheck the device colors with get_item after applying. Attachment has no color-variable readback.")
            .summary(|a| format!("#{}", a.id)),
        run!(|app, a, via| crate::light_leds::set_light_leds(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::scene_fill::SceneFromRoomArgs>::new("scene_from_room")
            .ui(Site)
            .logged()
            .tool(Writes, "Fill an Advanced Lighting scene from the lights as they are now: reads each light's current level (and \
        color, for color lights) and sets the scene to it, one step each, in one approval. `agent` is the lighting agent, `scene` \
        the scene id (from get_item on the agent). Lights are the scene's own; give `room` to add that room's lights too, or \
        `lights` to choose. skip_off leaves out lights that are off and not in the scene yet. Set preview true first to see each \
        light's level now and in the scene, and why any is skipped; it changes nothing.")
            .summary(|a| format!("scene {} on #{}", a.scene, a.agent)),
        run!(|app, a, via| crate::scene_fill::scene_from_room(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::rename::RenameManyArgs>::new("rename_many")
            .ui(Site)
            .logged()
            .tool(Writes, "Rename many devices in one approval. Pick them with `items` (device or proxy ids) and/or `room` (every \
        device in that room). `rule` is one of {type: add_room} (put the room's name in front), {type: remove_room} (take the \
        room's name off the front) or {type: replace, find, with, match_case?}. Set preview true first: it answers each item's \
        old and new name, and why any is skipped, and changes nothing. Then call again without preview to propose the renames.")
            .summary(|a| match &a.room {
                Some(r) => format!("room #{r}"),
                None => format!("{} items", a.items.len()),
            }),
        run!(|app, a, via| crate::rename::rename_many(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::copy_settings::CopySettingsArgs>::new("copy_settings")
            .ui(Site)
            .logged()
            .tool(Writes, "Copy one device's settings to other devices running the same driver, in one approval. `from` is the \
        source device, `to` the targets, `groups` any of led_colors, button_colors, rates, levels, other (omit for all but other). \
        Addresses, names, ids, rooms, network settings and values that name the device itself are never copied. Call with preview true (or no `to`) to list the groups the \
        source has, with their settings, and for each target what would change and why any is skipped; it changes nothing.")
            .summary(|a| format!("#{} to {} devices", a.from, a.to.len())),
        run!(|app, a, via| crate::copy_settings::copy_settings(&app, a, via.source()).await),
    );
    r.add(
        Def::<crate::cameras::SetCameraArgs>::new("set_camera")
            .ui(Site)
            .tool(Writes, "Change a camera's settings, as Composer's Camera Properties does: address, http_port, \
        https_port, rtsp_port (only for a camera with H.264), snapshot_refresh_rate (seconds), publicly_accessible, \
        use_https, authentication_required (True/False), authentication_type (BASIC or DIGEST), username, password, \
        aspect_ratio (one of the camera's, e.g. 16x9). `id` is the camera device or its camera proxy; all the changes \
        go in one approval. Settings already at the value are skipped. Undo puts old values back, except the password.")
            .summary(|a| {
                let names: Vec<&str> = a.changes.iter().map(|c| c.setting.label()).collect();
                format!("{} on camera #{}", names.join(", "), a.id)
            }),
        run!(|app, a, via| crate::cameras::set_camera(&app, a, via.source()).await),
    );
    r.add(
        Def::<DirectorArg>::new("driver_projects")
            .ui_defaults(Server)
            .tool(ReadOnly, "The user's driver projects (folders on this computer openComposer builds, pushes and tests): \
        how each builds (its own make package, a set command, or openComposer's packager for a plain folder), the last \
        build, whether watch mode is on, how many saved tests it has, and the devices running its driver when the \
        Director is connected."),
        run!(|app, a, _via| crate::driver_dev::driver_projects(&app, a).await),
    );
    r.bare(
        Def::bare("driver_dev_tools")
            .ui(Server)
            .tool(ReadOnly, "What driver development needs on this computer: copier/uvx/pipx (new projects), make (template \
        builds), git and gh (registry forks and pull requests), each found or not with where to get it; plus the Finite \
        Labs template's link, credit and licence (AGPL-3.0) to tell the user."),
        run!(|_app, _via| Ok(crate::driver_dev::driver_dev_tools())),
    );
    r.add(
        Def::<driver_dev::NewDriverArgs>::new("new_driver_project")
            .ui(Server)
            .logged()
            .tool(Writes, "Start a new driver project from Finite Labs' Copier template (the only template openComposer \
        offers), run with the user's own copier or uvx copier into folder/project_name. First call without run: it \
        answers with the exact command and the licence note (the template, and drivers made from it, are AGPL-3.0; \
        credit Finite Labs). Show both to the user; call again with run=true only once they agree (copier --trust runs \
        the template's own setup). Without copier it says how to install it. The project is then in driver_projects; \
        it builds with make init then make package.")
            .summary(|a| format!("{} in {}", a.answers.project_name, a.folder)),
        run!(|app, a, _via| crate::driver_dev::new_driver_project(&app, a).await),
    );
    r.add(
        Def::<driver_dev::AddProjectArgs>::new("add_driver_project")
            .ui(Server)
            .tool(Writes, "Add an existing driver folder to the projects, or change one's build command or driver file \
        name. Local only.")
            .summary(|a| a.path.clone()),
        run!(|app, a, _via| crate::driver_dev::add_driver_project(&app, a)),
    );
    r.add(
        Def::<driver_dev::ProjectArg>::new("remove_driver_project")
            .ui(Server)
            .tool(Writes, "Take a project off the list (its folder isn't touched; watch mode stops).")
            .summary(|a| a.project.clone()),
        run!(|app, a, _via| crate::driver_dev::remove_driver_project(&app, a)),
    );
    r.add(
        Def::<driver_dev::ProjectArg>::new("build_driver")
            .ui(Server)
            .logged()
            .tool(Writes, "Build a driver project into a .c4z: its own build command or make package (make init first \
        when needed), or for a folder with no build, openComposer's packager (a plain unencrypted zip with driver.xml at \
        the root, version kept, modified date stamped). Returns the package, its version and the last lines of output \
        (driver_build_log has all of it). Changes nothing on a controller.")
            .summary(|a| a.project.clone()),
        run!(|app, a, _via| crate::driver_dev::build_driver(&app, a).await),
    );
    r.add(
        Def::<driver_dev::BuildLogArgs>::new("driver_build_log")
            .ui(Server)
            .tool(ReadOnly, "A project's build output: lines after `after` (an earlier answer's last_seq), whether a build \
        is running, and the last build's result.")
            .summary(|a| a.project.clone()),
        run!(|app, a, _via| crate::driver_dev::driver_build_log(&app, a)),
    );
    r.add(
        Def::<driver_dev::PushArgs>::new("push_driver")
            .ui(Server)
            .logged()
            .tool(Destructive, "Build a project and put it on the controller: devices already running the driver are moved \
        onto the new file and reloaded (even at the same version), otherwise the file is installed. Needs approval on an \
        Approve controller. After the first install of an agent file, use agent_catalog and propose_changes with add_driver_agent. \
        A reloaded driver loses the event tap. Turn it on again.")
            .summary(|a| a.project.clone()),
        run!(|app, a, via| crate::driver_dev::push_driver(&app, a, via.source()).await),
    );
    r.add(
        Def::<driver_dev::WatchArgs>::new("watch_driver")
            .ui(Server)
            .logged()
            .tool(Destructive, "Watch mode on or off for a project: on each save in its folder, rebuild and push it \
        (push_driver). Every push is still an approval on an Approve controller.")
            .summary(|a| format!("{} {}", a.project, if a.on { "on" } else { "off" })),
        run!(|app, a, via| crate::driver_dev::watch_driver(&app, a, via.source()).await),
    );
    r.add(
        Def::<driver_dev::EventTapArgs>::new("driver_event_tap")
            .ui(Server)
            .logged()
            .tool(Writes, "Turn the event tap on in a driver (its protocol device): Director doesn't report the events a \
        driver fires, so this runs a little Lua in the driver that prints each one; driver_bench and run_driver_tests \
        then see them. Lasts until the driver reloads. Runs Lua, so it's an approval on an Approve controller.")
            .summary(|a| format!("#{}", a.device)),
        run!(|app, a, via| crate::driver_dev::driver_event_tap(&app, a, via.source()).await),
    );
    r.add(
        Def::<driver_dev::BenchArgs>::new("driver_bench")
            .ui(Server)
            .tool(ReadOnly, "The test bench for one driver device since the last read: its Lua output, the events it fired \
        (with the event tap on), and its variable changes with names. Pass the last answer's last_lua and \
        last_variable as after_lua / after_variable to follow it.")
            .summary(|a| format!("#{}", a.device)),
        run!(|app, a, _via| crate::driver_dev::driver_bench(&app, a).await),
    );
    r.add(
        Def::<driver_dev::ProjectArg>::new("driver_tests")
            .ui(Server)
            .tool(ReadOnly, "A project's saved tests (opencomposer-tests.json in its folder): each test's steps.")
            .summary(|a| a.project.clone()),
        run!(|app, a, _via| crate::driver_dev::driver_tests(&app, a)),
    );
    r.add(
        Def::<driver_dev::AddStepArgs>::new("add_driver_test_step")
            .ui(Server)
            .tool(Writes, "Add a step to a saved test (made if new). Steps (`kind`): send_command {command, params \
        [{name, value, type}], to_proxy}, wait_event {event, timeout_ms}, wait_variable {variable, value, contains, \
        timeout_ms}, lua_contains {text, timeout_ms}, delay {ms}. Timeouts default to 5000 ms. Waits count what \
        happened since the last command. Writes the project's opencomposer-tests.json only.")
            .summary(|a| format!("{} / {}", a.project, a.test)),
        run!(|app, a, _via| crate::driver_dev::add_driver_test_step(&app, a)),
    );
    r.add(
        Def::<driver_dev::SaveTestsArgs>::new("save_driver_tests")
            .ui(Server)
            .tool(Destructive, "Replace a project's whole saved test file (tests: {version: 1, tests: [{name, steps}]}).")
            .summary(|a| a.project.clone()),
        run!(|app, a, _via| crate::driver_dev::save_driver_tests(&app, a)),
    );
    r.add(
        Def::<driver_dev::RunTestsArgs>::new("run_driver_tests")
            .ui(Server)
            .logged()
            .tool(Writes, "Run a project's saved tests (all, or `test`) on a device running its driver (omit device when \
        there's one) and report pass or fail per step. Commands are sent at once, as send_command sends them; a test \
        that waits for an event turns the event tap on first (an approval on an Approve controller).")
            .summary(|a| format!("{} {:?}", a.project, a.test)),
        run!(|app, a, via| crate::driver_dev::run_driver_tests(&app, a, via.source()).await),
    );
    r.add(
        Def::<driver_dev::WorkOnArgs>::new("work_on_registry_driver")
            .ui(Server)
            .logged()
            .tool(Writes, "Work on an Open C4 Drivers driver: clone its GitHub repository into folder and, with the \
        user's gh signed in, fork it (the fork becomes origin, the original upstream); with plain git it only clones. \
        It becomes a driver project with its own build. Makes a fork under the user's GitHub account, so do it when \
        they asked to fix that driver.")
            .summary(|a| format!("{} -> {}", a.id, a.folder)),
        run!(|app, a, _via| crate::driver_dev::work_on_registry_driver(&app, a).await),
    );
    r.add(
        Def::<driver_dev::PreparePrArgs>::new("prepare_driver_pull_request")
            .ui(Server)
            .logged()
            .tool(Writes, "Prepare a pull request for a registry driver project: make a branch and commit the changes, \
        locally only, and hand back the push and gh pr create --web commands and GitHub's compare page. Nothing is \
        pushed or posted: the user opens the pull request themselves (Open a pull request in openComposer, which opens \
        the form in their browser, or the commands).")
            .summary(|a| format!("{}: {}", a.project, a.title)),
        run!(|app, a, _via| crate::driver_dev::prepare_driver_pull_request(&app, a).await),
    );
    r.add_ui(
        Def::<crate::driver_dev::OpenPrArgs>::new("open_driver_pull_request")
            .ui(Server)
            .logged()
            .does(Writes),
        run!(|app, a, _via| crate::driver_dev::open_driver_pull_request(&app, a).await),
    );
}

/// An action the app offers, as its `action` command runs it.
pub struct Action {
    pub name: &'static str,
    pub scope: Scope,
    pub logged: bool,
    pub server_args: &'static [&'static str],
    /// What it does: its tool's hints, or [`Def::does`] for an action only the app offers.
    pub hints: Hints,
    /// It is an MCP tool too.
    pub tool: bool,
    #[allow(clippy::type_complexity)]
    call: Box<dyn Fn(Arc<App>, Value, Via) -> Result<Fut, String> + Send + Sync>,
}

impl Action {
    /// Read the arguments and start the action; a bad argument fails before anything runs.
    pub fn start(&self, app: Arc<App>, args: Value) -> Result<Fut, String> {
        (self.call)(app, args, Via::Ui)
    }
}

/// The arguments as the app sends them: `null` is the defaults where there are any.
fn parse<T: DeserializeOwned>(v: Value, defaults: Option<fn() -> T>) -> Result<T, String> {
    match defaults {
        Some(d) if v.is_null() => Ok(d()),
        Some(_) => serde_json::from_value(v).map_err(|e| e.to_string()),
        None => serde_json::from_value(v).map_err(|e| format!("bad arguments: {e}")),
    }
}

#[derive(Default)]
struct Table {
    actions: HashMap<&'static str, Action>,
    /// Actions given to `add_ui` with a tool, which no MCP client would see.
    ui_only_tools: Vec<&'static str>,
    /// Actions that say what they do in neither place, or in both.
    unclear: Vec<&'static str>,
}

impl Table {
    fn insert<T>(&mut self, d: Def<T>, call: Box<dyn Fn(Arc<App>, Value, Via) -> Result<Fut, String> + Send + Sync>) {
        let Some(ui) = d.ui else { return };
        let hints = match (d.tool.as_ref().map(|t| t.hints), ui.does) {
            (Some(h), None) | (None, Some(h)) => h,
            (tool, does) => {
                self.unclear.push(d.name);
                tool.or(does).unwrap_or(Writes)
            }
        };
        let a = Action { name: d.name, scope: ui.scope, logged: ui.logged, server_args: ui.server_args, hints, tool: d.tool.is_some(), call };
        assert!(self.actions.insert(d.name, a).is_none(), "{} is registered twice", d.name);
    }

    fn typed<T: Args>(&mut self, d: Def<T>, run: Run<T>) {
        let defaults = d.ui.as_ref().and_then(|u| u.defaults);
        self.insert(d, Box::new(move |app: Arc<App>, v: Value, via: Via| -> Result<Fut, String> { Ok(run(app, parse(v, defaults)?, via)) }));
    }
}

impl Registrar for Table {
    fn add<T: Args + JsonSchema>(&mut self, d: Def<T>, run: Run<T>) {
        self.typed(d, run);
    }

    fn add_ui<T: Args>(&mut self, d: Def<T>, run: Run<T>) {
        if d.tool.is_some() {
            self.ui_only_tools.push(d.name);
        }
        self.typed(d, run);
    }

    fn bare(&mut self, d: Def<()>, run: RunBare) {
        self.insert(d, Box::new(move |app: Arc<App>, _: Value, via: Via| -> Result<Fut, String> { Ok(run(app, via)) }));
    }
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut t = Table::default();
    register(&mut t);
    t
});

/// The action the app's `action` command calls `name`.
pub fn ui_action(name: &str) -> Option<&'static Action> {
    TABLE.actions.get(name)
}

/// Every action the app offers.
pub fn ui_actions() -> impl Iterator<Item = &'static Action> {
    TABLE.actions.values()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_only_actions_are_no_tools() {
        assert!(TABLE.ui_only_tools.is_empty(), "use add, not add_ui, for an MCP tool: {:?}", TABLE.ui_only_tools);
        assert!(TABLE.actions.len() > 100, "found {} actions", TABLE.actions.len());
    }

    #[test]
    fn every_action_says_what_it_does() {
        assert!(
            TABLE.unclear.is_empty(),
            "give each of these .does(ReadOnly | Writes | Destructive) if only the app offers it, else only its .tool hints: {:?}",
            TABLE.unclear
        );
    }

    #[test]
    fn reads_the_apps_arguments_as_before() {
        assert!(parse::<DirectorArg>(Value::Null, Some(DirectorArg::default)).is_ok());
        let e = parse::<FindArgs>(Value::Null, None).unwrap_err();
        assert!(e.starts_with("bad arguments: "), "{e}");
    }

    /// `ui/src/api/actions.gen.ts`: the names the UI's `action` calls and its mock are typed
    /// against, and what the app's menus need to know about each. Rewrite it with
    /// `OC_UPDATE_SNAPSHOT=1 cargo test -p opencomposer-core registry`.
    #[test]
    fn the_ui_list_is_current() {
        let mut actions: Vec<&Action> = ui_actions().collect();
        actions.sort_unstable_by_key(|a| a.name);
        let mut ts = String::from(
            "// Generated from crates/opencomposer-core/src/registry.rs: don't edit. Rewrite it with\n\
             // `OC_UPDATE_SNAPSHOT=1 cargo test -p opencomposer-core registry`.\n\
             // Every action the app's `action` command offers.\n\
             export const ACTIONS = [\n",
        );
        for a in &actions {
            ts.push_str(&format!("  \"{}\",\n", a.name));
        }
        ts.push_str(
            "] as const;\n\n\
             export type ActionName = (typeof ACTIONS)[number];\n\n\
             export interface ActionInfo {\n\
             \x20 /** \"site\": works on one site. \"server\": about this computer or the whole server, so a page\n\
             \x20  *  pinned to one site may not call it. */\n\
             \x20 scope: \"site\" | \"server\";\n\
             \x20 /** Each run goes in the activity log. */\n\
             \x20 logged: boolean;\n\
             \x20 /** \"write\" changes something, here or on the controller; \"destructive\" may take something\n\
             \x20  *  away. A tool tells MCP clients the same. */\n\
             \x20 effect: \"read\" | \"write\" | \"destructive\";\n\
             \x20 /** MCP clients can call it too. */\n\
             \x20 tool: boolean;\n\
             }\n\n\
             export const ACTION_INFO: Record<ActionName, ActionInfo> = {\n",
        );
        for a in &actions {
            let scope = match a.scope {
                Site => "site",
                Server => "server",
            };
            let effect = match a.hints {
                ReadOnly => "read",
                Writes => "write",
                Destructive => "destructive",
            };
            ts.push_str(&format!(
                "  {}: {{ scope: \"{scope}\", logged: {}, effect: \"{effect}\", tool: {} }},\n",
                a.name, a.logged, a.tool
            ));
        }
        ts.push_str("};\n");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/src/api/actions.gen.ts");
        if std::env::var_os("OC_UPDATE_SNAPSHOT").is_some() {
            std::fs::write(path, &ts).unwrap();
            return;
        }
        // A Windows checkout has CRLF line ends.
        let was = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        if was != ts {
            let line = was.lines().zip(ts.lines()).position(|(a, b)| a != b).unwrap_or(was.lines().count().min(ts.lines().count()));
            panic!(
                "ui/src/api/actions.gen.ts is out of date at line {}:\n  was: {}\n  now: {}\nrun `OC_UPDATE_SNAPSHOT=1 cargo test -p opencomposer-core registry` and commit it",
                line + 1,
                was.lines().nth(line).unwrap_or("(end)"),
                ts.lines().nth(line).unwrap_or("(end)")
            );
        }
    }
}
