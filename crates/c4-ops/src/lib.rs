//! Changes to a project, as values.
//!
//! An [`Op`] can be applied to an in-memory [`Project`] to predict its effect (that is
//! what the approval card diffs), and turned into the c4soap calls Composer would send.
//! Prediction also validates: an op that can't apply cleanly to the current snapshot
//! is refused before anyone is asked to approve it.
//!
//! Around it: the built-in agents' data and their ops ([`agents`], [`agent_ops`], [`intercom`],
//! [`user_access`], [`scenes`], [`state_tree`]), programming ([`program`]), keypads and cameras
//! ([`keypad`], [`camera`]), the semantic [`diff`], [`undo`], the driver-swap planner ([`swap`])
//! and the project [`snapshot`] (model plus agents) these all work on.

pub mod agent_ops;
pub mod agents;
pub mod camera;
pub mod diff;
pub mod handover;
pub mod intercom;
pub mod keypad;
pub mod location;
pub mod program;
pub mod repoint;
pub mod retarget;
pub mod scenes;
pub mod routine;
pub mod snapshot;
pub mod state_tree;
pub mod swap;
pub mod undo;
pub mod user_access;

use serde::{Deserialize, Serialize};

use crate::agents::AgentState;
use c4_director::{Applied, Director, DirectorError};
use c4_project::catalog::Catalog;
use c4_project::{Binding, Item, ItemKind, NetworkBinding, Project};
use c4_soap::soap::Call;
use c4_soap::devicecommand::DeviceCommand;

/// `SetRoomVisibility`'s list for "every menu the device is in".
pub const ROOM_LISTS_ALL: &str = "ALL";

/// The user whose room wallpapers Composer sets (and navigators show).
pub const WALLPAPER_USER: &str = "primaryuser";

/// "ginkgo" for `/media/wallpaper/onscreen/default/3.0-l-ginkgo.jpg`; a custom one's file name.
pub fn wallpaper_label(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    // Stock ones are `3.0-<letter>-<name>`.
    match stem.splitn(3, '-').collect::<Vec<_>>()[..] {
        ["3.0", l, name] if l.len() == 1 => name.to_string(),
        _ => file.to_string(),
    }
}

/// The ops `crate::agent_ops` handles, as one pattern.
macro_rules! agent_op {
    () => {
        Op::AddLightingScene { .. }
            | Op::RenameLightingScene { .. }
            | Op::RemoveLightingScene { .. }
            | Op::SetSceneLight { .. }
            | Op::RemoveSceneLight { .. }
            | Op::AddAnnouncement { .. }
            | Op::ModifyAnnouncement { .. }
            | Op::RemoveAnnouncement { .. }
            | Op::AddWakeSleepRoom { .. }
            | Op::ModifyWakeSleepRoom { .. }
            | Op::RemoveWakeSleepRoom { .. }
            | Op::AddPushNotification { .. }
            | Op::ModifyPushNotification { .. }
            | Op::RemovePushNotification { .. }
            | Op::AddEmailTemplate { .. }
            | Op::ModifyEmailTemplate { .. }
            | Op::RemoveEmailTemplate { .. }
            | Op::AddTimer { .. }
            | Op::ModifyTimer { .. }
            | Op::RemoveTimer { .. }
            | Op::SetSceneSettings { .. }
            | Op::SetSceneMemberOptions { .. }
            | Op::AddMacro { .. }
            | Op::RemoveMacro { .. }
            | Op::SetMediaSessionVolume { .. }
            | Op::AddRoomGroup { .. }
            | Op::ModifyRoomGroup { .. }
            | Op::RemoveRoomGroup { .. }
            | Op::AddIntercomGroup { .. }
            | Op::RemoveIntercomGroup { .. }
            | Op::SetIntercomGroupMembers { .. }
            | Op::RenameIntercomGroup { .. }
            | Op::SetIntercomRingType { .. }
            | Op::SetIntercomTimeout { .. }
            | Op::IntercomSetting { .. }
            | Op::AddMediaScene { .. }
            | Op::ModifyMediaScene { .. }
            | Op::RemoveMediaScene { .. }
            | Op::SetMediaSceneOptions { .. }
            | Op::SetAccess { .. }
            | Op::IdentityUser { .. }
            | Op::UiFavorites { .. }
            | Op::SetTouchScreenUi { .. }
    };
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Add a driver to a room. The driver file must already be on the controller.
    AddDevice { room: u32, name: String, driver: String },
    AddRoom { floor: u32, name: String },
    /// Add a site (under the project), building (under a site) or floor (under a building).
    AddLocation { parent: u32, kind: LocationKind, name: String },
    RemoveItem { id: u32 },
    RenameItem { id: u32, name: String },
    MoveItem { id: u32, parent: u32, before: Option<u32> },
    AddConnection {
        consumer_device: u32,
        consumer_binding: u32,
        provider_device: u32,
        provider_binding: u32,
        class: String,
        /// Shown in previews; Director fills in the real name.
        #[serde(default)]
        consumer_name: String,
    },
    RemoveConnection { consumer_device: u32, consumer_binding: u32, class: String },
    /// Identify a device on the network (what Composer's "Identify" does for SDDP).
    /// `device: 0` means the device added earlier in the same batch.
    ///
    /// For an SDDP device, `address` is the discovered device's **USN** (its `uuid` from
    /// `network_status` → `discovered`, format `<Type>-<Host>`, e.g.
    /// `openhc:speakerpoint-speakerpoint-000fff18b81b`) — NOT its IP. The Director stores the
    /// USN and resolves the dial address from it; a bare IP it can't resolve, so the device
    /// stays offline (that silent failure is rejected up front in `predict`).
    AddNetworkBinding { device: u32, binding: u32, address_type: u32, address: String, search_type: String },
    /// Re-identify a unique SDDP device only if both the project and discovery still match.
    RepairNetworkBinding { device: u32, binding: u32, previous: String, detected: String, address: String, search_type: String },
    RemoveNetworkBinding { device: u32, binding: u32 },
    /// Set a driver property (what typing into Composer's property grid does).
    SetProperty { device: u32, name: String, value: String },
    /// Show or hide a device in one of a room's navigator menus (`list` as the room stores it:
    /// `OrderedWatchList`, `OrderedListenList`, `OrderedLightList`…), or in all of them (`ALL`).
    SetRoomVisibility { room: u32, list: String, device: u32, hidden: bool },
    /// Put one of a room's navigator menus in this order: `devices` is every device the menu
    /// lists (room_navigator), first shown first. Hidden ones stay hidden and go after the
    /// shown ones, as Composer sends them.
    SetRoomMenuOrder {
        room: u32,
        list: String,
        devices: Vec<u32>,
        /// The menu's hidden devices, filled in from the snapshot (the call carries each
        /// device's hidden flag; leaving one out would show it).
        #[serde(skip)]
        #[schemars(skip)]
        hidden: Vec<u32>,
    },
    /// Have every navigator (touch screens, remotes, on-screen menus, apps) load its
    /// configuration again, as Composer's File > Refresh Navigators does (c4soap `PIP`; the
    /// controller's web API if Director refuses it). Changes no project data.
    RefreshNavigators,
    /// Add a Custom Buttons menu to the Custom Buttons agent (`agent`). Each button gets a Press
    /// and a Release event for programming.
    AddButtonMenu {
        agent: u32,
        menu: c4_project::navigator::ButtonMenu,
        /// The menu as it will be stored (its place and button ids), worked out from the agent's
        /// menus when proposed.
        #[serde(skip)]
        #[schemars(skip)]
        screen: Option<c4_project::navigator::Screen>,
    },
    /// Change the Custom Buttons menu named `name` in `room` (none: the all-rooms one). Buttons
    /// keep their events; a cleared one goes, with its programming.
    ModifyButtonMenu {
        agent: u32,
        #[serde(default)]
        room: Option<u32>,
        name: String,
        menu: c4_project::navigator::ButtonMenu,
        /// (as it is, as it will be), read from the agent when proposed.
        #[serde(skip)]
        #[schemars(skip)]
        screens: Option<(c4_project::navigator::Screen, c4_project::navigator::Screen)>,
    },
    /// Remove the Custom Buttons menu named `name` in `room` (none: the all-rooms one), with the
    /// programming on its buttons.
    RemoveButtonMenu {
        agent: u32,
        #[serde(default)]
        room: Option<u32>,
        name: String,
        /// The menu as it is, read from the agent when proposed.
        #[serde(skip)]
        #[schemars(skip)]
        was: Option<c4_project::navigator::Screen>,
    },
    /// Replace a room's navigator favorites with `favorites`, in order (`before` is what the
    /// favorites list read for the room, for undo). Refused: how one room's list is stored
    /// isn't known.
    SetFavorites {
        room: u32,
        favorites: Vec<c4_project::navigator::Favorite>,
        #[serde(default)]
        before: Vec<c4_project::navigator::Favorite>,
    },
    /// Add a programming line that sends `command` to `target` when `device`'s `event`
    /// fires. `parent` 0 = top level; `before` 0 = at the end.
    AddCode {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
        target: u32,
        command: String,
        #[serde(default)]
        params: Vec<CodeParam>,
        /// The line as Composer shows it; `NAME` stands for the target.
        display: String,
    },
    /// Remove a programming line (and anything nested under it; an If takes its Else along).
    /// Its AND/OR parts, and those of the lines it takes along, are removed first.
    RemoveCode {
        device: u32,
        event: u32,
        id: u32,
        /// The AND/OR parts that go first, read when the change is proposed.
        #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
        #[schemars(skip)]
        parts: Vec<u32>,
    },
    /// Add an If (or, with `loop`, a While) testing `condition`. Lines inside it are added
    /// with `parent` set to its id, once Director has given it one (a later change).
    /// `display` is filled in from the conditional when left empty.
    AddConditional {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
        #[serde(default)]
        r#loop: bool,
        condition: crate::program::Condition,
        #[serde(default)]
        display: String,
    },
    /// Add an Else to an If: it goes right after the If (`parent` is the If's parent, `before`
    /// the line that follows the If, 0 = the end). Its lines are added inside it.
    AddElse {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
    },
    /// Add a Delay, Stop, Break or comment line.
    AddControl {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
        control: crate::program::Control,
    },
    /// Add a line that sets, toggles or does arithmetic on a variable.
    AddVariableCommand {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
        variable: crate::program::VarRef,
        action: crate::program::VarAction,
        #[serde(default)]
        display: String,
        /// The variable's type, looked up when the change is proposed.
        #[serde(default, skip_serializing_if = "is_zero")]
        #[schemars(skip)]
        var_type: u32,
    },
    /// Move a line (with what's nested under it; an If takes its Else along) to `before`
    /// under `parent` (0 = top level / the end).
    MoveCode {
        device: u32,
        event: u32,
        id: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
    },
    /// Enable or disable a line (Composer's Enable/Disable). A disabled If, While or Else
    /// skips everything inside it.
    SetCodeEnabled { device: u32, event: u32, id: u32, enabled: bool },
    /// Change line `id` in place, keeping its id: a command's parameters, an If or While's
    /// test, a Delay's length, a comment's text; or an AND/OR part (`id` a part's id): its test,
    /// or AND to OR. `line` is what it becomes, as the add op for it takes it. What's inside an
    /// If or While, its AND/OR parts and whether it's enabled stay as they are.
    EditCode { device: u32, event: u32, id: u32, line: crate::program::LineSpec },
    /// Join `condition` on to If `id`'s test with `operator` (Composer's AND/OR), before the
    /// part `before` (an AND or OR of that If; 0 = at the end). `display` is filled in from the
    /// conditional when left empty.
    AddConditionPart {
        device: u32,
        event: u32,
        id: u32,
        #[serde(default)]
        before: u32,
        operator: crate::program::Joiner,
        condition: crate::program::Condition,
        #[serde(default)]
        display: String,
    },
    /// Remove an AND/OR part of an If's test: a test goes with the AND or OR before it, an AND or
    /// OR with the test after it, so the rest stays in order.
    RemoveConditionPart {
        device: u32,
        event: u32,
        id: u32,
        /// The parts that go, read when the change is proposed.
        #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
        #[schemars(skip)]
        ids: Vec<u32>,
    },
    /// Copy lines `ids` of `from_device`'s `from_event` (each with what's nested under it; an
    /// If brings its Else) to `before` under `parent` in `device`'s `event`, which may be the
    /// same event or another device's. The copies are new lines, added one by one.
    CopyCode {
        device: u32,
        event: u32,
        #[serde(default)]
        parent: u32,
        #[serde(default)]
        before: u32,
        from_device: u32,
        from_event: u32,
        ids: Vec<u32>,
        /// The copies, numbered as they are predicted to be added; filled in when proposed (or
        /// by an undo), never taken from outside.
        #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
        #[schemars(skip)]
        lines: Vec<c4_project::CodeItem>,
    },
    /// Send a command to a device now (Composer's device control). Changes no project data.
    SendCommand {
        device: u32,
        command: String,
        #[serde(default)]
        params: Vec<CodeParam>,
    },
    /// Press one of a driver's Actions (Composer's Actions tab). Changes nothing in the
    /// project, but can do anything on the device, so it is approved like a write.
    RunAction { device: u32, command: String },
    /// Add an event to the Scheduler agent (Composer's Scheduler "Add"). Director picks its id,
    /// which is also its event id for programming.
    AddScheduleEntry { agent: u32, entry: crate::agents::ScheduleSpec },
    /// Replace a Scheduler event's settings (Composer's "Edit Entry"). `creator` and
    /// `category` must be the entry's current ones (`agent_view` lists them; usually 0 and "").
    ModifyScheduleEntry {
        agent: u32,
        id: u32,
        entry: crate::agents::ScheduleSpec,
        #[serde(default)]
        creator: u32,
        #[serde(default)]
        category: String,
    },
    /// Remove a Scheduler event, and the programming under it.
    RemoveScheduleEntry { agent: u32, id: u32 },
    /// Add a project variable (Composer's Variables "Add"). It belongs to the Variables agent
    /// (device 100001); Director picks its id, which is also the id of its "changes" event for
    /// programming. `value` defaults to 0 for Number, Float and Boolean (0/1), empty otherwise.
    AddVariable {
        name: String,
        r#type: crate::program::VariableKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// Remove a project variable (get_variables device 100001). Refused while programming
    /// uses it: under its change event, or a line that tests or sets it.
    RemoveVariable { id: u32 },
    // ---- other built-in agents (crate::agent_ops); `agent_view` lists their ids ----
    /// Add an Advanced Lighting scene (Composer's "New Scene"). The agent picks its id.
    AddLightingScene { agent: u32, name: String },
    RenameLightingScene { agent: u32, scene: u32, name: String },
    /// Remove an Advanced Lighting scene, and the programming under its events.
    RemoveLightingScene { agent: u32, scene: u32 },
    /// Put a light (its proxy) in an Advanced Lighting scene, or replace what it does there:
    /// its steps run in order, each after its delay (Composer's scene editor).
    SetSceneLight {
        agent: u32,
        scene: u32,
        light: u32,
        steps: Vec<crate::agents::LightStep>,
        #[serde(skip)]
        #[schemars(skip)]
        now: crate::agent_ops::MemberNow,
    },
    RemoveSceneLight { agent: u32, scene: u32, light: u32 },
    /// Add an announcement (Composer's Announcements "Add"). The agent picks its id.
    AddAnnouncement {
        agent: u32,
        announcement: crate::agents::AnnouncementSpec,
        #[serde(skip)]
        #[schemars(skip)]
        xml: String,
    },
    /// Replace an announcement's settings; what the spec doesn't cover is kept.
    ModifyAnnouncement {
        agent: u32,
        id: u32,
        announcement: crate::agents::AnnouncementSpec,
        #[serde(skip)]
        #[schemars(skip)]
        xml: String,
    },
    /// Remove an announcement, and the programming under its events.
    RemoveAnnouncement { agent: u32, id: u32 },
    /// Set up Wake/Sleep in a room, with Composer's defaults.
    AddWakeSleepRoom { agent: u32, room: u32 },
    /// Replace a room's Wake/Sleep defaults (`id` is the room setup's id from `agent_view`).
    ModifyWakeSleepRoom {
        agent: u32,
        id: u32,
        settings: crate::agents::WakeSleepSpec,
        #[serde(skip)]
        #[schemars(skip)]
        room: u32,
    },
    RemoveWakeSleepRoom { agent: u32, id: u32 },
    AddPushNotification { agent: u32, template: crate::agents::PushTemplateSpec },
    ModifyPushNotification { agent: u32, id: u32, template: crate::agents::PushTemplateSpec },
    RemovePushNotification { agent: u32, id: u32 },
    AddEmailTemplate { agent: u32, template: crate::agents::EmailTemplateSpec },
    ModifyEmailTemplate { agent: u32, id: u32, template: crate::agents::EmailTemplateSpec },
    RemoveEmailTemplate { agent: u32, id: u32 },
    /// Add a timer (Composer's Timers "Add"). The agent picks its id.
    AddTimer { agent: u32, timer: crate::agents::TimerSpec },
    /// Change a timer's name, interval or repeating. A running timer isn't stopped.
    ModifyTimer { agent: u32, id: u32, timer: crate::agents::TimerSpec },
    /// Remove a timer. Refused while programming uses it: under its events, or a line that
    /// starts, stops or tests it.
    RemoveTimer { agent: u32, id: u32 },
    /// Set an Advanced Lighting scene's toggle scene, scene tracking, keypad hold rates and
    /// keypad LED colours (the whole set; start from the scene's `settings` in `agent_view`).
    SetSceneSettings { agent: u32, scene: u32, settings: crate::agents::SceneSettings },
    /// Set how a scene treats one of its lights: flash, ignore ramp and tracking.
    SetSceneMemberOptions { agent: u32, scene: u32, light: u32, options: crate::agents::MemberOptions },
    /// Add a macro (the Macros agent). The agent picks its id; its steps are the programming
    /// under that event id of the agent, added afterwards.
    AddMacro { agent: u32, name: String },
    /// Remove a macro, and the programming that is its steps.
    RemoveMacro { agent: u32, id: u32 },
    /// The Media Sessions agent's upper volume threshold (the agent raises a value below its
    /// minimum to the minimum).
    SetMediaSessionVolume { agent: u32, upper_volume: u32 },
    /// Add a room group (Media Sessions agent): rooms that share media sessions.
    AddRoomGroup { agent: u32, name: String, rooms: Vec<u32> },
    /// Replace a room group's name and rooms. Read it back after: the agent has dropped a room.
    ModifyRoomGroup { agent: u32, id: u32, name: String, rooms: Vec<u32> },
    RemoveRoomGroup { agent: u32, id: u32 },
    /// Add an empty intercom group (Communication agent); set its members with
    /// `SetIntercomGroupMembers`.
    AddIntercomGroup { agent: u32, name: String },
    RemoveIntercomGroup { agent: u32, id: u32 },
    /// Replace an intercom group's members, in order. The group goes by name (the agent keys
    /// members by name); `devices` are intercom device ids from `agent_view`.
    SetIntercomGroupMembers { agent: u32, group: String, devices: Vec<u32> },
    RenameIntercomGroup { agent: u32, id: u32, name: String },
    /// How a call to the group rings its members.
    SetIntercomRingType { agent: u32, group: String, ring_type: crate::intercom::RingType },
    /// How long a call rings before it stops (the "answer" or popup timeout), 10–120 s.
    /// `before` is what it was, for undo.
    SetIntercomTimeout {
        agent: u32,
        seconds: u32,
        #[serde(default)]
        before: Option<u32>,
    },
    /// A Communication Server, external device or Advanced setting of the Communication agent.
    /// Matches what Composer sends; not yet sent to a controller.
    IntercomSetting { agent: u32, change: crate::intercom::IntercomChange },
    /// Add a Media Scene (Media Scenes agent), with no rooms yet.
    AddMediaScene { agent: u32, name: String },
    /// Replace a Media Scene's name and rooms.
    ModifyMediaScene { agent: u32, id: u32, scene: crate::agents::MediaSceneSpec },
    RemoveMediaScene { agent: u32, id: u32 },
    /// A Media Scene's volume and always-active options.
    SetMediaSceneOptions { agent: u32, id: u32, options: crate::agents::MediaSceneOptions },
    /// One Access agent setting for `user` (default the main user, `primaryuser`).
    SetAccess {
        agent: u32,
        #[serde(default = "crate::user_access::default_user")]
        user: String,
        change: crate::user_access::AccessChange,
    },
    /// Add, change or remove an Identity agent user, or clear their preferences or favorites.
    /// Not yet sent to a controller.
    IdentityUser { agent: u32, change: crate::user_access::IdentityChange },
    /// Add experience favorites to every room, or reset every user's favorites, on the UI
    /// Configuration agent (`agent`). Accepted by the Virtual Director, which keeps no favorites.
    UiFavorites { agent: u32, change: crate::user_access::FavoritesChange },
    /// One of a touch screen's UI settings, on its navigator (`uidevice.c4i`). Needs a touch
    /// screen to try; not yet sent to one.
    SetTouchScreenUi { device: u32, setting: crate::user_access::TouchScreenSetting },
    /// Add one of Control4's built-in agents to the project (Composer's Agents › Add). The
    /// project may have one of each.
    AddAgent {
        kind: crate::agents::AgentKind,
        name: String,
        /// The project item it goes under; filled in from the snapshot.
        #[serde(skip)]
        #[schemars(skip)]
        project: u32,
    },
    /// Add a singleton DriverWorks agent at the project root. Use the exact .c4z
    /// filename from agent_catalog. A library install is a separate, visible step.
    AddDriverAgent {
        driver: String,
        name: String,
        #[serde(default)]
        from_library: bool,
        #[serde(skip)]
        #[schemars(skip)]
        project: u32,
    },
    /// Put a driver file on the controller (via its web API, not c4soap). The project is
    /// unchanged until a device uses it.
    InstallDriver {
        filename: String,
        /// Where the file came from, for the approval card.
        source: String,
        #[serde(skip, default)]
        #[schemars(skip)]
        bytes: Vec<u8>,
    },
    /// Delete a driver file from the controller (via its web API). Refused while any device
    /// in the project runs it. The project is unchanged.
    RemoveDriverFile { filename: String },
    /// Put a wallpaper image among the controller's own (dealer) wallpapers, which any room can
    /// use (via its web API). The project is unchanged.
    AddWallpaper {
        name: String,
        #[serde(skip, default)]
        #[schemars(skip)]
        bytes: Vec<u8>,
    },
    /// Delete one of the controller's own (dealer) wallpapers (via its web API). Rooms using it
    /// go back to none; clear those with `SetRoomWallpaper` in the same change.
    RemoveWallpaper { name: String },
    /// The wallpaper a room's navigators show: a controller path as `wallpapers` lists it
    /// (`/media/wallpaper/onscreen/…`), or none. Kept by the Identity agent (`agent`) for the
    /// main user, not in the project. `before` is what it was, for undo.
    SetRoomWallpaper {
        room: u32,
        agent: u32,
        wallpaper: Option<String>,
        #[serde(default)]
        before: Option<String>,
    },
    /// One of a camera's own settings (Composer's Camera Properties), on its camera proxy
    /// (`camera.c4i`). `before` is what it was, for undo; never kept for the password.
    SetCameraSetting {
        camera: u32,
        setting: crate::camera::CameraSetting,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// One part of the project's location (see [`location`]), which sunrise and sunset follow.
    /// `before` is what it was, for undo.
    SetProjectLocation {
        field: crate::location::LocationField,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// Replace a driver devices already use: put the file on the controller, then have its
    /// Driver Update agent swap it in (see [`c4_updates::driver_update`]). `agent` is that agent's
    /// item id; `restart` is what its evaluation said about a Director restart.
    UpdateDriver {
        filename: String,
        source: String,
        agent: u32,
        restart: bool,
        #[serde(skip, default)]
        #[schemars(skip)]
        bytes: Vec<u8>,
    },
    /// Have the Update Manager agent install controller OS `release` from the catalog at
    /// `catalog` (see [`c4_updates`]). Devices already on it are left alone; the rest
    /// update and reboot. `changes` names them for the approval card. Changes no project data,
    /// but gets a restore point: Composer saves a backup before an update too.
    StartOsUpdate { agent: u32, release: String, catalog: String, changes: Vec<String> },
    /// Set a controller logger's level, as Composer's controller Logging tab does (see
    /// [`c4_sysman`]). Changes no project data, so it takes no restore point.
    SetLogLevel { logger: String, level: String },
    /// Have the controller's system manager start, stop, restart, pause or continue a service,
    /// set the clock or zone, or restart the controller (see
    /// [`c4_sysman::SysmanAction`]). Changes no project data, so it takes no restore point.
    ControllerAction { action: c4_sysman::SysmanAction },
    /// Reboot a project secondary only while its approved address and identity still match.
    RebootSecondary { device: u32, address: String, uuid: String },
    /// Enrol the controller in openComposer's own relay at `relay` (`host:port`, see
    /// [`c4_relay`]): install a separate OpenVPN client on it, over the takeover SSH login,
    /// that keeps a tunnel open to the dealer's relay. Never touches Control4's remote access.
    /// Changes no project data.
    RelayEnrol { relay: String },
    /// Take the controller out of openComposer's relay: remove its OpenVPN client and shut its
    /// certificate out at the relay. Changes no project data.
    RelayUnenrol,
    /// Change a file or folder on the controller over the takeover SSH login (see [`c4_files`]):
    /// write, delete, rename, new folder or put back. What it replaces is kept in openComposer's
    /// backups folder for undo. Changes no project data.
    ControllerFile { change: c4_files::FileChange },
    /// Run a shell command on the controller as root over the takeover SSH login, in `cwd` if
    /// given. Approved like Lua (see `propose_command`); can't be undone. Changes no project data.
    ControllerShell {
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    /// Run one event's programming now, or only its line `line`, with openComposer's own runner:
    /// each command goes to its device in order (Director has no call that runs a script). Does
    /// whatever the script does to the equipment; changes no project data, so there is no undo.
    RunScript {
        device: u32,
        event: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
    },
    /// Publish one message on the controller's MQTT broker (see [`c4_mqtt`]), with `retain` to
    /// keep it as the topic's retained message. Changes no project data, and a sent message
    /// can't be taken back, so there is no undo.
    MqttPublish {
        topic: String,
        payload: String,
        #[serde(default)]
        retain: bool,
    },
    /// Add openComposer's CA to the controller's MQTT broker chain (`trust`), or take it back
    /// out, over the takeover SSH login. The file it replaces is kept beside it. The broker reads
    /// the chain at start, so it applies at the next controller restart. Changes no project data.
    BrokerTrust { trust: bool },
    /// Manage the Zigbee mesh (permit-join, remove a node, flash an access point). Changes
    /// no project data; acts on the live mesh, so it is approved like a write. `iddevice` is
    /// the controller's Zigbee server (the Director's device id). See [`c4_zigbee::control`].
    ZigbeeControl { iddevice: u32, action: c4_zigbee::control::ZigbeeAction },
    /// Add, change or delete one channel of a tuner's channel list (Composer's Media › Channels):
    /// a broadcast record in Director's media database, keyed by `device` (the tuner, the item
    /// whose driver declares a `broadcast_search_type`). Not project data. See [`c4_media`].
    MediaChannel { device: u32, change: c4_media::ChannelChange },
    /// Save the controller's digital-media scan settings, scan now, or stop a scan. Untested: no
    /// controller has answered these. See [`c4_media::scan`].
    MediaScan { action: c4_media::scan::ScanAction },
    /// Have the Update Manager agent cancel an OS update that is waiting to start. Untested.
    CancelOsUpdate { agent: u32 },
    /// Add, change or remove a keypad button (Composer's keypad Properties). `keypad` is the
    /// keypad's proxy (get_item → children). See [`crate::keypad`].
    KeypadButton { keypad: u32, change: crate::keypad::KeypadChange },
    /// Empty the project (Composer's Clear Project): every room, device, connection and line of
    /// programming goes. A restore point is taken first.
    ClearProject,
    /// Replace the whole project (Composer's "Load Project"). `xml` is a `<currentstate>`.
    LoadProject {
        label: String,
        #[serde(skip_serializing, default)]
        #[schemars(skip)]
        xml: String,
    },
    /// Change the Z-Wave mesh through the controller's Z-Wave agent (add, remove, remove a
    /// failed node, neighbour update, Z-Wave memory). Changes no project data. Untested: no
    /// controller with Z-Wave has answered it. See [`c4_zwave`].
    ZwaveControl { agent: u32, action: c4_zwave::ZwaveAction },
    /// Zero a Zigbee server's node health counters (reboots, outbound and inbound route
    /// failures), as Composer's Zigbee Health page does. Sent to the controller's web API by
    /// the app. Changes no project data. Untested on a controller.
    ResetZigbeeCounters { server: u32 },
    /// The devices Composer's diagnostics pages leave out (its Network and Zigbee Health
    /// pages): a JSON list of device ids in the Variables agent's variable
    /// `CP-DiagnosticsIgnoredDevices`. `variable` is that variable's id; none creates it.
    /// Verified on the Virtual Director (AddVariable, then ModifyVariable).
    SetDiagnosticsIgnored {
        devices: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variable: Option<u32>,
    },
}

/// The variable Composer keeps its diagnostics ignore list in (Variables agent). A project
/// can hold more than one (Director takes duplicates); the first is the one read and changed.
pub const DIAGNOSTICS_IGNORED: &str = "CP-DiagnosticsIgnoredDevices";

/// The devices in Composer's diagnostics ignore list, as the project holds it now.
pub fn diagnostics_ignored(p: &Project) -> (Option<u32>, Vec<u32>) {
    match p.variables.iter().filter(|v| v.device == crate::program::VARIABLES_AGENT && v.name == DIAGNOSTICS_IGNORED).min_by_key(|v| v.id) {
        Some(v) => (Some(v.id), serde_json::from_str::<Vec<u32>>(v.value.trim()).unwrap_or_default()),
        None => (None, vec![]),
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocationKind {
    Site,
    Building,
    Floor,
}

impl LocationKind {
    pub fn item_kind(self) -> ItemKind {
        match self {
            Self::Site => ItemKind::Site,
            Self::Building => ItemKind::Building,
            Self::Floor => ItemKind::Floor,
        }
    }
    /// Where this kind goes in the hierarchy.
    pub fn parent_kind(self) -> ItemKind {
        match self {
            Self::Site => ItemKind::Project,
            Self::Building => ItemKind::Site,
            Self::Floor => ItemKind::Building,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct CodeParam {
    pub name: String,
    /// STRING, INTEGER, … as the driver declares it.
    #[serde(default = "string_type")]
    pub r#type: String,
    pub value: String,
}

fn string_type() -> String {
    "STRING".into()
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum OpError {
    #[error("no item #{0} in this project")]
    NoSuchItem(u32),
    #[error("{what} must go in a {expected}, but #{id} “{name}” is {actual}")]
    WrongParent { what: &'static str, expected: &'static str, id: u32, name: String, actual: String },
    #[error("“{0}” can't be removed: it is the top of the project")]
    CantRemoveRoot(String),
    #[error("a name can't be empty")]
    EmptyName,
    #[error("can't move “{0}” inside itself")]
    MoveIntoSelf(String),
    #[error("{device} connection #{binding} is already connected to {other}; remove that connection first")]
    AlreadyConnected { device: String, binding: u32, other: String },
    #[error("{device} connection #{binding} has no {class} connection to remove")]
    NotConnected { device: String, binding: u32, class: String },
    #[error("{device} has no network binding #{binding}")]
    NoNetworkBinding { device: String, binding: u32 },
    #[error(
        "can't identify {device} as {search_type} with the IP address {address}: an SDDP device is \
         identified by its USN (e.g. {search_type}-<host>), which the Director resolves to the dial \
         address. A bare IP is not a USN, and the Director leaves the address empty (the device stays \
         offline). Use the discovered device's `uuid` from network_status as the address."
    )]
    IdentifyWithIp { device: String, address: String, search_type: String },
    #[error("no programming line #{id} under that event")]
    NoSuchCode { id: u32 },
    #[error("#{0} is not a Scheduler agent")]
    NotScheduler(u32),
    #[error("the Scheduler has no event #{0}")]
    NoSuchScheduleEntry(u32),
    #[error("scheduled event “{0}” is locked; Composer doesn't allow changing it either")]
    ScheduleEntryLocked(String),
    #[error("{0}")]
    BadScheduleEntry(String),
    #[error("project to load does not parse: {0}")]
    BadProject(String),
    #[error("#{id} “{name}” is not the {want} agent")]
    WrongAgent { id: u32, name: String, want: &'static str },
    #[error("{0}")]
    BadAgentChange(String),
    /// Where a programming line can't go, or what it can't be (crate::program's rules).
    #[error("{0}")]
    Code(String),
    #[error("{filename} is still used by {devices}; remove those devices first")]
    DriverInUse { filename: String, devices: String },
    #[error("“{0}” isn't a driver file name; give the .c4z file's name as controller_drivers lists it")]
    BadDriverFile(String),
    #[error("“{0}” isn't a wallpaper: give a .jpg or .png name, or a path the wallpapers list gives")]
    BadWallpaper(String),
    #[error("#{id} “{name}” isn't a camera: give the camera's camera proxy (driver camera.c4i)")]
    NotACamera { id: u32, name: String },
    #[error("{0}")]
    BadCameraSetting(String),
    #[error("{0}")]
    BadLocation(String),
    #[error("the project has no variable #{0} (get_variables with device 100001 lists them)")]
    NoSuchVariable(u32),
    #[error("{0}")]
    BadVariable(String),
    /// A navigator setting it can't take (c4_project::navigator's rules).
    #[error("{0}")]
    Navigator(String),
    #[error("#{id} “{name}” isn't the Custom Buttons agent ({file})")]
    NotButtonAgent { id: u32, name: String, file: &'static str },
}

/// A name a dealer wallpaper can have: a plain .jpg/.png file name (it becomes part of a path).
pub fn is_wallpaper_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    !name.starts_with('.')
        && name.len() <= 100
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_. ".contains(c))
        && [".jpg", ".jpeg", ".png"].iter().any(|x| l.ends_with(x))
}

/// A wallpaper path a room can be given: one of the controller's own, under `/media/wallpaper/`.
pub fn is_wallpaper_path(path: &str) -> bool {
    path.strip_prefix("/media/wallpaper/onscreen/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(dir, name)| ["default", "custom"].contains(&dir) && is_wallpaper_name(name))
}

/// A name `remove_driver_file` can take: a plain `.c4z` file name. The broker deletes from
/// its .c4z folder by name, so a path or a .c4i name would reach something else or nothing.
pub fn is_driver_file_name(name: &str) -> bool {
    !name.contains(['/', '\\']) && name.len() > 4 && name.to_ascii_lowercase().ends_with(".c4z")
}

/// An agent names a single package, never an arbitrary path or a built-in control.
pub fn is_agent_file_name(name: &str) -> bool {
    is_driver_file_name(name) && name.trim() == name && !name.starts_with('.')
        && !name.contains([':', '<', '>', '"', '?', '*', '|']) && !name.chars().any(char::is_control)
        && agents::AgentKind::from_driver(name).is_none()
}

impl Op {
    /// Whether the op mutates the controller at all (every op does today; kept so
    /// read-like ops can be added without touching the approval path).
    pub fn is_write(&self) -> bool {
        true
    }

    /// Whether the op can change the project. Commands, driver Actions and Zigbee mesh
    /// controls act on equipment only, so a project restore point can't take them back and
    /// isn't taken for them.
    pub fn changes_project(&self) -> bool {
        !matches!(
            self,
            Op::SendCommand { .. }
                | Op::RunAction { .. }
                | Op::ZigbeeControl { .. }
                | Op::MediaChannel { .. }
                | Op::MediaScan { .. }
                | Op::CancelOsUpdate { .. }
                | Op::SetLogLevel { .. }
                | Op::ControllerAction { .. }
                | Op::RebootSecondary { .. }
                | Op::RelayEnrol { .. }
                | Op::RelayUnenrol
                | Op::ControllerFile { .. }
                | Op::ControllerShell { .. }
                | Op::RunScript { .. }
                | Op::MqttPublish { .. }
                | Op::BrokerTrust { .. }
                | Op::RemoveDriverFile { .. }
                | Op::AddWallpaper { .. }
                | Op::RemoveWallpaper { .. }
                | Op::SetRoomWallpaper { .. }
                // Kept in the proxy's state, which a snapshot doesn't model; undo uses `before`.
                | Op::SetCameraSetting { .. }
                // The root item's data, which the model doesn't keep; undo uses `before`.
                | Op::SetProjectLocation { .. }
                | Op::RefreshNavigators
                // Kept by the controller's web API, not the project; undo uses `before`.
                | Op::SetFavorites { .. }
                | Op::UiFavorites { .. }
                | Op::ZwaveControl { .. }
                | Op::ResetZigbeeCounters { .. }
        )
    }

    /// What hasn't been seen from Composer yet, for an op openComposer can model and check but
    /// not send. Approvals refuse these up front, so nothing half-guessed reaches a Director.
    /// Each needs its calls captured on the Virtual Director before it can be sent.
    pub fn not_captured(&self) -> Option<&'static str> {
        match self {
            // Composer has no per-room favorite edit (navigators make their own). The Identity agent's
            // room preferences don't hold them: `GET_LOCATION_PREFERENCES` for `favorites` answers
            // nothing on a controller whose rooms have favorites.
            Op::SetFavorites { .. } => Some("a way to store one room's favorites (Composer only adds or resets them for every room)"),
            _ => None,
        }
    }

    /// Fill in what the op's calls need from the project it is about to be predicted on and
    /// applied to (how many steps a light has in a scene, an announcement's hidden parts).
    /// Approvals call this for every op, in order, on the predicted project.
    pub fn prepare(&mut self, p: &Project, agents: &AgentState) {
        crate::agent_ops::prepare(self, p, agents);
        crate::program::prepare(self, p);
        if let Op::SetRoomMenuOrder { room, list, hidden, .. } = self {
            *hidden = p.rooms.get(room).and_then(|l| l.lists.get(list)).map(|es| es.iter().filter(|e| e.hidden).map(|e| e.device).collect()).unwrap_or_default();
        }
    }

    /// One line for an approval card, in the project's own names.
    pub fn describe(&self, p: &Project, agents: &AgentState) -> String {
        let n = |id: u32| format!("“{}”", owner_name(p, id));
        match self {
            Op::AddDevice { room, name, driver } => format!("Add “{name}” ({driver}) to {}", n(*room)),
            Op::AddAgent { kind, name, .. } => format!("Add the {} agent “{name}” to the project", kind.title()),
            Op::AddDriverAgent { driver, name, .. } => format!("Add “{name}” ({driver}) as a project agent"),
            Op::AddRoom { floor, name } => format!("Add room “{name}” to {}", n(*floor)),
            Op::AddLocation { parent, kind, name } => format!("Add {} “{name}” to {}", kind.item_kind().label(), n(*parent)),
            Op::RemoveItem { id } => {
                let k = p.item(*id).map(|i| i.kind.label()).unwrap_or("item");
                format!("Remove {k} {}", n(*id))
            }
            Op::RenameItem { id, name } => format!("Rename {} to “{name}”", n(*id)),
            Op::MoveItem { id, parent, .. } => format!("Move {} to {}", n(*id), n(*parent)),
            Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, class, .. } => format!(
                "Connect {} #{provider_binding} → {} #{consumer_binding} ({class})",
                n(*provider_device),
                n(*consumer_device)
            ),
            Op::RemoveConnection { consumer_device, consumer_binding, class } => {
                format!("Disconnect {} #{consumer_binding} ({class})", n(*consumer_device))
            }
            Op::RepairNetworkBinding { device, previous, detected, .. } => format!("Refresh {} from {previous} to {detected}", n(*device)),
            Op::AddNetworkBinding { device, address, search_type, .. } => {
                let who = if *device == 0 { "the new device".to_string() } else { n(*device) };
                format!("Identify {who} as {search_type} at {address}")
            }
            Op::RemoveNetworkBinding { device, .. } => format!("Remove network identity of {}", n(*device)),
            Op::SetProperty { device, name, value } => {
                let shown = if c4_project::is_sensitive_property(name) { c4_project::REDACTED } else { value.as_str() };
                format!("Set {} property “{name}” to “{shown}”", n(*device))
            }
            Op::SetRoomVisibility { room, list, device, hidden } => {
                let (verb, prep) = if *hidden { ("Hide", "from") } else { ("Show", "in") };
                if list == ROOM_LISTS_ALL {
                    format!("{verb} {} {prep} every menu in {}", n(*device), n(*room))
                } else {
                    format!("{verb} {} {prep} the {} menu of {}", n(*device), c4_project::room_menu_label(list), n(*room))
                }
            }
            Op::SetRoomMenuOrder { room, list, devices, .. } => {
                let first: Vec<String> = devices.iter().take(3).map(|d| n(*d)).collect();
                let more = if devices.len() > 3 { ", …" } else { "" };
                format!("Reorder the {} menu of {}: {}{more}", c4_project::room_menu_label(list), n(*room), first.join(", "))
            }
            Op::RefreshNavigators => "Refresh every navigator (touch screens, remotes, on-screen menus and apps)".to_string(),
            Op::AddButtonMenu { menu, .. } => {
                let buttons = menu.buttons.iter().filter(|b| !b.trim().is_empty()).count();
                let room = menu.room.map_or_else(|| "every room".to_string(), |r| n(r));
                format!("Add Custom Buttons menu “{}” to {room} ({buttons} button{})", menu.name.trim(), if buttons == 1 { "" } else { "s" })
            }
            Op::ModifyButtonMenu { name, menu, .. } => {
                let renamed = if menu.name.trim() != name.trim() { format!(", now “{}”", menu.name.trim()) } else { String::new() };
                format!("Change Custom Buttons menu “{}”{renamed}", name.trim())
            }
            Op::RemoveButtonMenu { name, room, .. } => {
                let room = room.map_or_else(|| "every room".to_string(), |r| n(r));
                format!("Remove Custom Buttons menu “{}” from {room}", name.trim())
            }
            Op::SetFavorites { room, favorites, before } => {
                format!("Set the favorites of {}: {} (was {})", n(*room), favorites.len(), before.len())
            }
            Op::RunAction { device, command } => format!("Run action “{command}” on {}", n(*device)),
            // Lua is shown whole: the card is where the code gets read before it runs.
            Op::SendCommand { device, command, params } if command.trim().eq_ignore_ascii_case("LUA_COMMANDS") => {
                let code = params.iter().find(|p| p.name.eq_ignore_ascii_case("COMMANDS")).map(|p| p.value.as_str()).unwrap_or("");
                format!("Run Lua in {}: {code}", n(*device))
            }
            Op::SendCommand { device, command, params } => {
                let ps: Vec<String> = params.iter().map(|p| format!("{}={}", p.name, p.value)).collect();
                let ps = if ps.is_empty() { String::new() } else { format!(" ({})", ps.join(", ")) };
                format!("Send {command}{ps} to {}", n(*device))
            }
            Op::AddCode { device, target, display, .. } => {
                format!("Add to {} programming: “{}”", n(*device), display.replace("NAME", &p.name_of(*target)))
            }
            Op::RemoveCode { device, event, id, .. } => format!("Remove “{}” from {} programming", code_text(p, *device, *event, *id), n(*device)),
            Op::AddConditional { device, r#loop, condition, display, .. } => {
                let shown = if display.is_empty() { condition.display(if *r#loop { "While" } else { "If" }, None) } else { display.clone() };
                format!("Add to {} programming: “{}”", n(*device), crate::program::render(&shown, condition.device(), p))
            }
            Op::AddElse { device, .. } => format!("Add an Else to {} programming", n(*device)),
            Op::AddControl { device, control, .. } => format!("Add to {} programming: “{}”", n(*device), control.parts().1),
            Op::AddVariableCommand { device, variable, action, display, var_type, .. } => {
                let shown = if display.is_empty() { action.display(variable, *var_type) } else { display.clone() };
                format!("Add to {} programming: “{}”", n(*device), crate::program::render(&shown, variable.device, p))
            }
            Op::MoveCode { device, event, id, .. } => format!("Move “{}” in {} programming", code_text(p, *device, *event, *id), n(*device)),
            Op::EditCode { device, event, id, line } => {
                let (_, target, display, _) = line.parts();
                format!("Change “{}” to “{}” in {} programming", own_text(p, *device, *event, *id), crate::program::render(&display, target, p), n(*device))
            }
            Op::AddConditionPart { device, event, id, operator, condition, display, .. } => {
                let shown = if display.is_empty() { condition.display("", None) } else { display.clone() };
                format!(
                    "Add “{} {}” to “{}” in {} programming",
                    operator.word(),
                    crate::program::render(&shown, condition.device(), p),
                    code_text(p, *device, *event, *id),
                    n(*device)
                )
            }
            Op::RemoveConditionPart { device, event, id, ids } => {
                let code = p.programming.get(&c4_project::event_key(*device, *event));
                let found = code.and_then(|c| crate::program::find_part(c, *id));
                match found {
                    Some((owner, _)) => {
                        let gone: Vec<String> = owner
                            .expression
                            .iter()
                            .filter(|x| if ids.is_empty() { x.id == *id } else { ids.contains(&x.id) })
                            .map(|x| crate::program::render(&x.display, x.device, p))
                            .collect();
                        format!("Remove “{}” from “{}” in {} programming", gone.join(" "), crate::program::code_text(owner, p), n(*device))
                    }
                    None => format!("Remove AND/OR part #{id} from {} programming", n(*device)),
                }
            }
            Op::CopyCode { device, event, from_device, from_event, ids, lines, .. } => {
                let mut all = Vec::new();
                crate::program::ids(lines, &mut all);
                let count = if all.is_empty() { ids.len() } else { all.len() };
                let what = match lines.first() {
                    Some(l) if count == 1 => format!("“{}”", crate::program::code_text(l, p)),
                    _ => format!("{count} lines"),
                };
                let from = if (from_device, from_event) == (device, event) { String::new() } else { format!(" from {}", event_label(p, *from_device, *from_event)) };
                format!("Copy {what}{from} into {}", event_label(p, *device, *event))
            }
            Op::SetCodeEnabled { device, event, id, enabled } => format!(
                "{} “{}” in {} programming",
                if *enabled { "Enable" } else { "Disable" },
                code_text(p, *device, *event, *id),
                n(*device)
            ),
            Op::AddScheduleEntry { agent, entry } => {
                format!("Add scheduled event “{}” to {}: {} at {}", entry.name, n(*agent), entry.repeat_text(), entry.time_text())
            }
            Op::ModifyScheduleEntry { agent, id, entry, .. } => {
                let old = agents.schedules.get(agent).and_then(|es| es.iter().find(|e| e.id == *id)).map(|e| e.spec.name.clone());
                format!("Change scheduled event “{}” in {}", old.unwrap_or_else(|| entry.name.clone()), n(*agent))
            }
            Op::RemoveScheduleEntry { agent, id } => {
                let old = agents.schedules.get(agent).and_then(|es| es.iter().find(|e| e.id == *id)).map(|e| e.spec.name.clone());
                format!("Remove scheduled event “{}” from {}", old.unwrap_or_else(|| format!("#{id}")), n(*agent))
            }
            Op::AddVariable { name, r#type, value } => {
                let t = crate::program::var_type::label(r#type.code());
                match r#type.initial_value(value.as_deref()) {
                    Ok(v) if !v.is_empty() => format!("Add {t} variable “{}” = “{v}”", name.trim()),
                    _ => format!("Add {t} variable “{}”", name.trim()),
                }
            }
            Op::RemoveVariable { id } => {
                let name = p.variables.iter().find(|v| v.device == crate::program::VARIABLES_AGENT && v.id == *id).map(|v| v.name.clone());
                format!("Remove variable “{}”", name.unwrap_or_else(|| format!("#{id}")))
            }
            agent_op!() => crate::agent_ops::describe(self, p, agents).unwrap_or_default(),
            Op::ZigbeeControl { iddevice, action } => action.describe(*iddevice),
            Op::MediaChannel { device, change } => change.describe(&n(*device)),
            Op::MediaScan { action } => action.describe(),
            Op::CancelOsUpdate { .. } => "Cancel the OS update waiting to start (untested)".into(),
            Op::KeypadButton { keypad, change } => change.describe(&n(*keypad)),
            Op::InstallDriver { filename, source, bytes } => {
                format!("Install driver file {filename} ({} KB) from {source}", bytes.len().div_ceil(1024))
            }
            Op::RemoveDriverFile { filename } => format!("Delete driver file {filename} from the controller"),
            Op::AddWallpaper { name, bytes } => format!("Add wallpaper {name} ({} KB) to the controller", bytes.len().div_ceil(1024)),
            Op::RemoveWallpaper { name } => format!("Delete wallpaper {name} from the controller"),
            Op::SetRoomWallpaper { room, wallpaper, .. } => match wallpaper {
                Some(w) => format!("Show wallpaper {} in {}", wallpaper_label(w), n(*room)),
                None => format!("Clear the wallpaper of {}", n(*room)),
            },
            Op::SetCameraSetting { camera, setting, value, before } => {
                let label = setting.label();
                if setting.is_secret() {
                    format!("Change the camera password of {}", n(*camera))
                } else {
                    let shown = |v: &str| setting.normalize(v).unwrap_or_else(|_| v.to_string());
                    let was = before.as_deref().map(|b| format!(" (was {})", shown(b))).unwrap_or_default();
                    format!("Set the camera {label} of {} to {}{was}", n(*camera), shown(value))
                }
            }
            Op::SetProjectLocation { field, value, before } => {
                let shown = |v: &str| if v.is_empty() { "none".to_string() } else { field.normalize(v).unwrap_or_else(|_| v.to_string()) };
                let was = before.as_deref().map(|b| format!(" (was {})", shown(b))).unwrap_or_default();
                format!("Set the project's {} to {}{was}", field.label(), shown(value))
            }
            Op::UpdateDriver { filename, source, bytes, restart, .. } => {
                let using = p.devices_running(filename).count();
                format!(
                    "Update driver {filename} ({} KB) from {source}; {} use{} it{}",
                    bytes.len().div_ceil(1024),
                    if using == 1 { "1 device".to_string() } else { format!("{using} devices") },
                    if using == 1 { "s" } else { "" },
                    if *restart { "; Director will restart" } else { "" }
                )
            }
            Op::StartOsUpdate { release, changes, .. } => {
                format!("Update {} to OS {release}; they restart", if changes.is_empty() { "devices".to_string() } else { changes.join(", ") })
            }
            Op::LoadProject { label, .. } => format!("Replace the whole project with {label}"),
            Op::ClearProject => "Clear the whole project: every room, device, connection and line of programming".into(),
            Op::ZwaveControl { action, .. } => action.describe(),
            Op::ResetZigbeeCounters { server } => format!("Reset the Zigbee node health counters on {} (untested)", n(*server)),
            Op::SetDiagnosticsIgnored { devices, .. } if devices.is_empty() => "Leave no device out of Composer's diagnostics".into(),
            Op::SetDiagnosticsIgnored { devices, .. } => {
                let names: Vec<String> = devices.iter().map(|d| n(*d)).collect();
                format!("Leave {} out of Composer's diagnostics", names.join(", "))
            }
            Op::SetLogLevel { logger, level } => format!("Set the controller's {logger} log level to {level}"),
            Op::ControllerAction { action } => action.describe(),
            Op::RebootSecondary { device, address, .. } => format!("Reboot secondary controller {} at {address} (attached equipment unavailable for several minutes)", n(*device)),
            Op::RelayEnrol { relay } => {
                format!("Enrol the controller in openComposer's relay at {relay}: it keeps its own tunnel open to it")
            }
            Op::RelayUnenrol => "Take the controller out of openComposer's relay".to_string(),
            Op::ControllerFile { change } => change.describe(),
            Op::ControllerShell { command, cwd: Some(d) } => format!("Run on the controller as root, in {d}: {command}"),
            Op::ControllerShell { command, cwd: None } => format!("Run on the controller as root: {command}"),
            Op::RunScript { device, event, line: None } => {
                format!("Run {} programming for event {event} now, each command in turn. It moves the devices it names", n(*device))
            }
            Op::RunScript { device, event, line: Some(id) } => {
                format!("Run “{}” from {} programming now. It moves the device it names", code_text(p, *device, *event, *id), n(*device))
            }
            Op::MqttPublish { topic, payload, retain } => {
                let shown: String = payload.chars().take(200).collect();
                let more = if payload.chars().count() > 200 { "…" } else { "" };
                let kept = if *retain { ", retained: it stays on the broker for every later subscriber until replaced" } else { ", not retained" };
                format!("Publish to MQTT topic “{topic}”{kept}. Message: {shown}{more}. A sent message can't be taken back, so this has no undo")
            }
            Op::BrokerTrust { trust: true } => "Add openComposer's certificate authority to the controller's MQTT broker chain (the original is backed up). It takes effect when the controller next restarts".into(),
            Op::BrokerTrust { trust: false } => "Put back the controller's MQTT broker chain without openComposer's certificate authority. It takes effect when the controller next restarts".into(),
        }
    }

    /// Apply to a copy of the project. Ids for new items are guesses (Director assigns
    /// them), which is fine for a preview.
    pub fn predict(&self, p: &mut Project, agents: &mut AgentState) -> Result<(), OpError> {
        match self {
            Op::AddAgent { kind, name, project } => {
                non_empty(name)?;
                let file = kind.driver_file();
                if let Some(have) = p.items.values().find(|i| i.kind == ItemKind::Agent && i.driver.as_deref().and_then(crate::agents::AgentKind::from_driver) == Some(*kind)) {
                    return Err(OpError::BadAgentChange(format!("the project already has the {} agent (#{} “{}”)", kind.title(), have.id, have.name)));
                }
                let parent = if *project != 0 { *project } else { p.root.ok_or(OpError::NoSuchItem(0))? };
                let id = next_id(p);
                insert(p, Item { id, name: name.trim().into(), kind: ItemKind::Agent, parent: Some(parent), children: vec![], driver: Some(file.into()), properties: Default::default() });
                if let Some(empty) = crate::agents::AgentData::empty(*kind) {
                    agents.agent_data.insert(id, empty);
                } else {
                    agents.schedules.insert(id, vec![]);
                }
            }
            Op::AddDriverAgent { driver, name, project, .. } => {
                non_empty(name)?;
                let parent = agent_ops::driver_agent_root(p, *project, driver)?;
                let id = next_id(p);
                insert(p, Item { id, name: name.trim().into(), kind: ItemKind::Agent, parent: Some(parent), children: vec![], driver: Some(driver.clone()), properties: Default::default() });
            }
            Op::AddDevice { room, name, driver } => {
                expect_kind(p, *room, &[ItemKind::Room], "a device", "room")?;
                non_empty(name)?;
                // Project membership remains authoritative when the web API is unavailable.
                if p.devices_running(driver).any(|i| i.kind == ItemKind::Agent) {
                    return Err(OpError::BadAgentChange(format!("{driver} is already a project agent. Choose a room driver.")));
                }
                let id = next_id(p);
                insert(p, Item {
                    id,
                    name: name.clone(),
                    kind: ItemKind::Device,
                    parent: Some(*room),
                    children: vec![],
                    driver: Some(driver.clone()),
                    properties: Default::default(),
                });
            }
            Op::AddRoom { floor, name } => {
                expect_kind(p, *floor, &[ItemKind::Floor], "a room", "floor")?;
                non_empty(name)?;
                let id = next_id(p);
                insert(p, Item {
                    id,
                    name: name.clone(),
                    kind: ItemKind::Room,
                    parent: Some(*floor),
                    children: vec![],
                    driver: Some("roomdevice.c4i".into()),
                    properties: Default::default(),
                });
            }
            Op::AddLocation { parent, kind, name } => {
                let (want, label) = (kind.parent_kind(), kind.parent_kind().label());
                expect_kind(p, *parent, &[want], kind.item_kind().label_static(), label)?;
                non_empty(name)?;
                let id = next_id(p);
                insert(p, Item {
                    id,
                    name: name.clone(),
                    kind: kind.item_kind(),
                    parent: Some(*parent),
                    children: vec![],
                    driver: None,
                    properties: Default::default(),
                });
            }
            Op::RemoveItem { id } => {
                let it = p.item(*id).ok_or(OpError::NoSuchItem(*id))?;
                if it.parent.is_none() || it.kind == ItemKind::Project {
                    return Err(OpError::CantRemoveRoot(it.name.clone()));
                }
                let parent = it.parent;
                let gone = p.subtree(*id);
                for g in &gone {
                    p.items.remove(g);
                }
                if let Some(pp) = parent.and_then(|x| p.items.get_mut(&x)) {
                    pp.children.retain(|c| c != id);
                }
                p.bindings.retain(|b| !gone.contains(&b.consumer_device) && !gone.contains(&b.provider_device));
                p.network_bindings.retain(|n| !gone.contains(&n.device));
                p.variables.retain(|v| !gone.contains(&v.device));
                p.programming.retain(|k, _| {
                    let dev: u32 = k.split(':').next().and_then(|d| d.parse().ok()).unwrap_or(0);
                    !gone.contains(&dev)
                });
                for code in p.programming.values_mut() {
                    prune_code(code, &gone);
                }
            }
            Op::RenameItem { id, name } => {
                non_empty(name)?;
                p.items.get_mut(id).ok_or(OpError::NoSuchItem(*id))?.name = name.clone();
            }
            Op::MoveItem { id, parent, before } => {
                let it = p.item(*id).ok_or(OpError::NoSuchItem(*id))?.clone();
                let target = p.item(*parent).ok_or(OpError::NoSuchItem(*parent))?;
                let allowed: &[ItemKind] = match it.kind {
                    ItemKind::Device => &[ItemKind::Room],
                    ItemKind::Room => &[ItemKind::Floor],
                    ItemKind::Floor => &[ItemKind::Building],
                    ItemKind::Building => &[ItemKind::Site],
                    _ => &[],
                };
                if !allowed.contains(&target.kind) {
                    return Err(OpError::WrongParent {
                        what: "this item",
                        expected: allowed.first().map(|k| k.label()).unwrap_or("different place"),
                        id: target.id,
                        name: target.name.clone(),
                        actual: with_article(target.kind.label()),
                    });
                }
                if p.subtree(*id).contains(parent) {
                    return Err(OpError::MoveIntoSelf(it.name));
                }
                if let Some(old) = it.parent.and_then(|x| p.items.get_mut(&x)) {
                    old.children.retain(|c| c != id);
                }
                let np = p.items.get_mut(parent).unwrap();
                let pos = before.and_then(|b| np.children.iter().position(|c| *c == b)).unwrap_or(np.children.len());
                np.children.insert(pos, *id);
                p.items.get_mut(id).unwrap().parent = Some(*parent);
            }
            Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, class, consumer_name } => {
                p.item(*consumer_device).ok_or(OpError::NoSuchItem(*consumer_device))?;
                p.item(*provider_device).ok_or(OpError::NoSuchItem(*provider_device))?;
                if let Some(b) = p
                    .bindings
                    .iter()
                    .find(|b| b.consumer_device == *consumer_device && b.consumer_binding == *consumer_binding && b.classes.contains(class))
                {
                    return Err(OpError::AlreadyConnected {
                        device: p.name_of(*consumer_device),
                        binding: *consumer_binding,
                        other: p.name_of(b.provider_device),
                    });
                }
                p.bindings.push(Binding {
                    consumer_device: *consumer_device,
                    consumer_binding: *consumer_binding,
                    provider_device: *provider_device,
                    provider_binding: *provider_binding,
                    consumer_name: consumer_name.clone(),
                    classes: vec![class.clone()],
                });
                p.bindings.sort();
            }
            Op::RemoveConnection { consumer_device, consumer_binding, class } => {
                let before = p.bindings.len();
                p.bindings.retain(|b| {
                    !(b.consumer_device == *consumer_device && b.consumer_binding == *consumer_binding && b.classes.contains(class))
                });
                if p.bindings.len() == before {
                    return Err(OpError::NotConnected {
                        device: p.name_of(*consumer_device),
                        binding: *consumer_binding,
                        class: class.clone(),
                    });
                }
            }
            Op::RepairNetworkBinding { device, binding, previous, detected, address, search_type } => {
                let b = p.network_bindings.iter_mut().find(|b| b.device == *device && b.binding == *binding &&
                    b.address_type == 1 && b.address == *previous && b.uuid.eq_ignore_ascii_case(address) && b.search_type == *search_type)
                    .ok_or_else(|| OpError::BadAgentChange("The original network binding changed. Check discovery again.".into()))?;
                b.address = detected.clone();
            }
            Op::AddNetworkBinding { device, binding, address_type, address, search_type } => {
                // The approval runner resolves "the new device" before prediction.
                p.item(*device).ok_or(OpError::NoSuchItem(*device))?;
                // An SDDP identify (type 1, a `vendor:model` search type) must carry the device's
                // USN as the address — the Director stores it and resolves the dial address from it.
                // A bare IP is the common mistake: the Director can't resolve it and the device
                // stays offline, silently. A USN is never a bare IP, so catch it here.
                if *address_type == 1 && search_type.contains(':') && address.parse::<std::net::Ipv4Addr>().is_ok() {
                    return Err(OpError::IdentifyWithIp {
                        device: p.name_of(*device),
                        address: address.clone(),
                        search_type: search_type.clone(),
                    });
                }
                p.network_bindings.retain(|n| !(n.device == *device && n.binding == *binding));
                p.network_bindings.push(NetworkBinding {
                    device: *device,
                    binding: *binding,
                    address_type: *address_type,
                    address: address.clone(),
                    uuid: address.clone(),
                    search_type: search_type.clone(),
                    status: String::new(),
                });
            }
            Op::RemoveNetworkBinding { device, binding } => {
                let before = p.network_bindings.len();
                p.network_bindings.retain(|n| !(n.device == *device && n.binding == *binding));
                if p.network_bindings.len() == before {
                    return Err(OpError::NoNetworkBinding { device: p.name_of(*device), binding: *binding });
                }
            }
            Op::SetProperty { device, name, value } => {
                p.items.get_mut(device).ok_or(OpError::NoSuchItem(*device))?.properties.insert(name.clone(), value.clone());
            }
            Op::RunAction { device, .. } | Op::SendCommand { device, .. } => {
                p.item(*device).ok_or(OpError::NoSuchItem(*device))?;
            }
            Op::AddCode { device, event, parent, before, target, command, params, display } => {
                event_owner(p, *device, *event)?;
                p.item(*target).ok_or(OpError::NoSuchItem(*target))?;
                crate::agent_ops::check_timer_line(agents, *target, params)?;
                let code = p.programming.entry(c4_project::event_key(*device, *event)).or_default();
                let id = max_code_id(code) + 1;
                let line = c4_project::CodeItem {
                    id,
                    kind: 1,
                    device: *target,
                    // Director stores Composer's template with NAME in it; views fill it in.
                    display: display.clone(),
                    enabled: true,
                    cmdcond: line_command(command, params),
                    children: vec![],
                    expression: vec![],
                };
                place(code, *parent, *before, line)?;
            }
            Op::SetRoomVisibility { room, list, device, hidden } => {
                let r = p.item(*room).ok_or(OpError::NoSuchItem(*room))?;
                if r.kind != ItemKind::Room {
                    return Err(OpError::WrongParent { what: "A menu setting", expected: "room", id: r.id, name: r.name.clone(), actual: r.kind.label().into() });
                }
                p.item(*device).ok_or(OpError::NoSuchItem(*device))?;
                let lists = p.rooms.entry(*room).or_default();
                if list == ROOM_LISTS_ALL {
                    // Every menu that lists the device; Director lists a device only where it fits.
                    for entry in lists.lists.values_mut().flatten().filter(|e| e.device == *device) {
                        entry.hidden = *hidden;
                    }
                } else {
                    let entries = lists.lists.entry(list.clone()).or_default();
                    match entries.iter_mut().find(|e| e.device == *device) {
                        Some(e) => e.hidden = *hidden,
                        None => entries.push(c4_project::RoomListEntry { device: *device, order: u32::MAX, hidden: *hidden }),
                    }
                }
            }
            Op::SetRoomMenuOrder { room, list, devices, .. } => {
                if c4_project::navigator::order_command(list).is_none() {
                    return Err(OpError::Navigator(format!("the {} menu's order can't be set (no command for it)", c4_project::room_menu_label(list))));
                }
                let r = p.item(*room).ok_or(OpError::NoSuchItem(*room))?;
                if r.kind != ItemKind::Room {
                    return Err(OpError::WrongParent { what: "A menu order", expected: "room", id: r.id, name: r.name.clone(), actual: r.kind.label().into() });
                }
                let name = r.name.clone();
                let entries = p.rooms.get_mut(room).and_then(|l| l.lists.get_mut(list)).filter(|es| !es.is_empty()).ok_or_else(|| {
                    OpError::Navigator(format!("“{name}” has no {} menu with devices in it to order", c4_project::room_menu_label(list)))
                })?;
                // Stored as sent (seen on the Virtual Director): the shown ones in this order,
                // then the hidden ones, numbered from 1.
                c4_project::navigator::set_order(entries, devices).map_err(OpError::Navigator)?;
                let hidden: Vec<u32> = entries.iter().filter(|e| e.hidden).map(|e| e.device).collect();
                for (d, order, _) in c4_project::navigator::sent_order(devices, &hidden) {
                    if let Some(e) = entries.iter_mut().find(|e| e.device == d) {
                        e.order = order;
                    }
                }
            }
            // Acts on the navigators only.
            Op::RefreshNavigators => {}
            // The agent's menus are read when proposed (the screen fields); a button that goes
            // takes its Press and Release programming with it.
            Op::AddButtonMenu { agent, menu, screen } => {
                expect_button_agent(p, *agent)?;
                menu.validate().map_err(OpError::Navigator)?;
                if let Some(room) = menu.room {
                    expect_kind(p, room, &[ItemKind::Room], "a Custom Buttons menu", "room")?;
                }
                screen.as_ref().ok_or_else(unread_buttons)?;
            }
            Op::ModifyButtonMenu { agent, menu, screens, .. } => {
                expect_button_agent(p, *agent)?;
                menu.validate().map_err(OpError::Navigator)?;
                let (was, now) = screens.as_ref().ok_or_else(unread_buttons)?;
                for b in was.buttons.iter().filter(|b| !now.buttons.iter().any(|n| n.id == b.id)) {
                    drop_button_code(p, *agent, b.id);
                }
            }
            Op::RemoveButtonMenu { agent, name, was, .. } => {
                expect_button_agent(p, *agent)?;
                non_empty(name)?;
                for b in &was.as_ref().ok_or_else(unread_buttons)?.buttons {
                    drop_button_code(p, *agent, b.id);
                }
            }
            Op::SetFavorites { room, favorites, .. } => {
                expect_kind(p, *room, &[ItemKind::Room], "Favorites", "room")?;
                c4_project::navigator::check_favorites(*room, favorites).map_err(OpError::Navigator)?;
            }
            Op::RemoveCode { device, event, id, .. } => {
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                part_guard(code, *id, "remove it with remove_condition_part")?;
                // Director removes an If's Else with it; the parts go first (see `calls`).
                crate::program::detach(code, *id).ok_or(OpError::NoSuchCode { id: *id })?;
            }
            Op::AddConditional { device, event, parent, before, r#loop, condition, display } => {
                if let crate::program::Condition::Device { target, .. } = condition {
                    p.item(*target).ok_or(OpError::NoSuchItem(*target))?;
                }
                let word = if *r#loop { "While" } else { "If" };
                let display = if display.is_empty() { condition.display(word, None) } else { display.clone() };
                let kind = if *r#loop { crate::program::kind::LOOP } else { crate::program::kind::CONDITIONAL };
                add_line(p, *device, *event, *parent, *before, kind, condition.device(), display, condition.xml())?;
            }
            Op::AddElse { device, event, parent, before } => {
                add_line(p, *device, *event, *parent, *before, crate::program::kind::ELSE, crate::program::SYSTEM_DEVICE, "Else".into(), String::new())?;
            }
            Op::AddControl { device, event, parent, before, control } => {
                let (kind, display, xml) = control.parts();
                add_line(p, *device, *event, *parent, *before, kind, crate::program::SYSTEM_DEVICE, display, xml)?;
            }
            Op::AddVariableCommand { device, event, parent, before, variable, action, display, var_type } => {
                let display = if display.is_empty() { action.display(variable, *var_type) } else { display.clone() };
                let xml = action.xml(variable, *var_type);
                add_line(p, *device, *event, *parent, *before, crate::program::kind::COMMAND, variable.device, display, xml)?;
            }
            Op::MoveCode { device, event, id, parent, before } => {
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                part_guard(code, *id, "it moves with its If")?;
                let it = crate::program::find(code, *id).ok_or(OpError::NoSuchCode { id: *id })?;
                if it.kind == crate::program::kind::ELSE {
                    return Err(OpError::Code("an Else moves with its If; move the If instead".into()));
                }
                let moving = crate::program::detach(code, *id).ok_or(OpError::NoSuchCode { id: *id })?;
                let mut inside = Vec::new();
                crate::program::ids(&moving, &mut inside);
                if inside.contains(parent) || (*before != 0 && inside.contains(before)) {
                    return Err(OpError::Code("a line can't be moved inside itself".into()));
                }
                let siblings = crate::program::siblings_mut(code, *parent).map_err(OpError::Code)?;
                let pos = crate::program::position(siblings, *before, moving[0].kind).map_err(OpError::Code)?;
                for (k, m) in moving.into_iter().enumerate() {
                    siblings.insert(pos + k, m);
                }
            }
            Op::EditCode { device, event, id, line } => {
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                crate::program::edit(code, *id, line).map_err(OpError::Code)?;
            }
            Op::AddConditionPart { device, event, id, before, operator, condition, display } => {
                if let crate::program::Condition::Device { target, .. } = condition {
                    p.item(*target).ok_or(OpError::NoSuchItem(*target))?;
                }
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                let test = condition_part(condition, display);
                crate::program::add_part(code, *id, *before, *operator, test).map_err(OpError::Code)?;
            }
            Op::RemoveConditionPart { device, event, id, .. } => {
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                crate::program::remove_part(code, *id).map_err(OpError::Code)?;
            }
            Op::CopyCode { device, event, parent, before, from_device, from_event, ids, lines } => {
                event_owner(p, *device, *event)?;
                let mut copies = if lines.is_empty() {
                    let from = p.programming.get(&c4_project::event_key(*from_device, *from_event)).map(Vec::as_slice).unwrap_or_default();
                    crate::program::copy_lines(from, ids).map_err(OpError::Code)?
                } else {
                    lines.clone()
                };
                let mut used = Vec::new();
                crate::program::devices_in(&copies, &mut used);
                if let Some(d) = used.into_iter().find(|d| *d != crate::program::SYSTEM_DEVICE && *d != crate::program::VARIABLES_AGENT && p.item(*d).is_none()) {
                    return Err(OpError::NoSuchItem(d));
                }
                let code = p.programming.entry(c4_project::event_key(*device, *event)).or_default();
                let mut next = max_code_id(code) + 1;
                crate::program::renumber(&mut copies, &mut next);
                for line in copies {
                    place(code, *parent, *before, line)?;
                }
            }
            Op::SetCodeEnabled { device, event, id, enabled } => {
                let code = p.programming.get_mut(&c4_project::event_key(*device, *event)).ok_or(OpError::NoSuchCode { id: *id })?;
                // Director answers success and changes nothing (seen on the Virtual Director).
                part_guard(code, *id, "switch its If off instead")?;
                let it = crate::program::find_mut(code, *id).ok_or(OpError::NoSuchCode { id: *id })?;
                if it.kind == crate::program::kind::COMMENT {
                    return Err(OpError::Code("comments can't be disabled (Composer doesn't offer it either)".into()));
                }
                it.enabled = *enabled;
            }
            Op::AddScheduleEntry { agent, entry } => {
                let entries = schedule_of(p, agents, *agent)?;
                check_entry(entries, entry, None)?;
                // Director numbers entries from a counter that never goes back; any unused
                // id is as good for a preview (the diff matches added entries by name).
                let id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                entries.push(crate::agents::ScheduleEntry {
                    id,
                    spec: entry.clone(),
                    locked: false,
                    hidden: false,
                    creator: 0,
                    category: String::new(),
                    next: None,
                });
            }
            Op::ModifyScheduleEntry { agent, id, entry, creator, category } => {
                let entries = schedule_of(p, agents, *agent)?;
                check_entry(entries, entry, Some(*id))?;
                let e = entries.iter_mut().find(|e| e.id == *id).ok_or(OpError::NoSuchScheduleEntry(*id))?;
                if e.locked {
                    return Err(OpError::ScheduleEntryLocked(e.spec.name.clone()));
                }
                // Another agent's entry (Update Manager's nightly check…) is found by its
                // creator; writing it back without one would orphan it.
                if (e.creator, e.category.as_str()) != (*creator, category.as_str()) {
                    return Err(OpError::BadScheduleEntry(format!(
                        "“{}” has creator {} and category “{}”; pass those unchanged",
                        e.spec.name, e.creator, e.category
                    )));
                }
                e.spec = entry.clone();
            }
            Op::RemoveScheduleEntry { agent, id } => {
                let entries = schedule_of(p, agents, *agent)?;
                let pos = entries.iter().position(|e| e.id == *id).ok_or(OpError::NoSuchScheduleEntry(*id))?;
                if entries[pos].locked {
                    return Err(OpError::ScheduleEntryLocked(entries[pos].spec.name.clone()));
                }
                entries.remove(pos);
                p.programming.remove(&c4_project::event_key(*agent, *id));
            }
            Op::AddVariable { name, r#type, value } => {
                let agent = crate::program::VARIABLES_AGENT;
                let name = name.trim();
                non_empty(name)?;
                let value = r#type.initial_value(value.as_deref()).map_err(OpError::BadVariable)?;
                // Director takes a second variable of the same name; Composer's list and every
                // line that names it couldn't tell them apart.
                if p.variables.iter().any(|v| v.device == agent && same_name(&v.name, name)) {
                    return Err(OpError::BadVariable(format!("the project already has a variable named “{name}”")));
                }
                // Director numbers them from a counter; any unused id does for a preview (the
                // diff matches added variables by name).
                let id = p.variables.iter().filter(|v| v.device == agent).map(|v| v.id).max().unwrap_or(0) + 1;
                p.variables.push(c4_project::Variable {
                    device: agent,
                    id,
                    name: name.to_string(),
                    var_type: r#type.code(),
                    readonly: false,
                    hidden: false,
                    description: String::new(),
                    value,
                });
            }
            Op::RemoveVariable { id } => {
                let agent = crate::program::VARIABLES_AGENT;
                let pos = p.variables.iter().position(|v| v.device == agent && v.id == *id).ok_or(OpError::NoSuchVariable(*id))?;
                let uses = crate::program::variable_uses(p, crate::program::VarRef { device: agent, id: *id });
                if !uses.is_empty() {
                    let at: Vec<String> = uses.iter().map(|(d, e)| event_label(p, *d, *e)).collect();
                    return Err(OpError::BadVariable(format!(
                        "“{}” is used in programming ({}); remove those lines first",
                        p.variables[pos].name,
                        at.join("; ")
                    )));
                }
                p.variables.remove(pos);
                p.programming.remove(&c4_project::event_key(agent, *id));
            }
            agent_op!() => crate::agent_ops::predict(self, p, agents).unwrap_or(Ok(()))?,
            // Mesh management changes no project data (like SendCommand); just validate it.
            Op::ZigbeeControl { action, .. } => action.validate().map_err(OpError::BadAgentChange)?,
            // The channels live in the media database, not the project: approvals check the
            // change against the tuner's list as it is when it's sent.
            Op::MediaChannel { device, change } => {
                p.item(*device).ok_or(OpError::NoSuchItem(*device))?;
                change.validate().map_err(OpError::BadAgentChange)?;
            }
            Op::MediaScan { action } => action.validate().map_err(OpError::BadAgentChange)?,
            Op::CancelOsUpdate { agent } => {
                p.item(*agent).ok_or(OpError::NoSuchItem(*agent))?;
            }
            // The buttons live on the keypad, not in the project; approvals check the change
            // against the keypad's buttons as they are now.
            Op::KeypadButton { keypad, change } => {
                p.item(*keypad).ok_or(OpError::NoSuchItem(*keypad))?;
                change.validate().map_err(OpError::BadAgentChange)?;
            }
            Op::InstallDriver { .. } | Op::UpdateDriver { .. } | Op::StartOsUpdate { .. } => {}
            Op::SetLogLevel { logger, level } => {
                c4_sysman::check_logger(logger).and_then(|_| c4_sysman::check_level(level)).map_err(|e| OpError::BadAgentChange(e.to_string()))?
            }
            Op::RebootSecondary { device, address, uuid } => {
                if !p.network_bindings.iter().any(|b| b.device == *device && b.address == *address && b.uuid == *uuid && b.address_type == 1) {
                    return Err(OpError::BadAgentChange("Controller identity changed. Refresh maintenance.".into()));
                }
            }
            Op::ControllerAction { action } => action.validate().map_err(OpError::BadAgentChange)?,
            Op::RelayEnrol { relay } => {
                c4_relay::Endpoint::parse(relay).map_err(|e| OpError::BadAgentChange(e.to_string()))?;
            }
            Op::RelayUnenrol => {}
            Op::ControllerFile { change } => change.clone().check().map_err(OpError::BadAgentChange)?,
            Op::RunScript { device, event, line } => {
                let code = p
                    .programming
                    .get(&c4_project::event_key(*device, *event))
                    .filter(|c| !c.is_empty())
                    .ok_or_else(|| OpError::BadAgentChange(format!("nothing is programmed under event {event} of {}", p.name_of(*device))))?;
                if let Some(id) = line {
                    crate::program::find(code, *id).ok_or(OpError::NoSuchCode { id: *id })?;
                }
            }
            Op::ControllerShell { command, .. } => {
                if command.trim().is_empty() {
                    return Err(OpError::BadAgentChange("no command was given".into()));
                }
                if let Some(why) = c4_files::command::refusal(command) {
                    return Err(OpError::BadAgentChange(why));
                }
            }
            Op::MqttPublish { topic, payload, .. } => {
                c4_mqtt::topic::check_topic(topic)
                    .and_then(|_| c4_mqtt::topic::check_payload(payload.as_bytes()))
                    .map_err(OpError::BadAgentChange)?;
            }
            Op::BrokerTrust { .. } => {}
            Op::AddWallpaper { name, .. } | Op::RemoveWallpaper { name } => {
                if !is_wallpaper_name(name) {
                    return Err(OpError::BadWallpaper(name.clone()));
                }
            }
            Op::SetCameraSetting { camera, setting, value, .. } => {
                let c = p.item(*camera).ok_or(OpError::NoSuchItem(*camera))?;
                if !c.driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(crate::camera::CAMERA_PROXY)) {
                    return Err(OpError::NotACamera { id: c.id, name: c.name.clone() });
                }
                setting.normalize(value).map_err(OpError::BadCameraSetting)?;
            }
            Op::SetProjectLocation { field, value, .. } => {
                field.normalize(value).map_err(OpError::BadLocation)?;
            }
            Op::SetRoomWallpaper { room, agent, wallpaper, .. } => {
                let r = p.item(*room).ok_or(OpError::NoSuchItem(*room))?;
                if r.kind != ItemKind::Room {
                    return Err(OpError::WrongParent { what: "A wallpaper", expected: "room", id: r.id, name: r.name.clone(), actual: r.kind.label().into() });
                }
                p.item(*agent).ok_or(OpError::NoSuchItem(*agent))?;
                if let Some(w) = wallpaper.as_ref().filter(|w| !is_wallpaper_path(w)) {
                    return Err(OpError::BadWallpaper(w.clone()));
                }
            }
            Op::RemoveDriverFile { filename } => {
                if !is_driver_file_name(filename) {
                    return Err(OpError::BadDriverFile(filename.clone()));
                }
                let users: Vec<String> = p.devices_running(filename).map(|i| format!("#{} “{}”", i.id, p.name_of(i.id))).collect();
                if !users.is_empty() {
                    return Err(OpError::DriverInUse { filename: filename.clone(), devices: users.join(", ") });
                }
            }
            Op::LoadProject { xml, .. } => {
                *p = Project::parse(xml).map_err(|e| OpError::BadProject(e.to_string()))?;
            }
            // Director keeps the root and its built-in agents.
            Op::ClearProject => {
                let root = p.root;
                p.items.retain(|id, i| Some(*id) == root || i.kind == ItemKind::Agent);
                let kept: std::collections::BTreeSet<u32> = p.items.keys().copied().collect();
                for i in p.items.values_mut() {
                    i.children.retain(|c| kept.contains(c));
                }
                p.bindings.clear();
                p.network_bindings.clear();
                p.programming.clear();
                // The diagnostics ignore list is Composer's, not the dealer's: it stays.
                p.variables.retain(|v| kept.contains(&v.device) && (v.device != crate::program::VARIABLES_AGENT || v.name == DIAGNOSTICS_IGNORED));
                p.rooms.clear();
            }
            Op::ZwaveControl { agent, action } => {
                p.item(*agent).ok_or(OpError::NoSuchItem(*agent))?;
                action.validate().map_err(OpError::BadAgentChange)?;
            }
            Op::ResetZigbeeCounters { server } => {
                p.item(*server).ok_or(OpError::NoSuchItem(*server))?;
            }
            Op::SetDiagnosticsIgnored { devices, variable } => {
                let agent = crate::program::VARIABLES_AGENT;
                if let Some(d) = devices.iter().find(|d| p.item(**d).is_none()) {
                    return Err(OpError::NoSuchItem(*d));
                }
                let value = diagnostics_value(devices);
                let first = diagnostics_ignored(p).0;
                match (variable, p.variables.iter_mut().find(|v| v.device == agent && v.name == DIAGNOSTICS_IGNORED && Some(v.id) == first)) {
                    (Some(id), Some(v)) if v.id == *id => v.value = value,
                    (Some(id), _) => return Err(OpError::NoSuchVariable(*id)),
                    (None, Some(_)) => return Err(OpError::BadVariable(format!("the project already has {DIAGNOSTICS_IGNORED}; change it by its id"))),
                    (None, None) => {
                        let id = p.variables.iter().filter(|v| v.device == agent).map(|v| v.id).max().unwrap_or(0) + 1;
                        p.variables.push(c4_project::Variable {
                            device: agent,
                            id,
                            name: DIAGNOSTICS_IGNORED.into(),
                            var_type: 1,
                            readonly: false,
                            // Asked for hidden, as Composer does; the Virtual Director keeps it visible.
                            hidden: false,
                            description: DIAGNOSTICS_DESCRIPTION.into(),
                            value,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// The calls Composer sends for this op. `AddRoom` needs a room definition copied
    /// from an existing room, which [`c4_director::Director::apply`] supplies.
    pub fn calls(&self, room_template: Option<&str>) -> Vec<Call> {
        match self {
            // As Composer adds a built-in agent, checked on the 3.3.3 Virtual Director: a
            // system-component item naming the agent's driver in `<control>`, without its
            // extension (AddDevice can't load an agent's driver). A project's root is item 1.
            Op::AddAgent { kind, name, project } => vec![agent_ops::add_call(*project, name)
                .xml("data", format!(
                    r"<item><itemdata><large_image>devices_sm\c4.gif</large_image><small_image>devices_sm\c4.gif</small_image></itemdata><devicedata><control>{}</control></devicedata></item>",
                    kind.control()
                ))
                .num("idagent", 0)],
            // Observed on OS 4.3. The empty data parameter is a string, not item XML.
            Op::AddDriverAgent { driver, name, project, .. } => vec![agent_ops::add_call(*project, name)
                .str("data", "")
                .num("idagent", 0)
                .str("c4z_name", driver)],
            Op::AddDevice { room, name, driver } => {
                // Composer names the parameter after the file type; Director treats a
                // c4z_name as a .c4z whatever its extension says.
                let param = if driver.to_ascii_lowercase().ends_with(".c4i") { "c4i_name" } else { "c4z_name" };
                vec![Call::new("AddDevice").num("idparent", *room).str("name", name).str(param, driver)]
            }
            Op::AddLocation { parent, kind, name } => vec![
                Call::new("AddItem")
                    .num("idparent", *parent)
                    .str("name", name)
                    .num("type", kind.item_kind().code())
                    .xml("data", room_template.unwrap_or("<item><itemdata /></item>")),
            ],
            Op::AddRoom { floor, name } => vec![
                Call::new("AddItem")
                    .num("idparent", *floor)
                    .str("name", name)
                    .num("type", ItemKind::Room.code())
                    .xml("data", room_template.unwrap_or_default()),
            ],
            Op::RemoveItem { id } => vec![Call::new("RemoveItem").num("iditem", *id)],
            Op::RenameItem { id, name } => vec![Call::new("EditItemName").num("iditem", *id).str("name", name)],
            Op::MoveItem { id, parent, before } => vec![
                Call::new("MoveItem").num("idItem", *id).num("idparent", *parent).num("idbeforeitem", before.unwrap_or(0)),
            ],
            Op::AddConnection { consumer_device, consumer_binding, provider_device, provider_binding, class, .. } => vec![
                Call::new("AddBinding")
                    .num("idproviderdevice", *provider_device)
                    .num("idproviderbinding", *provider_binding)
                    .num("idconsumerdevice", *consumer_device)
                    .num("idconsumerbinding", *consumer_binding)
                    .str("class", class),
            ],
            Op::RemoveConnection { consumer_device, consumer_binding, class } => vec![
                Call::new("RemoveBinding")
                    .num("idconsumerdevice", *consumer_device)
                    .num("idconsumerbinding", *consumer_binding)
                    .str("class", class),
            ],
            Op::RepairNetworkBinding { .. } => vec![], // approved after a fresh discovery check
            Op::AddNetworkBinding { device, binding, address_type, address, search_type } => vec![
                Call::new("AddNetworkBinding")
                    .num("idDevice", *device)
                    .num("networkbindingid", *binding)
                    .num("type", *address_type)
                    .str("address", address)
                    .str("searchtype", search_type),
            ],
            Op::RemoveNetworkBinding { device, binding } => vec![
                Call::new("RemoveNetworkBinding").num("iddevice", *device).num("networkbindingid", *binding),
            ],
            Op::SetProperty { device, name, value } => {
                let e = c4_soap::xml::escape;
                let cmd = format!(
                    r#"<devicecommand owneridtype="" owneriditem="-1"><command>UPDATE_PROPERTY</command><params><param><name>Name</name><value type="STRING"><static>{}</static></value></param><param><name>Value</name><value type="STRING"><static>{}</static></value></param></params></devicecommand>"#,
                    e(name),
                    e(value)
                );
                vec![Call::new("SendToDevice").num("iddevice", *device).xml("data", cmd)]
            }
            Op::AddCode { device, event, parent, before, target, command, params, display } => {
                vec![
                    Call::new("AddCodeItem")
                        .num("iddevice", *device)
                        .num("idevent", *event)
                        .num("idparentcodeitem", *parent)
                        .num("idbeforecodeitem", *before)
                        .num("idcreator", 0)
                        .num("type", 1)
                        .num("idcmdconddevice", *target)
                        .str("displayname", display)
                        .xml("cmdcond", line_command(command, params)),
                ]
            }
            // The room driver's own command, as Snap One's public driver library sends it
            // (`C4:SendToDevice(room, "SET_DEVICE_HIDDEN_STATE", {PROXY_GROUP, DEVICE_ID, IS_HIDDEN})`).
            // IS_HIDDEN is `True`/`False`: an EA-1 on OS 3.3 reads lower-case "true" as not hidden.
            Op::SetRoomVisibility { room, list, device, hidden } => {
                let cmd = DeviceCommand::new("SET_DEVICE_HIDDEN_STATE")
                    .param("PROXY_GROUP", "STRING", list)
                    .param("DEVICE_ID", "INT", device.to_string())
                    .param("IS_HIDDEN", "BOOL", if *hidden { "True" } else { "False" });
                vec![Call::new("SendToDevice").num("iddevice", *room).xml("data", cmd)]
            }
            // Composer's Refresh Navigators; checked on the Virtual Director (it answers result 1).
            Op::RefreshNavigators => vec![Call::new("PIP")],
            // To the room itself, every device with its place and hidden flag, as checked on the
            // Virtual Director.
            Op::SetRoomMenuOrder { room, list, devices, hidden } => {
                let Some(command) = c4_project::navigator::order_command(list) else { return vec![] };
                let data = c4_project::navigator::order_xml(devices, hidden);
                vec![Call::new("SendToDevice").num("iddevice", *room).xml("data", DeviceCommand::new(command).param("DEVICE_DATA_XML", "XML", data))]
            }
            // To the agent, as checked on the Virtual Director: it raises an event added (or
            // removed) for each button's Press and Release.
            Op::AddButtonMenu { agent, screen: Some(s), .. } => vec![button_call(*agent, "ADD_SCREEN", &[("SCREEN_XML", "XML", &s.to_xml())])],
            Op::ModifyButtonMenu { agent, screens: Some((_, s)), .. } => vec![button_call(*agent, "EDIT_SCREEN", &[("SCREEN_XML", "XML", &s.to_xml())])],
            Op::RemoveButtonMenu { agent, was: Some(s), .. } => {
                vec![button_call(*agent, "REMOVE_SCREEN", &[("ROOM_ID", "INTEGER", &s.room.to_string()), ("SCREEN_ID", "INTEGER", &s.id.to_string())])]
            }
            // Unread menus are refused by predict; favorites by `not_captured`.
            Op::AddButtonMenu { .. } | Op::ModifyButtonMenu { .. } | Op::RemoveButtonMenu { .. } | Op::SetFavorites { .. } => vec![],
            Op::SendCommand { device, command, params } => {
                let e = c4_soap::xml::escape;
                let ps: String = params
                    .iter()
                    .map(|p| format!(r#"<param><name>{}</name><value type="{}"><static>{}</static></value></param>"#, e(&p.name), e(&p.r#type), e(&p.value)))
                    .collect();
                let cmd = format!(r#"<devicecommand owneridtype="" owneriditem="-1"><command>{}</command><params>{ps}</params></devicecommand>"#, e(command));
                vec![Call::new("SendToDevice").num("iddevice", *device).xml("data", cmd)]
            }
            // Parts first: removing a While with parts left its first part behind as a line of
            // its own on the Virtual Director.
            Op::RemoveCode { device, event, id, parts } => parts
                .iter()
                .chain(std::iter::once(id))
                .map(|x| Call::new("RemoveCodeItem").num("iddevice", *device).num("idevent", *event).num("idcodeitem", *x))
                .collect(),
            Op::AddConditional { device, event, parent, before, r#loop, condition, display } => {
                let kind = if *r#loop { crate::program::kind::LOOP } else { crate::program::kind::CONDITIONAL };
                let display = if display.is_empty() { condition.display(if *r#loop { "While" } else { "If" }, None) } else { display.clone() };
                vec![add_code_item(*device, *event, *parent, *before, kind, condition.device(), &display, &condition.xml())]
            }
            Op::AddElse { device, event, parent, before } => {
                vec![add_code_item(*device, *event, *parent, *before, crate::program::kind::ELSE, crate::program::SYSTEM_DEVICE, "Else", "")]
            }
            Op::AddControl { device, event, parent, before, control } => {
                let (kind, display, xml) = control.parts();
                vec![add_code_item(*device, *event, *parent, *before, kind, crate::program::SYSTEM_DEVICE, &display, &xml)]
            }
            Op::AddVariableCommand { device, event, parent, before, variable, action, display, var_type } => {
                let display = if display.is_empty() { action.display(variable, *var_type) } else { display.clone() };
                let xml = action.xml(variable, *var_type);
                vec![add_code_item(*device, *event, *parent, *before, crate::program::kind::COMMAND, variable.device, &display, &xml)]
            }
            // Parameter names from Director's own string table; checked on the 3.3.3 Virtual
            // Director (an unknown name is ignored, not refused: `enabled` silently disables).
            Op::MoveCode { device, event, id, parent, before } => vec![
                Call::new("MoveCodeItem")
                    .num("iddevice", *device)
                    .num("idevent", *event)
                    .num("idcodeitem", *id)
                    .num("idnewparentcodeitem", *parent)
                    .num("idbeforecodeitem", *before),
            ],
            Op::SetCodeEnabled { device, event, id, enabled } => vec![
                Call::new("EnableCodeItem").num("iddevice", *device).num("idevent", *event).num("idcodeitem", *id).bool("enable", *enabled),
            ],
            // Lines added here are named by their predicted ids; `apply` swaps in Director's.
            Op::CopyCode { device, event, .. } => {
                let real = std::collections::HashMap::new();
                self.code_steps().unwrap_or_default().iter().map(|s| s.call(*device, *event, &real)).collect()
            }
            // Checked on the 3.3.3 Virtual Director: the line keeps its id, what's inside it and its
            // parts. Without `idcodeitemdevice` the line's device becomes 0; the text is `display`.
            Op::EditCode { device, event, id, line } => {
                let (_, target, display, cmdcond) = line.parts();
                vec![
                    Call::new("UpdateCodeItemCommand")
                        .num("iddevice", *device)
                        .num("idevent", *event)
                        .num("idcodeitem", *id)
                        .num("idcodeitemdevice", target)
                        .str("display", &display)
                        .xml("cmdcond", cmdcond),
                ]
            }
            Op::AddConditionPart { device, event, id, before, operator, condition, display } => {
                let test = condition_part(condition, display);
                vec![
                    add_to_expression(*device, *event, *id, *before, crate::program::kind::OPERATOR, crate::program::SYSTEM_DEVICE, operator.word(), ""),
                    add_to_expression(*device, *event, *id, *before, test.kind, test.device, &test.display, &test.cmdcond),
                ]
            }
            Op::RemoveConditionPart { device, event, id, ids } => {
                let gone = if ids.is_empty() { std::slice::from_ref(id) } else { ids.as_slice() };
                gone.iter().map(|x| Call::new("RemoveCodeItem").num("iddevice", *device).num("idevent", *event).num("idcodeitem", *x)).collect()
            }
            Op::RunAction { device, command } => {
                let cmd = format!(
                    r#"<devicecommand owneridtype="" owneriditem="-1"><command>LUA_ACTION</command><params><param><name>ACTION</name><value type="STRING"><static>{}</static></value></param></params></devicecommand>"#,
                    c4_soap::xml::escape(command)
                );
                vec![Call::new("SendToDevice").num("iddevice", *device).xml("data", cmd)]
            }
            Op::AddScheduleEntry { agent, entry } => {
                let cmd = DeviceCommand::new("ADD_ENTRY").param("ENTRY_XML", "XML", entry.to_xml(0, 0, "", false));
                vec![Call::new("SendToDevice").num("iddevice", *agent).xml("data", cmd)]
            }
            Op::ModifyScheduleEntry { agent, id, entry, creator, category } => {
                let cmd = DeviceCommand::new("MODIFY_ENTRY").param("ENTRY_XML", "XML", entry.to_xml(*id, *creator, category, false));
                vec![Call::new("SendToDevice").num("iddevice", *agent).xml("data", cmd)]
            }
            Op::RemoveScheduleEntry { agent, id } => {
                let cmd = DeviceCommand::new("DELETE_ENTRY").param("EVENT_ID", "INT", id.to_string());
                vec![Call::new("SendToDevice").num("iddevice", *agent).xml("data", cmd)]
            }
            // Parameters as Director took them on a 3.4.3 controller; it answers AddVariable with
            // the new id, bare.
            Op::AddVariable { name, r#type, value } => vec![
                Call::new("AddVariable")
                    .str("name", name.trim())
                    .num("type", r#type.code())
                    .str("value", r#type.initial_value(value.as_deref()).unwrap_or_default()),
            ],
            Op::RemoveVariable { id } => vec![Call::new("RemoveVariable").num("idvariable", *id)],
            agent_op!() => crate::agent_ops::calls(self).unwrap_or_default(),
            Op::ZigbeeControl { iddevice, action } => action.calls(*iddevice),
            // Sent by `Director::channel_change` and `Director::media_scan`, which check them
            // and wait for Director's events; listed here for what they are.
            Op::MediaChannel { device, change } => vec![change.call(*device)],
            Op::MediaScan { action } => vec![action.call()],
            Op::CancelOsUpdate { agent } => vec![c4_updates::cancel_call(*agent)],
            Op::KeypadButton { keypad, change } => change.calls(*keypad),
            // Sent by the app: the file goes over the web API, then the agent call is async.
            Op::InstallDriver { .. } | Op::UpdateDriver { .. } | Op::RemoveDriverFile { .. } => vec![],
            Op::AddWallpaper { .. } | Op::RemoveWallpaper { .. } => vec![],
            // What Composer's Camera Properties sends: one command, the value as a STRING.
            Op::SetCameraSetting { camera, setting, value, .. } => {
                let v = setting.normalize(value).unwrap_or_else(|_| value.clone());
                vec![Call::new("SendToDevice").num("iddevice", *camera).xml("data", setting.device_command(&v))]
            }
            Op::SetProjectLocation { field, value, .. } => {
                vec![field.call(&field.normalize(value).unwrap_or_else(|_| value.clone()))]
            }
            // What Composer's UI Configuration agent sends the Identity agent: the file, then
            // where to crop it (1920×1080; portrait shows the middle 608 columns).
            Op::SetRoomWallpaper { room, agent, wallpaper, .. } => {
                let (file, w, h, portrait) = match wallpaper {
                    Some(f) => (f.as_str(), "1920", "1080", "656"),
                    None => ("", "-1", "-1", "-1"),
                };
                let mut prefs = vec![("wallpaper", file)];
                if wallpaper.is_some() {
                    prefs.push(("use_user_wallpaper", "False"));
                }
                prefs.extend([("wallpaper_x_offset", "0"), ("wallpaper_y_offset", "0"), ("wallpaper_width", w), ("wallpaper_height", h), ("wallpaper_portrait_x_pos", portrait)]);
                let room = room.to_string();
                prefs
                    .into_iter()
                    .map(|(name, value)| {
                        let cmd = DeviceCommand::new("SET_LOCATION_PREFERENCE")
                            .param("LOCATION_ID", "INTEGER", room.as_str())
                            .param("NAME", "STRING", name)
                            .param("USERNAME", "STRING", WALLPAPER_USER)
                            .param("VALUE", "STRING", value);
                        Call::new("SendToDevice").num("iddevice", *agent).xml("data", cmd)
                    })
                    .collect()
            }
            // Async, so `Director::start_os_update` sends it rather than `send_calls`.
            Op::StartOsUpdate { .. } => vec![],
            // Not Director's: the app sends it to the controller's system manager.
            Op::SetLogLevel { .. } | Op::ControllerAction { .. } | Op::RebootSecondary { .. } => vec![],
            // Sent by the app: Z-Wave goes async to the agent, the counters to the web API.
            Op::ZwaveControl { .. } | Op::ResetZigbeeCounters { .. } => vec![],
            // What Composer sends (it creates the list the first time a device is left out).
            Op::SetDiagnosticsIgnored { devices, variable: Some(id) } => {
                vec![Call::new("ModifyVariable").num("idvariable", *id).str("value", diagnostics_value(devices))]
            }
            Op::SetDiagnosticsIgnored { devices, variable: None } => vec![
                Call::new("AddVariable")
                    .str("name", DIAGNOSTICS_IGNORED)
                    .str("value", diagnostics_value(devices))
                    .num("type", 1)
                    .num("readonly", 0)
                    .num("hidden", 1)
                    .str("description", DIAGNOSTICS_DESCRIPTION),
            ],
            // Not Director's: the app installs or removes the controller side over SSH.
            Op::RelayEnrol { .. } | Op::RelayUnenrol => vec![],
            // Not Director's: the app runs these over SSH.
            Op::ControllerFile { .. } | Op::ControllerShell { .. } => vec![],
            // Not one call: the app sends each command of the script itself (run_programming).
            Op::RunScript { .. } => vec![],
            // Not Director's: the app publishes on the controller's MQTT broker.
            Op::MqttPublish { .. } => vec![],
            // Not Director's: the app changes the broker's chain over SSH.
            Op::BrokerTrust { .. } => vec![],
            // What Composer's Clear Project sends; Director answers once the project is empty.
            Op::ClearProject => vec![Call::new("New").timeout(std::time::Duration::from_secs(120))],
            Op::LoadProject { xml, .. } => {
                let body = xml.trim_start();
                let body = match body.strip_prefix("<?xml") {
                    Some(rest) => rest.split_once("?>").map(|(_, r)| r.trim_start()).unwrap_or(body),
                    None => body,
                };
                vec![
                    Call::new("Download").xml("project", body).timeout(std::time::Duration::from_secs(300)),
                    Call::new("ReloadDatabase").timeout(std::time::Duration::from_secs(120)),
                ]
            }
        }
    }
}

fn with_article(word: &str) -> String {
    let an = word.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {word}", if an { "an" } else { "a" })
}

fn next_id(p: &mut Project) -> u32 {
    let max = p.items.keys().copied().filter(|k| *k < 100_000).max().unwrap_or(0);
    p.next_item_id = p.next_item_id.max(max) + 1;
    p.next_item_id
}

fn insert(p: &mut Project, item: Item) {
    if let Some(parent) = item.parent.and_then(|x| p.items.get_mut(&x)) {
        parent.children.push(item.id);
    }
    p.items.insert(item.id, item);
}

fn non_empty(name: &str) -> Result<(), OpError> {
    if name.trim().is_empty() { Err(OpError::EmptyName) } else { Ok(()) }
}

fn expect_kind(p: &Project, id: u32, kinds: &[ItemKind], what: &'static str, expected: &'static str) -> Result<(), OpError> {
    let it = p.item(id).ok_or(OpError::NoSuchItem(id))?;
    if kinds.contains(&it.kind) {
        Ok(())
    } else {
        Err(OpError::WrongParent { what, expected, id, name: it.name.clone(), actual: with_article(it.kind.label()) })
    }
}

/// `agent` is the project's Custom Buttons agent, or why not.
fn unread_buttons() -> OpError {
    OpError::Navigator("the Custom Buttons agent's menus couldn't be read, so nothing was sent; try again".into())
}

/// Programming on a Custom Buttons button's Press (`id`) and Release (`id + 1`) events, which go
/// with the button.
fn drop_button_code(p: &mut Project, agent: u32, id: u32) {
    p.programming.remove(&c4_project::event_key(agent, id));
    p.programming.remove(&c4_project::event_key(agent, id + 1));
}

fn button_call(agent: u32, command: &str, params: &[(&str, &str, &str)]) -> Call {
    Call::new("SendToDevice").num("iddevice", agent).xml("data", DeviceCommand::new(command).params(params.iter().copied()))
}

fn expect_button_agent(p: &Project, agent: u32) -> Result<(), OpError> {
    let it = p.item(agent).ok_or(OpError::NoSuchItem(agent))?;
    if it.driver.as_deref().is_some_and(c4_project::navigator::is_button_agent) {
        Ok(())
    } else {
        Err(OpError::NotButtonAgent { id: agent, name: it.name.clone(), file: c4_project::navigator::BUTTON_AGENT })
    }
}

/// The entries of a Scheduler agent, or why `agent` isn't one.
fn schedule_of<'a>(p: &Project, agents: &'a mut AgentState, agent: u32) -> Result<&'a mut Vec<crate::agents::ScheduleEntry>, OpError> {
    let it = p.item(agent).ok_or(OpError::NoSuchItem(agent))?;
    let is_scheduler = it.driver.as_deref().and_then(crate::agents::AgentKind::from_driver) == Some(crate::agents::AgentKind::Scheduler);
    if !is_scheduler {
        return Err(OpError::NotScheduler(agent));
    }
    Ok(agents.schedules.entry(agent).or_default())
}

/// Composer's "Edit Entry" checks, plus its rule that names are unique.
fn check_entry(entries: &[crate::agents::ScheduleEntry], e: &crate::agents::ScheduleSpec, own: Option<u32>) -> Result<(), OpError> {
    e.validate().map_err(OpError::BadScheduleEntry)?;
    let taken = entries.iter().any(|x| Some(x.id) != own && x.spec.name.trim().eq_ignore_ascii_case(e.name.trim()));
    if taken {
        return Err(OpError::BadScheduleEntry(format!("the Scheduler already has an event named “{}”", e.name.trim())));
    }
    Ok(())
}

fn max_code_id(code: &[c4_project::CodeItem]) -> u32 {
    crate::program::max_id(code)
}

/// Put a new line into a script where `parent`/`before` say, by Director's rules (inside an
/// If, While or Else only; nothing between an If and its Else).
fn place(code: &mut Vec<c4_project::CodeItem>, parent: u32, before: u32, line: c4_project::CodeItem) -> Result<(), OpError> {
    let siblings = crate::program::siblings_mut(code, parent).map_err(OpError::Code)?;
    let pos = crate::program::position(siblings, before, line.kind).map_err(OpError::Code)?;
    siblings.insert(pos, line);
    Ok(())
}

/// That programming can hang off `device`'s `event`: the device is in the project, or it is
/// the Variables agent (no item) and the event is one of its variables' change events.
fn event_owner(p: &Project, device: u32, event: u32) -> Result<(), OpError> {
    if device == crate::program::VARIABLES_AGENT && p.item(device).is_none() {
        if !p.variables.iter().any(|v| v.device == device && v.id == event) {
            return Err(OpError::NoSuchVariable(event));
        }
        return Ok(());
    }
    p.item(device).ok_or(OpError::NoSuchItem(device)).map(|_| ())
}

#[allow(clippy::too_many_arguments)]
fn add_line(p: &mut Project, device: u32, event: u32, parent: u32, before: u32, kind: u32, target: u32, display: String, cmdcond: String) -> Result<(), OpError> {
    event_owner(p, device, event)?;
    let code = p.programming.entry(c4_project::event_key(device, event)).or_default();
    let line = c4_project::CodeItem { id: max_code_id(code) + 1, kind, device: target, display, enabled: true, cmdcond, children: vec![], expression: vec![] };
    place(code, parent, before, line)
}

/// `AddCodeItem` as Composer sends it.
#[allow(clippy::too_many_arguments)]
fn add_code_item(device: u32, event: u32, parent: u32, before: u32, kind: u32, target: u32, display: &str, cmdcond: &str) -> Call {
    Call::new("AddCodeItem")
        .num("iddevice", device)
        .num("idevent", event)
        .num("idparentcodeitem", parent)
        .num("idbeforecodeitem", before)
        .num("idcreator", 0)
        .num("type", kind)
        .num("idcmdconddevice", target)
        .str("displayname", display)
        .xml("cmdcond", cmdcond)
}

/// `AddCodeItemToExpression` as Composer sends it: `idexpressioncodeitem` is the If's own id.
/// Director answers with the new part's id, or nothing when it won't take it.
#[allow(clippy::too_many_arguments)]
fn add_to_expression(device: u32, event: u32, owner: u32, before: u32, kind: u32, target: u32, display: &str, cmdcond: &str) -> Call {
    Call::new("AddCodeItemToExpression")
        .num("iddevice", device)
        .num("idevent", event)
        .num("idexpressioncodeitem", owner)
        .num("idbeforecodeitem", before)
        .num("type", kind)
        .num("idcmdconddevice", target)
        .str("displayname", display)
        .xml("cmdcond", cmdcond)
}

/// The test part an `AddConditionPart` adds (its id is filled in where it's placed).
fn condition_part(condition: &crate::program::Condition, display: &str) -> c4_project::CodeItem {
    c4_project::CodeItem {
        id: 0,
        kind: crate::program::kind::CONDITIONAL,
        device: condition.device(),
        display: if display.is_empty() { condition.display("", None) } else { display.to_string() },
        enabled: true,
        cmdcond: condition.xml(),
        children: vec![],
        expression: vec![],
    }
}

/// AND/OR parts aren't lines: they go with their If, and change through their own ops.
fn part_guard(code: &[c4_project::CodeItem], id: u32, instead: &str) -> Result<(), OpError> {
    match crate::program::find_part(code, id) {
        Some(_) => Err(OpError::Code(format!("#{id} is an AND/OR part of a test, not a line; {instead}"))),
        None => Ok(()),
    }
}

/// A line's text for an approval card, or its number when it can't be found.
fn code_text(p: &Project, device: u32, event: u32, id: u32) -> String {
    p.programming
        .get(&c4_project::event_key(device, event))
        .and_then(|code| crate::program::find(code, id))
        .map(|c| crate::program::code_text(c, p))
        .unwrap_or_else(|| format!("line #{id}"))
}

/// A line's or AND/OR part's own text: an edit changes only that, the parts after it stay.
fn own_text(p: &Project, device: u32, event: u32, id: u32) -> String {
    p.programming
        .get(&c4_project::event_key(device, event))
        .and_then(|code| crate::program::find(code, id).or_else(|| crate::program::find_part(code, id).map(|(owner, at)| &owner.expression[at])))
        .map(|c| crate::program::render(&c.display, c.device, p))
        .unwrap_or_else(|| format!("line #{id}"))
}

/// Whether two variable names are the same to a person: case folded, Unicode included.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The project variables (Variables agent ids) an op refers to: the event its line hangs off,
/// the variable it removes, sets, copies from or compares.
fn project_variables_of(op: &Op) -> Vec<u32> {
    use crate::program::{Condition, VarAction, VARIABLES_AGENT};
    let own = |r: &crate::program::VarRef| (r.device == VARIABLES_AGENT).then_some(r.id);
    let mut out = Vec::new();
    match op {
        Op::AddCode { device, event, .. }
        | Op::AddElse { device, event, .. }
        | Op::AddControl { device, event, .. }
        | Op::RemoveCode { device, event, .. }
        | Op::MoveCode { device, event, .. }
        | Op::SetCodeEnabled { device, event, .. }
        | Op::CopyCode { device, event, .. }
        | Op::RemoveConditionPart { device, event, .. } => out.extend((*device == VARIABLES_AGENT).then_some(*event)),
        Op::AddConditional { device, event, condition, .. } | Op::AddConditionPart { device, event, condition, .. } => {
            out.extend((*device == VARIABLES_AGENT).then_some(*event));
            if let Condition::Variable { variable, other, .. } = condition {
                out.extend(own(variable));
                out.extend(other.as_ref().and_then(own));
            }
        }
        Op::AddVariableCommand { device, event, variable, action, .. } => {
            out.extend((*device == VARIABLES_AGENT).then_some(*event));
            out.extend(own(variable));
            if let VarAction::Copy { from } = action {
                out.extend(own(from));
            }
        }
        Op::EditCode { device, event, line, .. } => {
            out.extend((*device == VARIABLES_AGENT).then_some(*event));
            out.extend(line.to_op(*device, *event).map(|op| project_variables_of(&op)).unwrap_or_default());
        }
        Op::RemoveVariable { id } => out.push(*id),
        _ => {}
    }
    out
}

/// Refuse a change that refers to a variable added earlier in the same change. Its id there
/// is only predicted (Director picks the real one), so the reference could land on another
/// variable or none: the caller adds the variable first and uses the id it gets back
/// (`created_item_ids`) in a later change, as with the lines inside a new If. A variable
/// removed earlier in the change is refused too: a new one predicted into its id would
/// otherwise pass.
pub fn check_new_variable_refs(ops: &[Op], base: &Project) -> Result<(), String> {
    let mut p = base.clone();
    let mut added: Vec<(u32, String)> = Vec::new();
    let mut removed: Vec<u32> = Vec::new();
    let had = |p: &Project| p.variables.iter().filter(|v| v.device == crate::program::VARIABLES_AGENT).map(|v| v.id).collect::<Vec<_>>();
    for (i, op) in ops.iter().enumerate() {
        let refs = project_variables_of(op);
        if let Some(id) = refs.iter().find(|id| removed.contains(id)) {
            return Err(format!("change {} refers to variable {id}, which this same change removes", i + 1));
        }
        if let Some((_, name)) = refs.iter().find_map(|id| added.iter().find(|(a, _)| a == id)) {
            return Err(format!(
                "change {} refers to the variable “{name}” added in this same change; add the variable first, then use the id \
                 it gets (created_item_ids) in a later change",
                i + 1
            ));
        }
        if let Op::RemoveVariable { id } = op {
            removed.push(*id);
            // So a later add is predicted as Director would number it.
            let _ = op.predict(&mut p, &mut AgentState::default());
        }
        if let Op::AddVariable { name, .. } = op {
            let before = had(&p);
            // A refused add is reported when the change is predicted; here it adds nothing.
            if op.predict(&mut p, &mut AgentState::default()).is_ok() {
                added.extend(had(&p).into_iter().filter(|id| !before.contains(id)).map(|id| (id, name.trim().to_string())));
            }
        }
    }
    Ok(())
}

/// The programming lines and AND/OR parts an op names, as (device, event, id).
fn line_refs(op: &Op) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    match op {
        Op::AddCode { device, event, parent, before, .. }
        | Op::AddConditional { device, event, parent, before, .. }
        | Op::AddElse { device, event, parent, before }
        | Op::AddControl { device, event, parent, before, .. }
        | Op::AddVariableCommand { device, event, parent, before, .. } => out.extend([(*device, *event, *parent), (*device, *event, *before)]),
        Op::RemoveCode { device, event, id, .. }
        | Op::SetCodeEnabled { device, event, id, .. }
        | Op::EditCode { device, event, id, .. }
        | Op::RemoveConditionPart { device, event, id, .. } => out.push((*device, *event, *id)),
        Op::MoveCode { device, event, id, parent, before } => out.extend([(*device, *event, *id), (*device, *event, *parent), (*device, *event, *before)]),
        Op::AddConditionPart { device, event, id, before, .. } => out.extend([(*device, *event, *id), (*device, *event, *before)]),
        Op::CopyCode { device, event, parent, before, from_device, from_event, ids, lines } => {
            out.extend([(*device, *event, *parent), (*device, *event, *before)]);
            // Undo hands the lines over itself; `ids` then names lines that are gone.
            if lines.is_empty() {
                out.extend(ids.iter().map(|id| (*from_device, *from_event, *id)));
            }
        }
        _ => {}
    }
    out.retain(|r| r.2 != 0);
    out
}

/// Refuse a change that names a programming line or AND/OR part added earlier in the same
/// change, or one removed earlier in it. A new line's id is only predicted: Director picks the
/// real one, and a call it refuses still uses one up (seen on the 3.3.3 Virtual Director), so the
/// caller uses the id it gets back (`created_item_ids`, or a fresh read) in a later change.
pub fn check_new_line_refs(ops: &[Op], base: &Project) -> Result<(), String> {
    let has = |p: &Project, (d, e, id): (u32, u32, u32)| {
        p.programming.get(&c4_project::event_key(d, e)).is_some_and(|c| {
            let mut all = Vec::new();
            crate::program::ids(c, &mut all);
            all.contains(&id)
        })
    };
    let mut p = base.clone();
    let mut gone: Vec<(u32, u32, u32)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        for r in line_refs(op) {
            if gone.contains(&r) {
                return Err(format!("change {} names programming line #{}, which an earlier change in it removes", i + 1, r.2));
            }
            if !has(base, r) && has(&p, r) {
                return Err(format!(
                    "change {} names programming line #{}, which this same change adds; Director picks its id when it's added, so use the id \
                     it gets (created_item_ids or get_programming) in a later change",
                    i + 1,
                    r.2
                ));
            }
        }
        // A refused op is reported when the change is predicted; here it changes nothing.
        let mut next = p.clone();
        if op.predict(&mut next, &mut AgentState::default()).is_ok() {
            for (key, code) in &p.programming {
                let Some((d, e)) = key.split_once(':').and_then(|(d, e)| Some((d.parse().ok()?, e.parse().ok()?))) else { continue };
                let mut all = Vec::new();
                crate::program::ids(code, &mut all);
                gone.extend(all.into_iter().map(|id| (d, e, id)).filter(|r| has(base, *r) && !has(&next, *r)));
            }
            p = next;
        }
    }
    Ok(())
}

/// An item's name, or "Variables" for the agent that owns the project's variables (no item).
fn owner_name(p: &Project, id: u32) -> String {
    if id == crate::program::VARIABLES_AGENT && p.item(id).is_none() { "Variables".into() } else { p.name_of(id) }
}

/// A device command line's `cmdcond`.
pub(crate) fn line_command(command: &str, params: &[CodeParam]) -> String {
    let e = c4_soap::xml::escape;
    let ps: String = params
        .iter()
        .map(|p| format!(r#"<param><name>{}</name><value type="{}"><static>{}</static></value></param>"#, e(&p.name), e(&p.r#type), e(&p.value)))
        .collect();
    format!(r#"<devicecommand owneridtype="" owneriditem="-1"><command>{}</command><params>{ps}</params></devicecommand>"#, e(command))
}

/// An event for an error message: its owner, and the variable for a variable's change event.
pub(crate) fn event_label(p: &Project, device: u32, event: u32) -> String {
    match crate::program::variable_event_name(p, device, event) {
        Some(n) => n,
        None => format!("{} event {event}", owner_name(p, device)),
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn prune_code(code: &mut Vec<c4_project::CodeItem>, gone: &[u32]) {
    code.retain(|c| !gone.contains(&c.device));
    for c in code.iter_mut() {
        prune_code(&mut c.expression, gone);
        prune_code(&mut c.children, gone);
    }
}

/// Built-in location/room definitions for a factory-blank project. Director refuses to add the
/// first site, building, floor or room when the project has none to copy, so these stand in. They
/// follow the structure Director stores — a location carries its built-in image, a room is made
/// from `roomdevice.c4i` (see `c4-project/tests/fixtures/sample-project.xml`) — and `with_fresh_tag` gives
/// each its own tag, with Director filling in the rest on `AddItem`. A template captured from an
/// existing item is always preferred; these only apply when there is none.
const FALLBACK_SITE: &str = "<item><itemdata><large_image>locations_lg/site.gif</large_image></itemdata></item>";
const FALLBACK_BUILDING: &str = "<item><itemdata><large_image>locations_lg/building.gif</large_image></itemdata></item>";
const FALLBACK_FLOOR: &str = "<item><itemdata><large_image>locations_lg/floor.gif</large_image></itemdata></item>";
const FALLBACK_ROOM: &str = "<item><itemdata><config_data_file>roomdevice.c4i</config_data_file></itemdata></item>";

/// The built-in location template for a site (2), building (3) or floor (4) kind code.
fn fallback_location(code: u32) -> Option<&'static str> {
    match code {
        2 => Some(FALLBACK_SITE),
        3 => Some(FALLBACK_BUILDING),
        4 => Some(FALLBACK_FLOOR),
        _ => None,
    }
}

/// The item definition Director wants in `AddItem` for a new location, copied from one that
/// exists, or a built-in fallback when the project is blank and has none. Lives here with the
/// op authoring, not on `Catalog`, so the director/catalog carry no `Op` knowledge.
pub fn template_for<'a>(catalog: &'a Catalog, op: &Op) -> Option<&'a str> {
    match op {
        Op::AddRoom { .. } => catalog.room_template.as_deref().or(Some(FALLBACK_ROOM)),
        Op::AddLocation { kind, .. } => {
            let code = kind.item_kind().code();
            catalog.location_templates.get(&code).map(String::as_str).or_else(|| fallback_location(code))
        }
        _ => None,
    }
}

/// `template` with its `<itemdata><tag>` replaced by (or given) a new one, in the form Composer
/// uses: a v4 UUID with underscores, e.g. `18132870_8761_424b_9559_cb6bc5f2b305`.
fn with_fresh_tag(template: &str) -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let tag = format!("<tag>{}_{}_{}_{}_{}</tag>", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]);
    match (template.find("<tag>"), template.find("</tag>")) {
        (Some(a), Some(z)) if a < z => format!("{}{tag}{}", &template[..a], &template[z + "</tag>".len()..]),
        _ => template.replacen("</itemdata>", &format!("{tag}</itemdata>"), 1).replacen("<itemdata />", &format!("<itemdata>{tag}</itemdata>"), 1),
    }
}

impl Op {
    /// Execute this op against a director: build its calls and send them. Approval is the
    /// caller's responsibility (`approvals::propose`); this only sends. `room_template` is
    /// [`template_for`]`(catalog, op)` \u2014 the item definition a new location copies.
    pub async fn apply(&self, director: &Director, room_template: Option<&str>) -> Result<Applied, DirectorError> {
        if matches!(self, Op::AddRoom { .. }) && room_template.is_none() {
            return Err(DirectorError::Other("adding a room needs an existing room to copy its definition from".into()));
        }
        if let (Op::AddLocation { kind, .. }, None) = (self, room_template) {
            return Err(DirectorError::Other(format!(
                "adding a {} needs an existing one in the project to copy its definition from",
                kind.item_kind().label()
            )));
        }
        if let (Some(steps), Some((device, event))) = (self.code_steps(), self.code_event()) {
            return run_code_steps(director, device, event, &steps).await;
        }
        // Async, answered by events, and checked before they go.
        match self {
            Op::MediaChannel { device, change } => return director.channel_change(*device, &mut change.clone()).await,
            Op::MediaScan { action } => return director.media_scan(action).await,
            Op::CancelOsUpdate { agent } => return director.cancel_os_update(*agent).await,
            _ => {}
        }
        if let Op::AddConditionPart { device, event, .. } = self {
            return add_condition_part(director, *device, *event, self.calls(None)).await;
        }
        // Every location has its own tag; one copied from the template would be shared.
        let fresh = room_template.map(with_fresh_tag);
        director.send_calls(self.calls(fresh.as_deref())).await
    }

    /// The device and event whose programming this op changes, for the ops that change one.
    pub fn code_event(&self) -> Option<(u32, u32)> {
        match self {
            Op::AddCode { device, event, .. }
            | Op::RemoveCode { device, event, .. }
            | Op::AddConditional { device, event, .. }
            | Op::AddElse { device, event, .. }
            | Op::AddControl { device, event, .. }
            | Op::AddVariableCommand { device, event, .. }
            | Op::MoveCode { device, event, .. }
            | Op::SetCodeEnabled { device, event, .. }
            | Op::EditCode { device, event, .. }
            | Op::CopyCode { device, event, .. }
            | Op::AddConditionPart { device, event, .. }
            | Op::RemoveConditionPart { device, event, .. } => Some((*device, *event)),
            _ => None,
        }
    }

    /// The Director calls of a programming change that takes several, where a later call
    /// names a line an earlier one adds (`None` for every other op).
    fn code_steps(&self) -> Option<Vec<CodeStep>> {
        match self {
            Op::CopyCode { parent, before, lines, .. } => {
                let mut out = Vec::new();
                copy_steps(*parent, *before, lines, &mut out);
                Some(out)
            }
            _ => None,
        }
    }
}

/// One call of a multi-call programming change. A line added in it is named by the id it is
/// predicted to get, so later steps can refer to it before Director has given it one.
#[derive(Clone, Debug, PartialEq)]
enum CodeStep {
    /// Add `line` (its own fields, not its children) to `before` under `parent`.
    Add { parent: u32, before: u32, line: c4_project::CodeItem },
    /// Add `line` (an AND/OR part) at the end of If `owner`'s test.
    AddPart { owner: u32, line: c4_project::CodeItem },
    Enable { id: u32, enabled: bool },
}

impl CodeStep {
    /// The call, with the ids Director gave lines added earlier in place of their predicted ones.
    fn call(&self, device: u32, event: u32, real: &std::collections::HashMap<u32, u32>) -> Call {
        let id = |x: &u32| *real.get(x).unwrap_or(x);
        match self {
            CodeStep::Add { parent, before, line } => {
                add_code_item(device, event, id(parent), id(before), line.kind, line.device, &line.display, &line.cmdcond)
            }
            CodeStep::AddPart { owner, line } => add_to_expression(device, event, id(owner), 0, line.kind, line.device, &line.display, &line.cmdcond),
            CodeStep::Enable { id: line, enabled } => {
                Call::new("EnableCodeItem").num("iddevice", device).num("idevent", event).num("idcodeitem", id(line)).bool("enable", *enabled)
            }
        }
    }
}

/// Adding copies of `lines` one by one, as Composer pastes: each line, its AND/OR parts (on its
/// predicted id), what's inside it, then switching it off if the original was off.
fn copy_steps(parent: u32, before: u32, lines: &[c4_project::CodeItem], out: &mut Vec<CodeStep>) {
    for l in lines {
        out.push(CodeStep::Add { parent, before, line: c4_project::CodeItem { children: vec![], expression: vec![], ..l.clone() } });
        for part in &l.expression {
            out.push(CodeStep::AddPart { owner: l.id, line: c4_project::CodeItem { children: vec![], expression: vec![], ..part.clone() } });
        }
        copy_steps(l.id, 0, &l.children, out);
        if !l.enabled && l.kind != crate::program::kind::COMMENT {
            out.push(CodeStep::Enable { id: l.id, enabled: false });
        }
    }
}

/// Add an AND/OR and then its test. Director stores parts in any order, so when the test is
/// refused the AND/OR just added is taken out again rather than left dangling.
async fn add_condition_part(director: &Director, device: u32, event: u32, calls: Vec<Call>) -> Result<Applied, DirectorError> {
    let mut calls = calls.into_iter();
    let (Some(joiner), Some(test)) = (calls.next(), calls.next()) else { return Ok(Applied::default()) };
    let mut applied = director.send_calls(vec![joiner]).await?;
    match director.send_calls(vec![test]).await {
        Ok(a) => {
            applied.created.extend(a.created);
            applied.notes.extend(a.notes);
            Ok(applied)
        }
        Err(e) => {
            if let Some(id) = applied.created.last() {
                let undo = Call::new("RemoveCodeItem").num("iddevice", device).num("idevent", event).num("idcodeitem", *id);
                if let Err(e2) = director.send_calls(vec![undo]).await {
                    return Err(DirectorError::Other(format!("{e}; the AND/OR added before it (#{id}) couldn't be taken out again: {e2}")));
                }
            }
            Err(e)
        }
    }
}

/// Send `steps` one at a time, keeping the id Director gives each added line so later steps
/// name it rather than its predicted id.
async fn run_code_steps(director: &Director, device: u32, event: u32, steps: &[CodeStep]) -> Result<Applied, DirectorError> {
    let mut real = std::collections::HashMap::new();
    let mut applied = Applied::default();
    for step in steps {
        let a = director.send_calls(vec![step.call(device, event, &real)]).await?;
        if let (CodeStep::Add { line, .. } | CodeStep::AddPart { line, .. }, Some(got)) = (step, a.created.last()) {
            real.insert(line.id, *got);
        }
        applied.created.extend(a.created);
        applied.notes.extend(a.notes);
    }
    Ok(applied)
}

const DIAGNOSTICS_DESCRIPTION: &str = "Used for Composer Pro Diagnostics";

/// The list as Composer writes it: a JSON array of device ids, no spaces.
fn diagnostics_value(devices: &[u32]) -> String {
    let mut d = devices.to_vec();
    d.sort_unstable();
    d.dedup();
    format!("[{}]", d.iter().map(u32::to_string).collect::<Vec<_>>().join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{Change, DiffOptions, diff};
    use c4_project::Names;

    #[test]
    fn fallback_templates_for_a_blank_project() {
        // A factory-blank project's catalog captured no locations or rooms.
        let cat = Catalog::default();
        let add_loc = |kind| Op::AddLocation { parent: 1, kind, name: "x".into() };
        assert!(template_for(&cat, &add_loc(LocationKind::Site)).unwrap().contains("site.gif"));
        assert!(template_for(&cat, &add_loc(LocationKind::Building)).unwrap().contains("building.gif"));
        assert!(template_for(&cat, &add_loc(LocationKind::Floor)).unwrap().contains("floor.gif"));
        assert!(template_for(&cat, &Op::AddRoom { floor: 1, name: "x".into() }).unwrap().contains("roomdevice.c4i"));

        // A template captured from a real item still wins over the fallback.
        let mut cat2 = Catalog::default();
        cat2.room_template = Some("<item><itemdata><tag>real</tag></itemdata></item>".into());
        assert!(template_for(&cat2, &Op::AddRoom { floor: 1, name: "x".into() }).unwrap().contains("<tag>real</tag>"));
    }

    #[test]
    fn fresh_tags() {
        let room = "<item><itemdata><small_image>x</small_image><tag>old</tag></itemdata></item>";
        let a = with_fresh_tag(room);
        assert!(!a.contains("<tag>old</tag>") && a.contains("<small_image>x</small_image><tag>"));
        assert_ne!(a, with_fresh_tag(room));
        let b = with_fresh_tag("<item><itemdata><small_image>x</small_image></itemdata></item>");
        let tag = &b[b.find("<tag>").unwrap() + 5..b.find("</tag>").unwrap()];
        assert_eq!(tag.split('_').map(str::len).collect::<Vec<_>>(), [8, 4, 4, 4, 12]);
    }

    fn sample() -> Project {
        Project::parse(include_str!("../../c4-project/tests/fixtures/sample-project.xml")).unwrap()
    }

    #[test]
    fn a_driver_file_a_device_runs_is_not_deleted() {
        let mut p = sample();
        let err = Op::RemoveDriverFile { filename: "TV_Samsung_IP.c4z".into() }.predict(&mut p, &mut AgentState::default());
        let Err(OpError::DriverInUse { devices, .. }) = err else { panic!("{err:?}") };
        assert!(devices.contains("#20 “TV”"), "names the devices that use it: {devices}");
    }

    #[test]
    fn only_a_plain_c4z_name_can_be_deleted() {
        for bad in ["../c4z/x.c4z", "dir/x.c4z", "x.c4i", ".c4z", "", "x.c4z\\y"] {
            let r = Op::RemoveDriverFile { filename: bad.into() }.predict(&mut sample(), &mut AgentState::default());
            assert!(matches!(r, Err(OpError::BadDriverFile(_))), "{bad:?}: {r:?}");
        }
        let mut p = sample();
        let before = p.clone();
        Op::RemoveDriverFile { filename: "unused_driver.c4z".into() }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(format!("{p:?}"), format!("{before:?}"), "deleting a file changes no project data");
        assert!(!Op::RemoveDriverFile { filename: "x.c4z".into() }.changes_project());
    }

    #[test]
    fn devices_only_go_in_rooms() {
        let mut p = sample();
        let err = Op::AddDevice { room: 4, name: "Apple TV".into(), driver: "apple_tv.c4z".into() }.predict(&mut p, &mut AgentState::default());
        assert!(matches!(err, Err(OpError::WrongParent { .. })), "{err:?}");
    }

    #[test]
    fn add_device_predicts_an_added_item_in_the_room() {
        let before = sample();
        let mut after = before.clone();
        Op::AddDevice { room: 11, name: "Apple TV".into(), driver: "apple_tv.c4z".into() }.predict(&mut after, &mut AgentState::default()).unwrap();
        let d = diff(&before, &after, &AgentState::default(), &AgentState::default(), &Names::default(), DiffOptions::default());
        let [Change::ItemAdded { item, driver, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        assert_eq!(item.location.last().map(String::as_str), Some("Kitchen"));
        assert_eq!(driver.as_deref(), Some("apple_tv.c4z"));
    }

    #[test]
    fn connecting_an_already_connected_input_is_refused() {
        let mut p = sample();
        let op = Op::AddConnection {
            consumer_device: 20,
            consumer_binding: 1000,
            provider_device: 21,
            provider_binding: 2001,
            class: "HDMI".into(),
            consumer_name: String::new(),
        };
        assert!(matches!(op.predict(&mut p, &mut AgentState::default()), Err(OpError::AlreadyConnected { .. })));
    }

    #[test]
    fn removing_a_device_drops_its_programming_lines() {
        let mut p = sample();
        Op::RemoveItem { id: 21 }.predict(&mut p, &mut AgentState::default()).unwrap();
        let code = &p.programming["20:1"];
        assert!(code[0].children.is_empty(), "the receiver line under the TV event is gone");
    }

    #[test]
    fn programming_lines_insert_and_remove() {
        let before = sample();
        let mut after = before.clone();
        Op::AddCode {
            device: 20, event: 1, parent: 0, before: 1, target: 21, command: "INPUT".into(),
            params: vec![], display: "Select HDMI 2 on NAME".into(),
        }
        .predict(&mut after, &mut AgentState::default())
        .unwrap();
        let d = diff(&before, &after, &AgentState::default(), &AgentState::default(), &Names::default(), DiffOptions::default());
        let [Change::ProgrammingChanged { lines, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        let added: Vec<_> = lines.iter().filter(|l| l.op == crate::diff::LineOp::Added).map(|l| (l.depth, l.text.as_str())).collect();
        assert_eq!(added, [(0, "Select HDMI 2 on Receiver")]);
        // Only an If, While or Else takes lines inside it (line 1 is a command).
        let under_command = Op::AddCode {
            device: 20, event: 1, parent: 1, before: 0, target: 21, command: "INPUT".into(), params: vec![], display: "x".into(),
        };
        assert!(matches!(under_command.predict(&mut after.clone(), &mut AgentState::default()), Err(OpError::Code(_))));
        Op::RemoveCode { device: 20, event: 1, id: 1, parts: vec![] }.predict(&mut after, &mut AgentState::default()).unwrap();
        assert_eq!(after.programming["20:1"].len(), 1, "the TV line went with the line nested under it");
        assert!(matches!(Op::RemoveCode { device: 20, event: 1, id: 99, parts: vec![] }.predict(&mut after, &mut AgentState::default()), Err(OpError::NoSuchCode { .. })));
    }

    /// An If with a line inside, its Else, a While, a disabled line and a move — the
    /// sequence checked live on the Virtual Director (see `crate::program`).
    #[test]
    fn conditionals_else_loops_and_moves() {
        use crate::program::{Condition, Control, kind};
        let mut p = sample();
        p.programming.insert("20:2".into(), vec![]);
        let lamp_on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let add_if = Op::AddConditional { device: 20, event: 2, parent: 0, before: 0, r#loop: false, condition: lamp_on.clone(), display: "If NAME is on".into() };
        add_if.predict(&mut p, &mut AgentState::default()).unwrap();
        let calls = add_if.calls(None)[0].encode(false);
        assert!(calls.contains(r#"<param name="type" type="number">2</param>"#) && calls.contains("<name>LOAD_ON</name>"), "{calls}");
        Op::AddControl { device: 20, event: 2, parent: 1, before: 0, control: Control::Delay { ms: 5000 } }.predict(&mut p, &mut AgentState::default()).unwrap();
        // An Else only right after an If.
        assert!(Op::AddElse { device: 20, event: 2, parent: 1, before: 0 }.predict(&mut p.clone(), &mut AgentState::default()).is_err());
        Op::AddElse { device: 20, event: 2, parent: 0, before: 0 }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert!(Op::AddElse { device: 20, event: 2, parent: 0, before: 0 }.predict(&mut p.clone(), &mut AgentState::default()).is_err(), "not after another Else");
        Op::AddConditional { device: 20, event: 2, parent: 0, before: 0, r#loop: true, condition: lamp_on, display: "While NAME is on".into() }
            .predict(&mut p, &mut AgentState::default())
            .unwrap();
        // Nothing between an If and its Else.
        let between = Op::AddControl { device: 20, event: 2, parent: 0, before: 3, control: Control::Stop };
        assert!(matches!(between.predict(&mut p.clone(), &mut AgentState::default()), Err(OpError::Code(_))));
        Op::SetCodeEnabled { device: 20, event: 2, id: 2, enabled: false }.predict(&mut p, &mut AgentState::default()).unwrap();
        let code = &p.programming["20:2"];
        let shape: Vec<(u32, usize, bool)> = code.iter().map(|c| (c.kind, c.children.len(), c.enabled)).collect();
        assert_eq!(shape, [(kind::CONDITIONAL, 1, true), (kind::ELSE, 0, true), (kind::LOOP, 0, true)]);
        assert!(!code[0].children[0].enabled);
        assert_eq!(crate::program::code_text(&code[0], &p), "If Receiver is on");

        // Moving the If to the end takes its Else along; an Else can't move on its own.
        Op::MoveCode { device: 20, event: 2, id: 1, parent: 0, before: 0 }.predict(&mut p, &mut AgentState::default()).unwrap();
        let order: Vec<u32> = p.programming["20:2"].iter().map(|c| c.id).collect();
        assert_eq!(order, [4, 1, 3]);
        assert!(Op::MoveCode { device: 20, event: 2, id: 3, parent: 0, before: 4 }.predict(&mut p.clone(), &mut AgentState::default()).is_err());
        assert!(Op::MoveCode { device: 20, event: 2, id: 1, parent: 1, before: 0 }.predict(&mut p.clone(), &mut AgentState::default()).is_err(), "not into itself");
        // Into the While, as its first line.
        Op::MoveCode { device: 20, event: 2, id: 2, parent: 4, before: 0 }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(p.programming["20:2"][0].children.len(), 1);
        // Removing the If removes its Else.
        Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![] }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(p.programming["20:2"].len(), 1);

        let en = Op::SetCodeEnabled { device: 20, event: 2, id: 2, enabled: true }.calls(None)[0].encode(false);
        assert!(en.contains(r#"<param name="enable" type="bool">1</param>"#), "{en}");
        let mv = Op::MoveCode { device: 20, event: 2, id: 2, parent: 4, before: 0 }.calls(None)[0].encode(false);
        assert!(mv.contains(r#"name="idnewparentcodeitem""#), "{mv}");
    }

    fn project_variable(p: &mut Project, id: u32, name: &str, var_type: u32, value: &str) {
        p.variables.push(c4_project::Variable {
            device: 100001, id, name: name.into(), var_type, readonly: false, hidden: false,
            description: String::new(), value: value.into(),
        });
    }

    #[test]
    fn the_diagnostics_ignore_list_is_made_then_changed() {
        let mut p = sample();
        let ids: Vec<u32> = p.items.keys().copied().take(2).collect();
        let make = Op::SetDiagnosticsIgnored { devices: vec![ids[1], ids[0], ids[1]], variable: None };
        make.predict(&mut p, &mut AgentState::default()).unwrap();
        let (var, list) = diagnostics_ignored(&p);
        let mut want = ids.clone();
        want.sort_unstable();
        assert_eq!(list, want);
        let v = p.variables.iter().find(|v| v.name == DIAGNOSTICS_IGNORED).unwrap();
        assert!(!v.hidden && v.device == crate::program::VARIABLES_AGENT);
        let call = make.calls(None)[0].encode(false);
        assert!(call.contains(r#"name="AddVariable""#) && call.contains(&format!("[{},{}]", want[0], want[1])), "{call}");
        assert!(call.contains(r#"<param name="hidden" type="number">1</param>"#) && call.contains("Used for Composer Pro Diagnostics"), "{call}");
        // A second list is refused; the existing one changes by id.
        assert!(make.predict(&mut p.clone(), &mut AgentState::default()).is_err());
        let change = Op::SetDiagnosticsIgnored { devices: vec![], variable: var };
        change.predict(&mut p, &mut AgentState::default()).unwrap();
        assert!(diagnostics_ignored(&p).1.is_empty());
        let call = change.calls(None)[0].encode(false);
        assert!(call.contains(r#"name="ModifyVariable""#) && call.contains(r#"<param name="value" type="string">[]</param>"#), "{call}");
        assert!(change.changes_project(), "a project variable");
        assert!(Op::SetDiagnosticsIgnored { devices: vec![999_999], variable: None }.predict(&mut sample(), &mut AgentState::default()).is_err());
    }

    #[test]
    fn zwave_and_counter_resets_change_no_project_data() {
        let p = sample();
        let id = *p.items.keys().next().unwrap();
        let z = Op::ZwaveControl { agent: id, action: c4_zwave::ZwaveAction::NeighborUpdate { node: "zw:c0ffee01:1a".into() } };
        assert!(!z.changes_project());
        z.predict(&mut p.clone(), &mut AgentState::default()).unwrap();
        assert!(z.describe(&p, &AgentState::default()).contains("untested"));
        let bad = Op::ZwaveControl { agent: id, action: c4_zwave::ZwaveAction::NeighborUpdate { node: "nope".into() } };
        assert!(bad.predict(&mut p.clone(), &mut AgentState::default()).is_err());
        let reset = Op::ResetZigbeeCounters { server: id };
        assert!(!reset.changes_project() && reset.calls(None).is_empty());
    }

    #[test]
    fn a_project_variable_is_added_as_director_takes_it() {
        use crate::program::VariableKind;
        let mut p = sample();
        project_variable(&mut p, 945, "LockTest.", 2, "0");
        let op = Op::AddVariable { name: " OCTest ".into(), r#type: VariableKind::Number, value: None };
        op.predict(&mut p, &mut AgentState::default()).unwrap();
        let v = p.variables.iter().find(|v| v.name == "OCTest").unwrap();
        // A Number never starts empty: Composer's Variables view fails on an empty one.
        assert_eq!((v.device, v.id, v.var_type, v.value.as_str()), (100001, 1126, 2, "0"), "numbered after the sample's 1125");
        // As sent to a 3.4.3 controller, which answered with the new id.
        let call = op.calls(None)[0].encode(false);
        assert!(call.contains(r#"name="AddVariable""#), "{call}");
        assert!(call.contains(r#"<param name="name" type="string">OCTest</param><param name="type" type="number">2</param><param name="value" type="string">0</param>"#), "{call}");
        assert_eq!(op.describe(&p, &AgentState::default()), "Add Number variable “OCTest” = “0”");

        let refused = |name: &str, t: VariableKind, value: Option<&str>| {
            Op::AddVariable { name: name.into(), r#type: t, value: value.map(String::from) }.predict(&mut p.clone(), &mut AgentState::default()).unwrap_err()
        };
        assert!(matches!(refused("octest", VariableKind::String, None), OpError::BadVariable(m) if m.contains("already")));
        assert_eq!(refused("  ", VariableKind::String, None), OpError::EmptyName);
        for bad in ["1.5", "x", "2147483648"] {
            assert!(matches!(refused("N", VariableKind::Number, Some(bad)), OpError::BadVariable(_)), "{bad}");
        }
        assert!(matches!(refused("B", VariableKind::Boolean, Some("maybe")), OpError::BadVariable(_)));
        for bad in ["nan", "inf", "-inf", "x"] {
            assert!(matches!(refused("F", VariableKind::Float, Some(bad)), OpError::BadVariable(_)), "{bad}");
        }
        // One check for a new variable's value and a line's: the same answers either way.
        for (t, given, stored) in [
            (VariableKind::Boolean, "true", "1"),
            (VariableKind::Boolean, "Off", "0"),
            (VariableKind::Float, "+.5", "0.5"),
            (VariableKind::Float, "1e3", "1000"),
            (VariableKind::Number, "+7", "7"),
        ] {
            assert_eq!(t.initial_value(Some(given)).unwrap(), stored, "{given}");
            assert_eq!(crate::program::variable_value(t.code(), given).unwrap(), stored, "{given}");
        }
        for (t, bad) in [(VariableKind::Number, "2147483648"), (VariableKind::Number, "1.0"), (VariableKind::Float, "nan")] {
            assert!(crate::program::variable_value(t.code(), bad).is_err(), "{bad}");
        }
        // Names are the same in any case, beyond ASCII too.
        let mut q = p.clone();
        project_variable(&mut q, 2000, "Ärger", 1, "");
        assert!(Op::AddVariable { name: "ärger".into(), r#type: VariableKind::String, value: None }.predict(&mut q, &mut AgentState::default()).is_err());
        assert!(matches!(refused("C", VariableKind::Color, Some("255,0,0")), OpError::BadVariable(_)));
        assert_eq!(VariableKind::Number.initial_value(Some(" -12 ")).unwrap(), "-12");
        assert_eq!(VariableKind::Number.initial_value(Some("")).unwrap(), "0");
        assert_eq!(VariableKind::Float.initial_value(None).unwrap(), "0");
        assert_eq!(VariableKind::Boolean.initial_value(Some("1")).unwrap(), "1");
        assert_eq!(VariableKind::String.initial_value(None).unwrap(), "");
        assert_eq!(VariableKind::Device.initial_value(None).unwrap(), "");
        let s = Op::AddVariable { name: "S".into(), r#type: VariableKind::String, value: Some("a & <b>".into()) }.calls(None)[0].encode(false);
        assert!(s.contains(r#"<param name="type" type="number">1</param><param name="value" type="string">a &amp; &lt;b&gt;</param>"#), "{s}");
    }

    #[test]
    fn lines_go_under_a_variables_change_event() {
        use crate::program::{Condition, Control, Logic, VarAction, VarRef, kind};
        let mut p = sample();
        project_variable(&mut p, 945, "LockTest.", 2, "0");
        let at = |op: Op, p: &mut Project| op.predict(p, &mut AgentState::default()).unwrap();
        let cond = Condition::Variable {
            variable: VarRef { device: 100001, id: 945 }, logic: Logic::GreaterThan, value: Some("3".into()), other: None, var_type: 2,
        };
        at(Op::AddConditional { device: 100001, event: 945, parent: 0, before: 0, r#loop: false, condition: cond, display: String::new() }, &mut p);
        at(Op::AddElse { device: 100001, event: 945, parent: 0, before: 0 }, &mut p);
        at(Op::AddControl { device: 100001, event: 945, parent: 0, before: 0, control: Control::Comment { text: "note".into() } }, &mut p);
        at(
            Op::AddVariableCommand {
                device: 100001, event: 945, parent: 0, before: 0, variable: VarRef { device: 100001, id: 945 },
                action: VarAction::Set { value: "0".into() }, display: String::new(), var_type: 2,
            },
            &mut p,
        );
        let kinds: Vec<u32> = p.programming["100001:945"].iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [kind::CONDITIONAL, kind::ELSE, kind::COMMENT, kind::COMMAND]);
        let no_var = Op::AddControl { device: 100001, event: 1, parent: 0, before: 0, control: Control::Stop };
        assert_eq!(no_var.predict(&mut p, &mut AgentState::default()), Err(OpError::NoSuchVariable(1)));
    }

    #[test]
    fn a_use_is_found_by_its_xml_too() {
        use crate::program::{Condition, Logic, VarAction, VarRef, variable_uses};
        let mut p = sample();
        project_variable(&mut p, 945, "A", 2, "0");
        project_variable(&mut p, 946, "B", 2, "0");
        project_variable(&mut p, 9450, "C", 2, "0");
        let a = VarRef { device: 100001, id: 945 };
        // A line whose text the caller gave: no template names the variable.
        let mut q = p.clone();
        Op::AddVariableCommand {
            device: 20, event: 1, parent: 0, before: 0, variable: a, action: VarAction::Set { value: "1".into() },
            display: "Set it".into(), var_type: 2,
        }
        .predict(&mut q, &mut AgentState::default())
        .unwrap();
        assert_eq!(variable_uses(&q, a), [(20, 1)]);
        assert!(variable_uses(&q, VarRef { device: 100001, id: 9450 }).is_empty(), "945 isn't 9450");
        // Only on the other side of a comparison, with a given text.
        let mut q = p.clone();
        let cond = Condition::Variable {
            variable: VarRef { device: 100001, id: 946 }, logic: Logic::Equal, value: None, other: Some(a), var_type: 2,
        };
        Op::AddConditional { device: 20, event: 1, parent: 0, before: 0, r#loop: false, condition: cond, display: "If B is A".into() }
            .predict(&mut q, &mut AgentState::default())
            .unwrap();
        assert_eq!(variable_uses(&q, a), [(20, 1)]);
        assert_eq!(variable_uses(&q, VarRef { device: 100001, id: 946 }), [(20, 1)]);
    }

    #[test]
    fn a_variable_added_in_a_change_is_used_in_a_later_one() {
        use crate::program::{Control, VariableKind};
        let mut p = sample();
        project_variable(&mut p, 945, "A", 2, "0");
        let add = Op::AddVariable { name: "New".into(), r#type: VariableKind::Number, value: None };
        // Its predicted id is the next one.
        let under = |event| Op::AddControl { device: 100001, event, parent: 0, before: 0, control: Control::Stop };
        let err = check_new_variable_refs(&[add.clone(), under(1126)], &p).unwrap_err();
        assert!(err.contains("change 2") && err.contains("“New”") && err.contains("created_item_ids"), "{err}");
        assert!(check_new_variable_refs(&[add.clone(), Op::RemoveVariable { id: 1126 }], &p).is_err());
        // Existing variables are fine in the same change.
        assert!(check_new_variable_refs(&[add.clone(), under(945), Op::RemoveVariable { id: 1125 }], &p).is_ok());
        // A variable removed earlier in the change can't be used, even if the new one would take its id.
        let err = check_new_variable_refs(&[Op::RemoveVariable { id: 945 }, add, under(945)], &p).unwrap_err();
        assert!(err.contains("change 3") && err.contains("removes"), "{err}");
    }

    #[test]
    fn a_removed_variable_is_described_by_name() {
        let mut p = sample();
        project_variable(&mut p, 945, "LockTest.", 2, "0");
        assert_eq!(Op::RemoveVariable { id: 945 }.describe(&p, &AgentState::default()), "Remove variable “LockTest.”");
        assert_eq!(Op::RemoveVariable { id: 7 }.describe(&p, &AgentState::default()), "Remove variable “#7”");
    }

    #[test]
    fn a_project_variable_in_use_is_not_removed() {
        use crate::program::{VarAction, VarRef};
        let mut p = sample();
        project_variable(&mut p, 945, "LockTest.", 2, "0");
        project_variable(&mut p, 946, "Spare", 4, "0");
        project_variable(&mut p, 9460, "Other", 4, "0");
        // A line under its own change event (as Composer stored one on a controller).
        Op::AddCode { device: 100001, event: 945, parent: 0, before: 0, target: 21, command: "OPEN".into(), params: vec![], display: "Lock the NAME".into() }
            .predict(&mut p, &mut AgentState::default())
            .unwrap();
        assert!(matches!(
            Op::AddCode { device: 100001, event: 7, parent: 0, before: 0, target: 21, command: "X".into(), params: vec![], display: "x".into() }
                .predict(&mut p.clone(), &mut AgentState::default()),
            Err(OpError::NoSuchVariable(7))
        ));
        let err = Op::RemoveVariable { id: 945 }.predict(&mut p.clone(), &mut AgentState::default()).unwrap_err().to_string();
        assert!(err.contains("When the variable LockTest. changes"), "{err}");
        // A line elsewhere that sets it.
        let set = Op::AddVariableCommand {
            device: 20, event: 1, parent: 0, before: 0, variable: VarRef { device: 100001, id: 9460 },
            action: VarAction::Set { value: "1".into() }, display: String::new(), var_type: 4,
        };
        set.predict(&mut p, &mut AgentState::default()).unwrap();
        let err = Op::RemoveVariable { id: 9460 }.predict(&mut p.clone(), &mut AgentState::default()).unwrap_err().to_string();
        assert!(err.contains("event 1"), "{err}");
        // 946 is a prefix of 9460, not a use of 946.
        Op::RemoveVariable { id: 946 }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert!(!p.variables.iter().any(|v| v.id == 946));
        assert_eq!(Op::RemoveVariable { id: 946 }.predict(&mut p, &mut AgentState::default()), Err(OpError::NoSuchVariable(946)));
        let call = Op::RemoveVariable { id: 946 }.calls(None)[0].encode(false);
        assert!(call.contains(r#"name="RemoveVariable""#) && call.contains(r#"<param name="idvariable" type="number">946</param>"#), "{call}");
    }

    #[test]
    fn a_camera_setting_is_one_command_to_its_proxy() {
        use crate::camera::CameraSetting;
        let mut p = sample();
        p.items.insert(902, Item { id: 902, name: "Driveway".into(), kind: ItemKind::Proxy, parent: Some(10), children: vec![], driver: Some("camera.c4i".into()), properties: Default::default() });
        let none = AgentState::default();
        let op = Op::SetCameraSetting { camera: 902, setting: CameraSetting::UseHttps, value: "true".into(), before: Some("False".into()) };
        op.predict(&mut p.clone(), &mut AgentState::default()).unwrap();
        assert_eq!(op.describe(&p, &none), "Set the camera use HTTPS of “Driveway” to True (was False)");
        assert!(!op.changes_project());
        let x = op.calls(None)[0].encode(false);
        assert!(x.contains("SendToDevice") && x.contains("902"), "{x}");
        assert!(x.contains("SET_USE_HTTPS") && x.contains("USE_HTTPS") && x.contains("True"), "{x}");

        let pw = Op::SetCameraSetting { camera: 902, setting: CameraSetting::Password, value: "hunter2".into(), before: None };
        assert_eq!(pw.describe(&p, &none), "Change the camera password of “Driveway”");

        let bad = Op::SetCameraSetting { camera: 902, setting: CameraSetting::HttpPort, value: "http".into(), before: None };
        assert!(matches!(bad.predict(&mut p.clone(), &mut AgentState::default()), Err(OpError::BadCameraSetting(_))));
        let tv = Op::SetCameraSetting { camera: 20, setting: CameraSetting::HttpPort, value: "80".into(), before: None };
        assert!(matches!(tv.predict(&mut p.clone(), &mut AgentState::default()), Err(OpError::NotACamera { id: 20, .. })));
    }

    #[test]
    fn a_rooms_wallpaper_is_the_identity_agents_preference() {
        let mut p = sample();
        let op = Op::SetRoomWallpaper { room: 10, agent: 1, wallpaper: Some("/media/wallpaper/onscreen/custom/beach.jpg".into()), before: None };
        op.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(op.describe(&p, &AgentState::default()), "Show wallpaper beach.jpg in “Living”");
        let calls = op.calls(None);
        assert_eq!(calls.len(), 7, "the file, user image off, offsets, size, portrait crop");
        let x = calls[0].encode(false);
        assert!(x.contains("SET_LOCATION_PREFERENCE") && x.contains("primaryuser") && x.contains("/media/wallpaper/onscreen/custom/beach.jpg"), "{x}");
        assert!(calls[6].encode(false).contains("<static>656</static>"));
        let clear = Op::SetRoomWallpaper { room: 10, agent: 1, wallpaper: None, before: None };
        assert_eq!(clear.calls(None).len(), 6);
        assert!(clear.calls(None)[4].encode(false).contains("<static>-1</static>"));
        for bad in ["/etc/passwd", "/media/wallpaper/onscreen/custom/../x.jpg", "/media/wallpaper/onscreen/custom/a/b.jpg", "/media/wallpaper/user/x.jpg"] {
            let op = Op::SetRoomWallpaper { room: 10, agent: 1, wallpaper: Some(bad.into()), before: None };
            assert!(op.predict(&mut sample(), &mut AgentState::default()).is_err(), "{bad}");
        }
        assert!(Op::SetRoomWallpaper { room: 20, agent: 1, wallpaper: None, before: None }.predict(&mut sample(), &mut AgentState::default()).is_err(), "not a room");
        assert!(Op::AddWallpaper { name: "../x.jpg".into(), bytes: vec![] }.predict(&mut sample(), &mut AgentState::default()).is_err());
        assert!(!op.changes_project());
        assert_eq!(super::wallpaper_label("/media/wallpaper/onscreen/default/3.0-l-ginkgo.jpg"), "ginkgo");
    }

    #[test]
    fn a_room_menu_setting_is_the_rooms_own_command() {
        let mut p = sample();
        let op = Op::SetRoomVisibility { room: 10, list: "OrderedWatchList".into(), device: 21, hidden: false };
        op.predict(&mut p, &mut AgentState::default()).unwrap();
        assert!(!p.rooms[&10].lists["OrderedWatchList"].iter().find(|e| e.device == 21).unwrap().hidden);
        // A device the menu didn't list yet is added to it.
        Op::SetRoomVisibility { room: 10, list: "OrderedLightList".into(), device: 22, hidden: true }.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(p.rooms[&10].lists["OrderedLightList"].len(), 1);
        let x = op.calls(None)[0].encode(false);
        assert!(x.contains("SET_DEVICE_HIDDEN_STATE") && x.contains("OrderedWatchList"), "{x}");
        assert!(x.contains("<static>False</static>"), "Director takes True/False: {x}");
        assert_eq!(op.describe(&p, &AgentState::default()), "Show “Receiver” in the Watch menu of “Living”");
        // Only rooms keep menus.
        let bad = Op::SetRoomVisibility { room: 20, list: "OrderedWatchList".into(), device: 21, hidden: true };
        assert!(matches!(bad.predict(&mut p, &mut AgentState::default()), Err(OpError::WrongParent { .. })));
    }

    #[test]
    fn a_menu_order_names_every_device_and_goes_to_the_room() {
        let mut p = sample();
        let mut op = Op::SetRoomMenuOrder { room: 10, list: "OrderedWatchList".into(), devices: vec![21, 22], hidden: vec![] };
        op.prepare(&p, &AgentState::default());
        op.predict(&mut p, &mut AgentState::default()).unwrap();
        let watch = &p.rooms[&10].lists["OrderedWatchList"];
        // #21 is hidden there, so it goes after the shown ones, as it's sent.
        assert_eq!(watch.iter().map(|e| (e.device, e.order)).collect::<Vec<_>>(), [(22, 1), (21, 2)]);
        assert!(op.describe(&p, &AgentState::default()).starts_with("Reorder the Watch menu of “Living”: “Receiver”"));
        assert!(op.calls(None)[0].encode(false).contains("&lt;deviceid&gt;21&lt;/deviceid&gt;&lt;order&gt;2&lt;/order&gt;&lt;hidden&gt;1&lt;/hidden&gt;"), "hidden stays hidden");
        let short = Op::SetRoomMenuOrder { room: 10, list: "OrderedWatchList".into(), devices: vec![21], hidden: vec![] };
        assert!(matches!(short.predict(&mut p, &mut AgentState::default()), Err(OpError::Navigator(m)) if m.contains("#22")));
        let empty = Op::SetRoomMenuOrder { room: 10, list: "OrderedLightList".into(), devices: vec![], hidden: vec![] };
        assert!(matches!(empty.predict(&mut sample(), &mut AgentState::default()), Err(OpError::Navigator(_))), "nothing to order");
        let call = op.calls(None)[0].encode(false);
        assert!(op.not_captured().is_none() && call.contains("SET_WATCH_DEVICE_ORDER") && call.contains("DEVICE_DATA_XML"), "{call}");
        assert!(op.changes_project());
    }

    #[test]
    fn refreshing_navigators_changes_no_project_data() {
        let op = Op::RefreshNavigators;
        op.predict(&mut sample(), &mut AgentState::default()).unwrap();
        assert!(op.not_captured().is_none() && !op.changes_project());
        assert_eq!(serde_json::to_value(&op).unwrap(), serde_json::json!({ "op": "refresh_navigators" }));
        assert_eq!(serde_json::from_value::<Op>(serde_json::json!({ "op": "refresh_navigators" })).unwrap(), op);
    }

    #[test]
    fn custom_buttons_are_sent_and_favorites_refused() {
        let menu = c4_project::navigator::ButtonMenu { room: Some(10), name: "Driveway".into(), buttons: vec!["Heat on".into(), "Heat off".into()] };
        let add = Op::AddButtonMenu { agent: 10, menu: menu.clone(), screen: None };
        assert!(matches!(add.predict(&mut sample(), &mut AgentState::default()), Err(OpError::NotButtonAgent { .. })), "not the agent");
        assert!(add.not_captured().is_none());
        let mut p = sample();
        p.items.insert(990, Item { id: 990, name: "Custom Buttons".into(), kind: ItemKind::Agent, parent: Some(1), children: vec![], driver: Some("control4_agent_custombuttons.c4w".into()), properties: Default::default() });
        let unread = Op::AddButtonMenu { agent: 990, menu: menu.clone(), screen: None };
        assert!(matches!(unread.predict(&mut p.clone(), &mut AgentState::default()), Err(OpError::Navigator(_))), "the agent's menus weren't read");
        let screen = c4_project::navigator::new_screen(&[], &menu).unwrap();
        let add = Op::AddButtonMenu { agent: 990, menu, screen: Some(screen.clone()) };
        add.predict(&mut p.clone(), &mut AgentState::default()).unwrap();
        let x = add.calls(None)[0].encode(false);
        assert!(x.contains("ADD_SCREEN") && x.contains("SCREEN_XML") && x.contains("990"), "{x}");
        p.programming.insert(c4_project::event_key(990, 10103), vec![]);
        let rm = Op::RemoveButtonMenu { agent: 990, room: Some(10), name: "Driveway".into(), was: Some(screen) };
        rm.predict(&mut p, &mut AgentState::default()).unwrap();
        assert!(!p.programming.contains_key(&c4_project::event_key(990, 10103)), "a removed button's Release programming goes too");
        assert!(rm.calls(None)[0].encode(false).contains("REMOVE_SCREEN"));
        let fav = |path: &str| c4_project::navigator::Favorite { id: String::new(), room: 10, path: path.into(), menu: None };
        let set = Op::SetFavorites { room: 10, favorites: vec![fav("/v1/rooms/10/items/22"), fav("/v1/rooms/10/items/22")], before: vec![] };
        assert!(matches!(set.predict(&mut sample(), &mut AgentState::default()), Err(OpError::Navigator(_))), "a favorite twice");
        assert!(set.not_captured().is_some() && !set.changes_project());
    }

    #[test]
    fn favorites_resets_go_to_the_ui_configuration_agent() {
        let mut p = sample();
        p.items.insert(991, Item { id: 991, name: "UI Configuration".into(), kind: ItemKind::Agent, parent: Some(1), children: vec![], driver: Some("control4_agent_uiconfiguration.c4i".into()), properties: Default::default() });
        let add = Op::UiFavorites { agent: 991, change: crate::user_access::FavoritesChange::AddExperiences { experiences: vec!["watch".into(), "lights".into()] } };
        add.predict(&mut p.clone(), &mut AgentState::default()).unwrap();
        let x = add.calls(None)[0].encode(false);
        assert!(x.contains("UPDATE_FAVORITES") && x.contains("<name>FILTER</name>") && x.contains("lights,watch") && x.contains(">991<"), "{x}");
        assert!(add.not_captured().is_none() && !add.changes_project());
        let reset = Op::UiFavorites { agent: 991, change: crate::user_access::FavoritesChange::Reset };
        assert!(reset.calls(None)[0].encode(false).contains("RESET_FAVORITES"));
        let wrong = Op::UiFavorites { agent: 10, change: crate::user_access::FavoritesChange::Reset };
        assert!(matches!(wrong.predict(&mut p, &mut AgentState::default()), Err(OpError::WrongAgent { .. })), "a room isn't the agent");
        assert_eq!(
            serde_json::from_value::<Op>(serde_json::json!({ "op": "ui_favorites", "agent": 991, "change": { "action": "reset" } })).unwrap(),
            reset
        );
    }

    #[test]
    fn variable_lines_are_completed_from_the_project() {
        use crate::program::{VarAction, VarRef};
        let mut p = sample();
        p.variables.push(c4_project::Variable {
            device: 100001, id: 1125, name: "Garage Timer".into(), var_type: 4, readonly: false, hidden: false,
            description: String::new(), value: "0".into(),
        });
        let cat = c4_project::catalog::Catalog::default();
        let mut op = Op::AddVariableCommand {
            device: 20, event: 1, parent: 0, before: 0, variable: VarRef { device: 100001, id: 1125 },
            action: VarAction::Set { value: "true".into() }, display: String::new(), var_type: 0,
        };
        crate::program::complete(&mut op, &p, &cat).unwrap();
        let Op::AddVariableCommand { display, var_type, action, .. } = &op else { unreachable!() };
        assert_eq!((display.as_str(), *var_type), (r#"#!"{VNAME} = True";VNAME="VNAME:100001,1125""#, 4));
        assert_eq!(action, &VarAction::Set { value: "1".into() });
        op.predict(&mut p, &mut AgentState::default()).unwrap();
        assert_eq!(crate::program::code_text(p.programming["20:1"].last().unwrap(), &p), "Garage Timer = True");
        let mut bad = Op::AddVariableCommand {
            device: 20, event: 1, parent: 0, before: 0, variable: VarRef { device: 100001, id: 1125 },
            action: VarAction::Add { value: "1".into() }, display: String::new(), var_type: 0,
        };
        assert!(crate::program::complete(&mut bad, &p, &cat).unwrap_err().contains("arithmetic"));
    }

    #[test]
    fn a_thermostat_hvac_mode_condition_is_sent_as_composer_sends_it() {
        use crate::program::Condition;
        let p = sample();
        let mut cat = c4_project::catalog::Catalog::default();
        cat.devices.insert(21, c4_project::catalog::DeviceInfo { manufacturer: "Control4".into(), model: "ThermostatV2".into(), ..Default::default() });
        let cond = |name: &str, value: &str| Condition::Device {
            target: 21,
            name: name.into(),
            logic: None,
            params: vec![CodeParam { name: "MODE".into(), r#type: "STRING".into(), value: value.into() }],
        };
        let mut op = Op::AddConditional { device: 20, event: 1, parent: 0, before: 0, r#loop: false, condition: cond("IF_HVAC_MODE", "Heat"), display: String::new() };
        crate::program::complete(&mut op, &p, &cat).unwrap();
        // As Composer sent it on a Control4 controller: no comparison, MODE as text.
        let xml = op.calls(None)[0].encode(false);
        assert!(xml.contains("<name>IF_HVAC_MODE</name>") && xml.contains("<name>MODE</name>") && xml.contains("<static>Heat</static>"), "{xml}");
        assert!(!xml.contains("<conditional>"), "{xml}");
        assert!(xml.contains("If the HVAC mode on NAME is Heat"), "{xml}");
        // A built-in conditional whose format hasn't been seen stays refused.
        let mut unseen = Op::AddConditional { device: 20, event: 1, parent: 0, before: 0, r#loop: false, condition: cond("IF_FAN_MODE", "Auto"), display: String::new() };
        assert!(crate::program::complete(&mut unseen, &p, &cat).unwrap_err().contains("has no conditional “IF_FAN_MODE”"));
    }

    #[test]
    fn add_device_names_the_driver_parameter_by_file_type() {
        let c4i = Op::AddDevice { room: 1, name: "TV".into(), driver: "tv_Vizio_SV421XVT.c4i".into() }.calls(None);
        assert!(c4i[0].encode(false).contains(r#"<param name="c4i_name" type="string">tv_Vizio_SV421XVT.c4i</param>"#));
        let c4z = Op::AddDevice { room: 1, name: "AVR".into(), driver: "sony_strdn840.c4z".into() }.calls(None);
        assert!(c4z[0].encode(false).contains(r#"<param name="c4z_name" type="string">sony_strdn840.c4z</param>"#));
    }

    #[test]
    fn scheduler_entries_add_change_and_remove() {
        let mut before = sample();
        before.items.insert(100100, Item {
            id: 100100,
            name: "Scheduler".into(),
            kind: ItemKind::Agent,
            parent: before.root,
            children: vec![],
            driver: Some("control4_agent_scheduler.c4i".into()),
            properties: Default::default(),
        });
        let spec = |name: &str| crate::agents::ScheduleSpec {
            name: name.into(),
            enabled: true,
            time_base: crate::agents::TimeBase::Sunset,
            minutes: 0,
            randomize_minutes: 0,
            start_date: "2026-10-21".into(),
            start_on: None,
            repeat: crate::agents::Frequency::Daily,
            every: 1,
            days: vec![],
            end_date: None,
        };
        let mut after = before.clone();
        let mut ag = AgentState::default();
        Op::AddScheduleEntry { agent: 100100, entry: spec("Porch") }.predict(&mut after, &mut ag).unwrap();
        let d = diff(&before, &after, &AgentState::default(), &ag, &Names::default(), DiffOptions::default());
        let [Change::ScheduleAdded { name, when, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        assert_eq!((name.as_str(), when.as_str()), ("Porch", "Every day at Sunset, from 2026-10-21"));
        // Names are unique, as in Composer.
        assert!(Op::AddScheduleEntry { agent: 100100, entry: spec("porch") }.predict(&mut after.clone(), &mut ag.clone()).is_err());
        // Only Scheduler agents take entries.
        assert!(matches!(Op::AddScheduleEntry { agent: 20, entry: spec("x") }.predict(&mut after.clone(), &mut ag.clone()), Err(OpError::NotScheduler(20))));

        let before = after.clone();
        let before_ag = ag.clone();
        let mut later = spec("Porch");
        later.time_base = crate::agents::TimeBase::Clock;
        later.minutes = 1110;
        Op::ModifyScheduleEntry { agent: 100100, id: 1, entry: later, creator: 0, category: String::new() }.predict(&mut after, &mut ag).unwrap();
        let d = diff(&before, &after, &before_ag, &ag, &Names::default(), DiffOptions::default());
        let [Change::ScheduleChanged { field, from, to, .. }] = d.changes.as_slice() else { panic!("{:?}", d.changes) };
        assert_eq!((field.as_str(), from.as_str(), to.as_str()), ("time", "Sunset", "6:30 PM"));

        after.programming.insert(c4_project::event_key(100100, 1), sample().programming["20:1"].clone());
        Op::RemoveScheduleEntry { agent: 100100, id: 1 }.predict(&mut after, &mut ag).unwrap();
        assert!(ag.schedules[&100100].is_empty() && !after.programming.contains_key("100100:1"), "its programming goes too");
        let call = Op::RemoveScheduleEntry { agent: 100100, id: 7 }.calls(None)[0].encode(false);
        assert!(call.contains("&lt;command&gt;DELETE_ENTRY") || call.contains("<command>DELETE_ENTRY"), "{call}");
    }

    #[test]
    fn calls_match_composer() {
        let c = Op::RemoveConnection { consumer_device: 373, consumer_binding: 2, class: "AUDIO_SELECTION".into() }.calls(None);
        assert_eq!(
            c[0].encode(false),
            r#"<c4soap name="RemoveBinding" session="0" operation="RWX" category="composer" async="False"><param name="idconsumerdevice" type="number">373</param><param name="idconsumerbinding" type="number">2</param><param name="class" type="string">AUDIO_SELECTION</param></c4soap>"#
        );
    }

    #[test]
    fn sddp_identify_rejects_an_ip_and_accepts_a_usn() {
        // Device 20 is the SDDP TV in the fixture. Proven against a live Director: the address
        // must be the USN (the Director resolves it to the dial IP); a bare IP silently fails.
        let ip = Op::AddNetworkBinding {
            device: 20,
            binding: 6001,
            address_type: 1,
            address: "10.0.0.111".into(),
            search_type: "Samsung:QN75".into(),
        };
        assert!(matches!(ip.predict(&mut sample(), &mut AgentState::default()), Err(OpError::IdentifyWithIp { .. })));

        let usn = Op::AddNetworkBinding {
            device: 20,
            binding: 6001,
            address_type: 1,
            address: "Samsung:QN75-tv-00:11:22:33:44:55".into(),
            search_type: "Samsung:QN75".into(),
        };
        let mut p = sample();
        usn.predict(&mut p, &mut AgentState::default()).unwrap();
        let nb = p.network_bindings.iter().find(|n| n.device == 20 && n.binding == 6001).unwrap();
        // The Director derives the stored USN from the address param; the model mirrors that.
        assert_eq!(nb.uuid, "Samsung:QN75-tv-00:11:22:33:44:55");

        // A Zigbee identify (type 3) or a manual IP with no SDDP search type is left alone.
        let zig = Op::AddNetworkBinding { device: 20, binding: 6001, address_type: 3, address: "10.0.0.5".into(), search_type: String::new() };
        assert!(zig.predict(&mut sample(), &mut AgentState::default()).is_ok());
    }

    /// Copies are added one by one: each line, then what's inside it under the id the line is
    /// predicted to get, then switched off if the original was off.
    #[test]
    fn copies_paste_into_another_event() {
        use crate::program::{Condition, Control, kind};
        let mut p = sample();
        let add = |op: Op, p: &mut Project| op.predict(p, &mut AgentState::default()).unwrap();
        let lamp_on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        add(Op::AddConditional { device: 20, event: 2, parent: 0, before: 0, r#loop: false, condition: lamp_on, display: "If NAME is on".into() }, &mut p);
        add(Op::AddControl { device: 20, event: 2, parent: 1, before: 0, control: Control::Delay { ms: 5000 } }, &mut p);
        add(Op::SetCodeEnabled { device: 20, event: 2, id: 2, enabled: false }, &mut p);
        add(Op::AddElse { device: 20, event: 2, parent: 0, before: 0 }, &mut p);
        add(Op::AddControl { device: 20, event: 2, parent: 3, before: 0, control: Control::Stop }, &mut p);

        let mut copy = Op::CopyCode { device: 20, event: 1, parent: 0, before: 1, from_device: 20, from_event: 2, ids: vec![1], lines: vec![] };
        copy.prepare(&p, &AgentState::default());
        let before = max_code_id(&p.programming["20:1"]);
        add(copy.clone(), &mut p);
        let code = &p.programming["20:1"];
        let shape: Vec<(u32, u32, usize)> = code.iter().map(|c| (c.id, c.kind, c.children.len())).collect();
        assert_eq!(shape[..2], [(before + 1, kind::CONDITIONAL, 1), (before + 3, kind::ELSE, 1)], "pasted above the old first line");
        assert!(!code[0].children[0].enabled, "the copy of a disabled line is disabled");
        assert_eq!(p.programming["20:2"].len(), 2, "the original stays");

        let calls: Vec<String> = copy.calls(None).iter().map(|c| c.encode(false)).collect();
        assert_eq!(calls.len(), 5, "{calls:#?}");
        let has = |i: usize, s: &str| assert!(calls[i].contains(s), "call {i}: {}", calls[i]);
        has(0, r#"<param name="type" type="number">2</param>"#);
        has(0, r#"<param name="idbeforecodeitem" type="number">1</param>"#);
        has(1, &format!(r#"<param name="idparentcodeitem" type="number">{}</param>"#, before + 1));
        has(2, "EnableCodeItem");
        has(2, &format!(r#"<param name="idcodeitem" type="number">{}</param>"#, before + 2));
        has(3, r#"<param name="type" type="number">4</param>"#);
        has(4, &format!(r#"<param name="idparentcodeitem" type="number">{}</param>"#, before + 3));

        // Later steps name a line by the id Director really gave it.
        let steps = copy.code_steps().unwrap();
        let real = std::collections::HashMap::from([(before + 1, 900)]);
        assert!(steps[1].call(20, 1, &real).encode(false).contains(r#"<param name="idparentcodeitem" type="number">900</param>"#));
        assert!(Op::CopyCode { device: 20, event: 1, parent: 0, before: 0, from_device: 20, from_event: 2, ids: vec![3], lines: vec![] }
            .predict(&mut p.clone(), &mut AgentState::default())
            .is_err(), "an Else on its own");
    }

    /// A line changed in place keeps its id, what's inside it, its Else and whether it's
    /// enabled: one `UpdateCodeItemCommand` naming the line's device, as on the 3.3.3 Virtual
    /// Director.
    #[test]
    fn edits_keep_the_line() {
        use crate::program::{Condition, Control, LineSpec, kind};
        let mut p = sample();
        let add = |op: Op, p: &mut Project| op.predict(p, &mut AgentState::default()).unwrap();
        let on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let off = Condition::Device { target: 21, name: "LOAD_OFF".into(), logic: None, params: vec![] };
        add(Op::AddConditional { device: 20, event: 2, parent: 0, before: 0, r#loop: false, condition: on, display: "If NAME is on".into() }, &mut p);
        add(Op::AddControl { device: 20, event: 2, parent: 1, before: 0, control: Control::Delay { ms: 5000 } }, &mut p);
        add(Op::AddElse { device: 20, event: 2, parent: 0, before: 0 }, &mut p);
        add(Op::AddControl { device: 20, event: 2, parent: 3, before: 0, control: Control::Stop }, &mut p);
        add(Op::SetCodeEnabled { device: 20, event: 2, id: 1, enabled: false }, &mut p);

        let line = LineSpec::AddConditional { r#loop: false, condition: off, display: "If NAME is off".into() };
        let edit = Op::EditCode { device: 20, event: 2, id: 1, line };
        add(edit.clone(), &mut p);
        let code = &p.programming["20:2"];
        let shape: Vec<(u32, u32, Vec<u32>, bool)> = code.iter().map(|c| (c.id, c.kind, c.children.iter().map(|x| x.id).collect(), c.enabled)).collect();
        assert_eq!(shape, [(1, kind::CONDITIONAL, vec![2], false), (3, kind::ELSE, vec![4], true)]);
        assert_eq!(crate::program::code_text(&code[0], &p), "If Receiver is off");

        let calls: Vec<String> = edit.calls(None).iter().map(|c| c.encode(false)).collect();
        assert_eq!(calls.len(), 1);
        for want in [
            r#"name="UpdateCodeItemCommand""#,
            r#"<param name="iddevice" type="number">20</param><param name="idevent" type="number">2</param>"#,
            r#"<param name="idcodeitem" type="number">1</param><param name="idcodeitemdevice" type="number">21</param>"#,
            r#"<param name="display" type="string">If NAME is off</param>"#,
            "<name>LOAD_OFF</name>",
        ] {
            assert!(calls[0].contains(want), "{want} not in {}", calls[0]);
        }

        // A line keeps its kind: an If stays an If, a command a command; an Else has nothing to change.
        let delay = LineSpec::AddControl { control: Control::Delay { ms: 1000 } };
        let fails = |op: Op| assert!(op.predict(&mut p.clone(), &mut AgentState::default()).is_err(), "{op:?}");
        fails(Op::EditCode { device: 20, event: 2, id: 1, line: delay.clone() });
        fails(Op::EditCode { device: 20, event: 2, id: 3, line: delay.clone() });
        let as_while = LineSpec::AddConditional { r#loop: true, condition: Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] }, display: String::new() };
        fails(Op::EditCode { device: 20, event: 2, id: 1, line: as_while });
        fails(Op::EditCode { device: 20, event: 2, id: 2, line: LineSpec::AddControl { control: Control::Comment { text: "x".into() } } });
        add(Op::EditCode { device: 20, event: 2, id: 2, line: delay }, &mut p);
        let changed = &p.programming["20:2"][0].children[0];
        assert_eq!((changed.id, changed.display.as_str()), (2, "delay 1 second"));
    }

    /// An If with AND/OR parts as the 3.3.3 Virtual Director stores it: the parts in its
    /// `<expression>` (an AND or OR, then a test), the lines inside it in `<subitems>`.
    fn compound() -> Project {
        let xml = include_str!("../../c4-project/tests/fixtures/sample-project.xml").replacen(
            "<event_mgr>",
            r#"<event_mgr><event><deviceid>20</deviceid><eventid>2</eventid><codeitem><id>0</id><device>0</device><type>1</type><display></display><cmdcond/><subitems><codeitem><id>1</id><device>21</device><type>2</type><display>If NAME is on</display><cmdcond><deviceconditional owneridtype="" owneriditem="-1"><name>LOAD_ON</name></deviceconditional></cmdcond><expression><codeitem><id>3</id><device>100000</device><type>6</type><display>AND</display><cmdcond/><subitems/><enabled>True</enabled></codeitem><codeitem><id>4</id><device>20</device><type>2</type><display>NAME is off</display><cmdcond><deviceconditional owneridtype="" owneriditem="-1"><name>LOAD_OFF</name></deviceconditional></cmdcond><subitems/><enabled>True</enabled></codeitem></expression><subitems><codeitem><id>2</id><device>100000</device><type>5</type><display>inside</display><cmdcond/><subitems/><enabled>True</enabled></codeitem></subitems><enabled>True</enabled></codeitem></subitems><enabled>True</enabled></codeitem></event>"#,
            1,
        );
        Project::parse(&xml).unwrap()
    }

    /// A command to an agent just added can be copied with its existing parent If.
    /// At the wire level also exercise compound tests for known driver definitions.
    #[test]
    fn copying_an_edited_if_uses_the_confirmed_agent_for_its_tests_and_children() {
        use crate::program::{Condition, LineSpec};
        let mut p = compound();
        let agents = &mut AgentState::default();
        let mut add = Op::AddDriverAgent { driver: "service.c4z".into(), name: "Service".into(), project: 0, from_library: false };
        add.prepare(&p, agents);
        add.predict(&mut p, agents).unwrap();
        let target = p.next_item_id;
        let mut command = Op::AddCode { device: 20, event: 2, parent: 1, before: 0, target, command: "CHECK".into(), display: "Check NAME".into(), params: vec![] };
        let copy = Op::CopyCode { device: 20, event: 1, parent: 0, before: 0, from_device: 20, from_event: 2, ids: vec![1], lines: vec![] };
        crate::program::complete(&mut command, &compound(), &Default::default()).unwrap();
        check_new_line_refs(&[add, command.clone(), copy.clone()], &compound()).unwrap();
        command.predict(&mut p, agents).unwrap();
        let real = target + 1;
        let check_copy = |p: &Project, expected| {
            let mut copy = copy.clone();
            copy.prepare(p, &AgentState::default());
            copy.predict(&mut p.clone(), &mut AgentState::default()).unwrap();
            copy.retarget_items(&std::collections::HashMap::from([(target, real), (real, real + 1)]));
            let calls = copy.calls(None).iter().map(|c| c.encode(false)).collect::<String>();
            let hits = |id| calls.matches(&format!(r#"<param name="idcmdconddevice" type="number">{id}</param>"#)).count();
            assert_eq!(hits(real), expected);
            assert_eq!(hits(target), 0);
            assert_eq!(hits(crate::program::SYSTEM_DEVICE), 2, "the AND and comment keep their owner");
        };
        check_copy(&p, 1);
        let condition = Condition::Device { target, name: "READY".into(), logic: None, params: vec![] };
        let line = LineSpec::AddConditional { r#loop: false, condition, display: "NAME is ready".into() };
        for id in [1, 4] {
            Op::EditCode { device: 20, event: 2, id, line: line.clone() }.predict(&mut p, agents).unwrap();
        }
        check_copy(&p, 3);
    }

    #[test]
    fn compound_parts_are_read_apart_from_the_lines() {
        use crate::program::kind;
        let p = compound();
        let the_if = &p.programming["20:2"][0];
        assert_eq!(the_if.expression.iter().map(|c| (c.id, c.kind)).collect::<Vec<_>>(), [(3, kind::OPERATOR), (4, kind::CONDITIONAL)]);
        assert_eq!(the_if.children.iter().map(|c| c.id).collect::<Vec<_>>(), [2]);
        assert_eq!(crate::program::code_text(the_if, &p), "If Receiver is on AND TV is off");
        assert_eq!(crate::program::max_id(&p.programming["20:2"]), 4);
        // New lines inside the If go among its lines; the parts aren't lines.
        let mut q = p.clone();
        Op::AddControl { device: 20, event: 2, parent: 1, before: 2, control: crate::program::Control::Stop }.predict(&mut q, &mut AgentState::default()).unwrap();
        assert_eq!(q.programming["20:2"][0].children.iter().map(|c| c.id).collect::<Vec<_>>(), [5, 2]);
        let fails = |op: Op| assert!(op.predict(&mut p.clone(), &mut AgentState::default()).is_err(), "{op:?}");
        fails(Op::AddControl { device: 20, event: 2, parent: 4, before: 0, control: crate::program::Control::Stop });
        fails(Op::RemoveCode { device: 20, event: 2, id: 3, parts: vec![] });
        fails(Op::MoveCode { device: 20, event: 2, id: 4, parent: 0, before: 0 });
        fails(Op::SetCodeEnabled { device: 20, event: 2, id: 4, enabled: false });
        fails(Op::CopyCode { device: 20, event: 1, parent: 0, before: 0, from_device: 20, from_event: 2, ids: vec![3], lines: vec![] });
    }

    /// Parts are joined on with two `AddCodeItemToExpression` calls (an AND or OR, then the
    /// test) naming the If, flipped or changed with `UpdateCodeItemCommand`, and taken out in
    /// pairs with `RemoveCodeItem`, as on the 3.3.3 Virtual Director.
    #[test]
    fn compound_parts_are_added_changed_and_removed() {
        use crate::program::{Condition, Joiner, LineSpec, kind};
        let p = compound();
        let none = &mut AgentState::default();
        let lamp_on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let part_on = |id: u32, before: u32, operator: Joiner| Op::AddConditionPart {
            device: 20, event: 2, id, before, operator, condition: lamp_on.clone(), display: "NAME is on".into(),
        };
        let part = |before: u32, operator: Joiner| part_on(1, before, operator);
        let parts = |p: &Project| p.programming["20:2"][0].expression.iter().map(|c| (c.id, c.display.clone())).collect::<Vec<_>>();

        // At the end, then before the first AND.
        let mut q = p.clone();
        part(0, Joiner::Or).predict(&mut q, none).unwrap();
        assert_eq!(parts(&q), [(3, "AND".into()), (4, "NAME is off".into()), (5, "OR".into()), (6, "NAME is on".into())]);
        part(3, Joiner::And).predict(&mut q, none).unwrap();
        assert_eq!(parts(&q).iter().map(|x| x.0).collect::<Vec<_>>(), [7, 8, 3, 4, 5, 6]);
        assert_eq!(crate::program::code_text(&q.programming["20:2"][0], &q), "If Receiver is on AND Receiver is on AND TV is off OR Receiver is on");
        let calls: Vec<String> = part(3, Joiner::Or).calls(None).iter().map(|c| c.encode(false)).collect();
        assert_eq!(calls.len(), 2);
        for (call, (kind, device, text)) in calls.iter().zip([(6, 100000, "OR"), (2, 21, "NAME is on")]) {
            for want in [
                r#"<c4soap name="AddCodeItemToExpression""#.to_string(),
                r#"<param name="idexpressioncodeitem" type="number">1</param><param name="idbeforecodeitem" type="number">3</param>"#.into(),
                format!(r#"<param name="type" type="number">{kind}</param><param name="idcmdconddevice" type="number">{device}</param>"#),
                format!(r#"<param name="displayname" type="string">{text}</param>"#),
            ] {
                assert!(call.contains(&want), "{want} not in {call}");
            }
        }
        assert!(!calls[0].contains("<name>") && calls[1].contains("<name>LOAD_ON</name>"), "the AND/OR has no test of its own");

        // Only before an AND/OR, only on an If, never on a part, never into parts out of order.
        let fails = |op: Op, p: &Project| assert!(op.predict(&mut p.clone(), &mut AgentState::default()).is_err(), "{op:?}");
        fails(part(4, Joiner::And), &p);
        fails(part_on(4, 0, Joiner::And), &p);
        fails(part_on(2, 0, Joiner::And), &p);
        let mut bad = p.clone();
        bad.programming.get_mut("20:2").unwrap()[0].expression.pop();
        fails(part(0, Joiner::And), &bad);
        let mut w = p.clone();
        w.programming.get_mut("20:2").unwrap()[0].kind = kind::LOOP;
        fails(part(0, Joiner::And), &w);
        assert!(crate::program::check_parts(&q.programming["20:2"][0].expression).is_ok());

        // Flip the AND, change the test: the parts keep their ids.
        let mut q = p.clone();
        let flip = Op::EditCode { device: 20, event: 2, id: 3, line: LineSpec::Operator { operator: Joiner::Or } };
        flip.predict(&mut q, none).unwrap();
        let test = LineSpec::AddConditional { r#loop: false, condition: lamp_on.clone(), display: String::new() };
        Op::EditCode { device: 20, event: 2, id: 4, line: test.clone() }.predict(&mut q, none).unwrap();
        assert_eq!(parts(&q), [(3, "OR".into()), (4, "NAME LOAD_ON".into())]);
        assert_eq!(q.programming["20:2"][0].expression[1].device, 21);
        let call = flip.calls(None)[0].encode(false);
        assert!(call.contains(r#"<param name="idcodeitem" type="number">3</param><param name="idcodeitemdevice" type="number">100000</param><param name="display" type="string">OR</param>"#), "{call}");
        fails(Op::EditCode { device: 20, event: 2, id: 3, line: test }, &p);
        fails(Op::EditCode { device: 20, event: 2, id: 4, line: LineSpec::Operator { operator: Joiner::And } }, &p);
        fails(Op::EditCode { device: 20, event: 2, id: 1, line: LineSpec::Operator { operator: Joiner::And } }, &p);

        // A test goes with the AND/OR before it, whichever of the two is named.
        for id in [3, 4] {
            let mut q = p.clone();
            let mut rm = Op::RemoveConditionPart { device: 20, event: 2, id, ids: vec![] };
            rm.prepare(&q, none);
            assert_eq!(rm, Op::RemoveConditionPart { device: 20, event: 2, id, ids: vec![3, 4] });
            rm.predict(&mut q, none).unwrap();
            assert!(q.programming["20:2"][0].expression.is_empty());
            let calls: Vec<String> = rm.calls(None).iter().map(|c| c.encode(false)).collect();
            assert!(calls[0].contains(r#"name="idcodeitem" type="number">3<"#) && calls[1].contains(r#"name="idcodeitem" type="number">4<"#));
        }
        fails(Op::RemoveConditionPart { device: 20, event: 2, id: 2, ids: vec![] }, &p);
    }

    /// Lines with parts move, change, go and copy whole: a copy is the If, its parts on the id
    /// Director gives the If, then what's inside it, as Composer pastes.
    #[test]
    fn lines_with_parts_move_and_copy_whole() {
        use crate::program::{Condition, LineSpec};
        let p = compound();
        let none = &mut AgentState::default();
        let mut q = p.clone();
        Op::AddControl { device: 20, event: 2, parent: 0, before: 0, control: crate::program::Control::Stop }.predict(&mut q, none).unwrap();
        Op::MoveCode { device: 20, event: 2, id: 1, parent: 0, before: 0 }.predict(&mut q, none).unwrap();
        assert_eq!(q.programming["20:2"][1].expression.len(), 2, "the parts move with the If");
        let off = Condition::Device { target: 21, name: "LOAD_OFF".into(), logic: None, params: vec![] };
        Op::EditCode { device: 20, event: 2, id: 1, line: LineSpec::AddConditional { r#loop: false, condition: off, display: "If NAME is off".into() } }
            .predict(&mut q, none)
            .unwrap();
        assert_eq!(crate::program::code_text(&q.programming["20:2"][1], &q), "If Receiver is off AND TV is off");
        Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![] }.predict(&mut q.clone(), none).unwrap();

        let mut copy = Op::CopyCode { device: 20, event: 1, parent: 0, before: 0, from_device: 20, from_event: 2, ids: vec![1], lines: vec![] };
        copy.prepare(&p, none);
        let mut q = p.clone();
        copy.predict(&mut q, none).unwrap();
        let pasted = q.programming["20:1"].last().unwrap();
        assert_eq!((pasted.id, pasted.expression.iter().map(|x| x.id).collect::<Vec<_>>(), pasted.children[0].id), (3, vec![4, 5], 6));
        let calls: Vec<String> = copy.calls(None).iter().map(|c| c.encode(false)).collect();
        let methods: Vec<&str> = calls.iter().map(|c| c.split('"').nth(1).unwrap()).collect();
        assert_eq!(methods, ["AddCodeItem", "AddCodeItemToExpression", "AddCodeItemToExpression", "AddCodeItem"]);
        assert!(calls[1].contains(r#"<param name="idexpressioncodeitem" type="number">3</param>"#), "{}", calls[1]);
        assert!(calls[3].contains(r#"<param name="idparentcodeitem" type="number">3</param>"#), "{}", calls[3]);
        // The parts go on the id Director really gave the copy.
        let steps = copy.code_steps().unwrap();
        let real = std::collections::HashMap::from([(3, 900)]);
        assert!(steps[2].call(20, 1, &real).encode(false).contains(r#"<param name="idexpressioncodeitem" type="number">900</param>"#));
    }

    /// A line with parts, and one that takes lines with parts along, loses the parts first in
    /// the same change: removing a While with parts left its first part behind on the Virtual
    /// Director.
    #[test]
    fn removing_a_line_removes_its_parts_first() {
        use crate::program::kind;
        let none = &mut AgentState::default();
        let mut w = compound();
        w.programming.get_mut("20:2").unwrap()[0].kind = kind::LOOP;
        let mut rm = Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![] };
        rm.prepare(&w, none);
        assert_eq!(rm, Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![3, 4] });
        let calls: Vec<String> = rm.calls(None).iter().map(|c| c.encode(false)).collect();
        let gone: Vec<&str> = calls.iter().map(|c| c.split(r#"name="idcodeitem" type="number">"#).nth(1).unwrap().split('<').next().unwrap()).collect();
        assert_eq!(gone, ["3", "4", "1"]);
        rm.predict(&mut w, none).unwrap();
        assert!(w.programming["20:2"].is_empty());

        // An If whose Else holds an If with parts: those go first too.
        let mut p = compound();
        let mut inner = p.programming["20:2"][0].clone();
        inner.id = 6;
        for (x, id) in inner.expression.iter_mut().zip([7, 8]) {
            x.id = id;
        }
        inner.children.clear();
        let code = p.programming.get_mut("20:2").unwrap();
        code[0].expression.clear();
        code.push(c4_project::CodeItem { id: 5, kind: kind::ELSE, device: 100000, display: "Else".into(), enabled: true, cmdcond: String::new(), children: vec![inner], expression: vec![] });
        let mut rm = Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![] };
        rm.prepare(&p, none);
        assert_eq!(rm, Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![7, 8] });
        let mut lone = Op::RemoveCode { device: 20, event: 2, id: 2, parts: vec![] };
        lone.prepare(&p, none);
        assert_eq!(lone.calls(None).len(), 1, "a line with no parts is one call");
    }

    /// A line or part added in a change can't be named later in it: its id is only predicted,
    /// and a call Director refuses still uses one up.
    #[test]
    fn new_lines_are_not_named_in_the_same_change() {
        use crate::program::{Condition, Joiner};
        let p = compound();
        let on = Condition::Device { target: 21, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let new_if = Op::AddConditional { device: 20, event: 2, parent: 0, before: 0, r#loop: false, condition: on.clone(), display: String::new() };
        let part_on = |id: u32| Op::AddConditionPart { device: 20, event: 2, id, before: 0, operator: Joiner::And, condition: on.clone(), display: String::new() };
        let err = check_new_line_refs(&[new_if.clone(), part_on(5)], &p).unwrap_err();
        assert!(err.contains("change 2") && err.contains("#5"), "{err}");
        assert!(check_new_line_refs(&[new_if.clone(), Op::AddControl { device: 20, event: 2, parent: 5, before: 0, control: crate::program::Control::Stop }], &p).is_err());
        assert!(check_new_line_refs(&[part_on(1), Op::RemoveConditionPart { device: 20, event: 2, id: 6, ids: vec![] }], &p).is_err());
        assert!(check_new_line_refs(&[Op::RemoveCode { device: 20, event: 2, id: 1, parts: vec![] }, Op::SetCodeEnabled { device: 20, event: 2, id: 2, enabled: false }], &p).is_err());
        // Lines that were there before are fine, however many ops name them.
        assert!(check_new_line_refs(&[new_if, part_on(1), Op::MoveCode { device: 20, event: 2, id: 1, parent: 0, before: 0 }], &p).is_ok());
    }

    #[test]
    fn clear_project_keeps_the_root_and_agents() {
        let p = sample();
        let mut q = p.clone();
        Op::ClearProject.predict(&mut q, &mut AgentState::default()).unwrap();
        assert!(q.items.values().all(|i| Some(i.id) == p.root || i.kind == ItemKind::Agent));
        assert!(q.bindings.is_empty() && q.network_bindings.is_empty() && q.programming.is_empty());
        let x = Op::ClearProject.calls(None)[0].encode(false);
        assert!(x.contains(r#"name="New""#) && !x.contains("<param"), "{x}");
    }
}
