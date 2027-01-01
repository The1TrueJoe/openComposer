import type { RunOutcome,
  BugReport, CrashRecord, LightLedChanges, CopySettingsArgs, CopyPreview, RenameManyArgs, RenamePreview, SceneFromRoomArgs, ScenePreview, Activity, Announcement, SwapOverride, SwapPlan, RepointCandidate, RepointPlan, ProposalPlan, PlanSummary, LoadPlanOutcome, AppStatus, Approval, BackupInfo, ConnectionRow, ConversationInfo, Diff,
  DirectorInfo, DriverDoc, DriverSource, DriverUpdateCheck, UpdateDriversOutcome, Events, ItemDetail, McpStatus, NetworkView, Op, Outcome, Overview,
  ProgrammingEvent, VariableRow, Provider, ProviderStatus, SavedDirector, AccessMode, TreeNode, ZigbeeQuery, ZigbeeOverview, BackupResult, LogsResult,
  AddDriverArgs, ControllerDriver, LibraryDriver, UiContext, CommandParam, DeviceState, Effort, AuthRequest, McpGrant, DriverTab, DriverDocs, LuaOutput, AgentView, AgentCatalog, LiveMenus, RoomNavigator, RoomWallpaper, Wallpapers, CopyOutcome, CustomButtons, Favorites, RoomRemoteInfo,
  OsUpdates, OsUpdateStatus, OsUpdateCheck, StartOsUpdateOutcome,
  FileEdit, FileListing, FileText, TerminalOpened, LanLogin, LanOpenArgs, LanOpened,
  DriverMemoryReport, Report, ReportKind, MigrationArgs, MigrationPlanResult, MigrationResult, ProcPoll, SysAbout, SysInfo, SysLogs, SysOverview, SysService, SysmanAction,
  LogSource, MediaChannels, ZwaveAction, ZwaveView, TakeoverStatus, TakeoverParams, TakeoverReport, TakeoverHealth, RevertParams, SidecarDetection, FoundCert, SceneFile, SceneImportOutcome, UpdateStatus, WhatsNew, CameraInfo, CameraStream, CameraUrl, CameraSnapshot, CameraChange, CameraEntry, CameraLive, CameraCheck,
} from "./types";
import type { Appearance, BrowseFilter, BrowseResult, BrowsedDriver, DownloadJob, EventFeed, MediaGrid, ServiceArea, ServiceStatus, SpeedTestConfig, UpdateDriversPreview } from "./types";
import type { LightingDefaults, LightingDefaultsView, LocationField, PostcodePlace, ProjectNotes, ProjectOwner, ProjectSettings } from "./types";
import type { SourceArtwork, SourceContent } from "./sourceTypes";
import type { DoctorResult, HandoverResult, MqttSnapshot, MqttWatchState, NetScan, NetScanArgs, SpeedHistory, SpeedRun, WifiChannels } from "./toolTypes";
import type { ServerConfig } from "./server";
import type { ActionName } from "./actions.gen";
import { track } from "../lib/perf";

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
type Listen = <K extends keyof Events>(event: K, handler: (payload: Events[K]) => void) => Promise<() => void>;

// Inside Tauri the real IPC; against openComposer's server, HTTP (`window.__OC_SERVER__`, set by
// the server or a page embedding the UI, or VITE_OC_SERVER at build time); otherwise, in a plain
// browser (`npm run dev` without the app), a fixture backend, so every screen can be built and
// looked at without a controller. Loaded lazily so the fixtures never reach the production
// bundle's first chunk.
declare global {
  interface Window {
    __OC_SERVER__?: ServerConfig;
  }
}

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const server: ServerConfig | null = inTauri || typeof window === "undefined" ? null
  : window.__OC_SERVER__ ?? (import.meta.env.VITE_OC_SERVER ? { url: import.meta.env.VITE_OC_SERVER as string } : null);

const backend: Promise<{ invoke: Invoke; listen: Listen }> = inTauri
  ? Promise.all([import("@tauri-apps/api/core"), import("@tauri-apps/api/event")]).then(([core, event]) => ({
      invoke: core.invoke as Invoke,
      listen: (async (name, handler) => event.listen(name, (e) => handler(e.payload as never))) as Listen,
    }))
  : server
    ? import("./server").then((m) => m.connect(server) as { invoke: Invoke; listen: Listen })
    : import("../lib/mock").then((m) => ({ invoke: m.invoke, listen: m.listen }));

export const isMock = !inTauri && !server;

/** Where a path on openComposer's local server is, from this page: the app's window reaches
 *  it on loopback at `port`; a browser page on opencomposer-server, next to the page. */
export function localUrl(path: string, port: number): string {
  if (/^(data|blob):/.test(path)) return path;
  if (inTauri) return `http://127.0.0.1:${port}/${path}`;
  if (server) {
    const base = new URL(server.url ?? ".", document.baseURI);
    if (!base.pathname.endsWith("/")) base.pathname += "/";
    return new URL(path, base).href;
  }
  return path;
}
/** In a browser against openComposer's server: files and folders are the server's. */
export const onServer = !!server;

// Reads that change nothing: the same one asked while it is already on its way (the app and a
// pane both reading the status, three panes reading the tree) shares that call. Never a write:
// two of those are two writes.
const SHARED = new Set([
  "app_status", "update_status", "approvals", "agent_providers", "agent_list", "whats_new",
  "action:project_tree", "action:get_item", "action:list_connections", "action:controller_drivers",
  "action:library_drivers", "action:network_status", "action:driver_tabs", "action:get_programming",
  "action:get_variables", "action:controller_system", "action:service_status", "action:takeover_health",
]);
const inFlight = new Map<string, Promise<unknown>>();

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  // `action` is one command for every project tool; its timing is per tool.
  const name = cmd === "action" && typeof args?.name === "string" ? `action:${args.name}` : cmd;
  if (!SHARED.has(name)) {
    // Anything else may be a write: a read asked after it starts (or ends) must not get an
    // answer that set out before it.
    const writes = name !== "set_ui_context";
    if (writes) inFlight.clear();
    const p = track(name, backend.then((b) => b.invoke<T>(cmd, args)));
    if (writes) p.then(() => inFlight.clear(), () => inFlight.clear());
    return p;
  }
  const key = `${name}|${JSON.stringify(args ?? null)}`;
  const had = inFlight.get(key);
  if (had) return had as Promise<T>;
  const p = track(name, backend.then((b) => b.invoke<T>(cmd, args)));
  inFlight.set(key, p);
  const done = () => { if (inFlight.get(key) === p) inFlight.delete(key); };
  p.then(done, done);
  return p;
}

/** Subscribe to a backend event; resolves to the unsubscribe function. */
export async function on<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void) {
  return (await backend).listen(event, handler);
}

/** Commands reject with the backend's own sentence; make sure that is what gets shown. */
export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}

// Project reads and writes all go through the one `action` command, named after the MCP tool
// they mirror (the registry's names: `actions.gen.ts`). Arguments keep the Rust (snake_case)
// field names: serde reads them, not Tauri.
export const action = <T>(name: ActionName, args?: Record<string, unknown>) => call<T>("action", { name, args: args ?? null });

export interface ConnectionsFilter {
  device?: number;
  class?: string;
  unconnected_only?: boolean;
}

export const api = {
  status: () => call<AppStatus>("app_status"),
  importPem: (cert: string, key: string | null) => call<void>("import_identity_pem", { cert, key }),
  importP12: (path: string, password: string) => call<void>("import_identity_p12", { path, password }),
  /** Any picked/dropped certificate files; a .p12 without a password rejects with a message
   *  starting "NEEDS_PASSWORD:". */
  importFiles: (paths: string[], password: string | null = null) => call<void>("import_identity_files", { paths, password }),
  /** Client certificates found where Composer Pro keeps one, to reuse without exporting by hand. */
  discoverCerts: () => call<FoundCert[]>("discover_certs"),

  addDirector: (name: string, host: string, mode: AccessMode) => call<SavedDirector>("add_director", { name, host, mode }),
  updateDirector: (id: string, patch: { name?: string; host?: string; mode?: AccessMode; webApi?: boolean; webApiAddr?: string; proxy?: string; address?: string; mac?: string }) =>
    call<void>("update_director", { id, ...patch }),
  removeDirector: (id: string) => call<void>("remove_director", { id }),
  setActiveDirector: (id: string) => call<void>("set_active_director", { id }),
  forgetFingerprint: (id: string) => call<void>("forget_fingerprint", { id }),
  connect: (id: string) => call<{ id: string; mode: AccessMode; info: DirectorInfo }>("connect_director", { id }),
  disconnect: (id: string) => call<void>("disconnect_director", { id }),
  discoverControllers: () => call<Announcement[]>("discover_controllers"),
  /** The first-run setup was finished or skipped (`true`), or should run again (`false`). */
  finishSetup: (done: boolean) => call<void>("finish_setup", { done }),

  approvals: () => call<Approval[]>("approvals"),
  decide: (id: string, approve: boolean, note?: string) => call<boolean>("decide_approval", { id, approve, note: note ?? null }),
  activity: () => call<Activity[]>("activity"),

  updateMcp: (p: { port?: number; lan?: boolean; newToken?: boolean }) => call<McpStatus>("update_mcp", p),
  updateAgent: (p: { provider?: Provider; claudePath?: string; codexPath?: string; model?: string }) => call<void>("update_agent", p),
  /** MCP clients waiting for the person to approve their sign-in. */
  mcpAuthPending: () => call<AuthRequest[]>("mcp_auth_pending"),
  mcpAuthDecide: (id: string, approve: boolean) => call<boolean>("mcp_auth_decide", { id, approve }),
  mcpGrants: () => call<McpGrant[]>("mcp_grants"),
  mcpRevoke: (id: string) => call<void>("mcp_revoke", { id }),
  agentProviders: () => call<ProviderStatus[]>("agent_providers"),
  agentList: () => call<ConversationInfo[]>("agent_list"),
  agentNew: (provider?: Provider, model?: string | null, effort?: Effort | null) =>
    call<ConversationInfo>("agent_new", { provider: provider ?? null, model: model || null, effort: effort || null }),
  /** Switch model/effort mid-conversation: the CLI restarts and resumes the same session. */
  agentConfigure: (id: string, model: string | null, effort: Effort | null) =>
    call<ConversationInfo>("agent_configure", { id, model: model || null, effort: effort || null }),
  /** `attachments` are absolute paths; the backend copies them where the agent may read them. */
  agentSend: (id: string, text: string, attachments: string[] = []) => call<void>("agent_send", { id, text, attachments }),
  agentStop: (id: string) => call<void>("agent_stop", { id }),
  agentDelete: (id: string) => call<void>("agent_delete", { id }),

  overview: () => action<Overview>("project_overview"),
  tree: () => action<{ tree: TreeNode | null; project: string }>("project_tree"),
  findItems: (query: string, kind?: string) =>
    action<{ matches: { id: number; name: string; kind: string; driver: string | null; path: string }[] }>("find_items", { query, kind }),
  item: (id: number) => action<ItemDetail>("get_item", { id }),
  /** A camera device's (or camera proxy's) settings and what its driver offers. */
  camera: (id: number) => action<CameraInfo>("camera", { id }),
  cameraUrl: (id: number, stream: CameraStream, width?: number, height?: number, fps?: number) =>
    action<CameraUrl>("camera_url", { id, stream, width, height, fps }),
  /** The snapshot the camera serves, fetched from this computer. */
  cameraSnapshot: (id: number, width?: number, height?: number) =>
    action<CameraSnapshot>("camera_snapshot", { id, stream: "snapshot", width, height }),
  setRoutineField: (id: number, field: string, expected: string, value: string) =>
    action<Outcome>("set_routine_field", { id, field, expected, value }),
  setLightLeds: (id: number, changes: LightLedChanges) =>
    action<Outcome>("set_light_leds", { id, ...changes }),
  /** Each light's level and colour right now, against what a lighting scene holds; proposes nothing. */
  scenePreview: (a: SceneFromRoomArgs) => action<ScenePreview>("scene_from_room", { ...a, preview: true }),
  /** Set a lighting scene to how its lights are now, as one approval. */
  sceneFromRoom: (a: SceneFromRoomArgs) => action<Outcome & Partial<ScenePreview>>("scene_from_room", { ...a }),
  /** What `renameMany` would make each name, proposing nothing. */
  renamePreview: (a: RenameManyArgs) => action<RenamePreview>("rename_many", { ...a, preview: true }),
  /** Rename many items as one approval. */
  renameMany: (a: RenameManyArgs) => action<Outcome & Partial<RenamePreview>>("rename_many", { ...a }),
  /** What copying a device's settings would change on each target; proposes nothing. */
  copyPreview: (a: CopySettingsArgs) => action<CopyPreview>("copy_settings", { ...a, preview: true }),
  /** Copy a device's settings to others of its kind, as one approval. */
  copySettings: (a: CopySettingsArgs) => action<Outcome & Partial<CopyPreview>>("copy_settings", { ...a }),
  /** Every camera in the project, for the Cameras page. */
  cameras: () => action<{ cameras: CameraEntry[] }>("cameras"),
  /** Start a live view of one stream; stop it with `cameraLiveStop`. */
  cameraLive: (id: number, stream: CameraStream, width?: number, height?: number, fps?: number) =>
    action<CameraLive>("camera_live", { id, stream, width, height, fps }),
  cameraLiveStop: (token: string) => action<{ status: string }>("camera_live_stop", { token }),
  /** Check a camera from the driver to the video, read-only. */
  cameraCheck: (id: number) => action<CameraCheck>("camera_check", { id }),
  /** Use this login for the camera; `save` keeps it in the system keyring. */
  cameraLogin: (id: number, username: string, password: string, save: boolean) =>
    action<{ status: string; saved: boolean; warning: string | null }>("camera_login", { id, username, password, save }),
  cameraForgetLogin: (id: number) => action<{ status: string }>("camera_forget_login", { id }),
  /** Change camera settings in one approval (Composer's Camera Properties Set buttons). */
  setCamera: (id: number, changes: CameraChange[], reason?: string) => action<Outcome>("set_camera", { id, changes, reason }),
  connections: (f: ConnectionsFilter = {}) => action<{ connections: ConnectionRow[] }>("list_connections", { ...f }),
  programming: (device?: number) => action<{ events: ProgrammingEvent[] }>("get_programming", { device }),
  variables: (device?: number, hidden = false) => action<{ variables: VariableRow[] }>("get_variables", { device, hidden }),
  repairBindings: (director: string, ops: Op[]) => action<Outcome>("propose_changes", { director, ops, reason: "Refresh verified network identities." }),
  network: () => action<NetworkView>("network_status"),
  sddp: (seconds?: number, pattern?: string) => action<{ devices: Announcement[] }>("discover_sddp", { seconds, pattern }),
  /** Detect a Composer Pro remote-support session on this computer (its 10.123.x.y relay). */
  detectSidecar: () => action<SidecarDetection>("detect_sidecar"),
  /** One raw zserver answer; `server` is the controller's device id (default the Director's own). */
  zigbee: (query: ZigbeeQuery, server?: number) => action<unknown>("zigbee", { query, server }),
  /** Every Zigbee mesh, decoded, with the bound devices and a health verdict per node. */
  zigbeeOverview: (server?: number) => action<ZigbeeOverview>("zigbee_overview", { server }),

  /** The controller itself, from its system manager (the System page). */
  driverMemory: () => action<DriverMemoryReport>("controller_system", { part: "driver_memory" }),
  systemOverview: () => action<SysOverview>("controller_system", { part: "overview" }),
  systemLive: () => action<ProcPoll>("controller_system", { part: "live" }),
  /** The live reading, and the backend's shared reader kept going a minute (`system-live`). */
  systemLiveWatch: () => action<ProcPoll>("controller_system", { part: "live_watch" }),
  systemAbout: () => action<SysAbout>("controller_system", { part: "about" }),
  maintenance: () => action<{ controllers: { device: number; name: string; address: string; reboot: Op | null }[] }>("controller_system", { part: "maintenance" }),
  recovery: () => action<{ device: number; status: string; active: boolean }[]>("controller_system", { part: "recovery" }),
  systemServices: () => action<{ services: SysService[] }>("controller_system", { part: "services" }),
  systemInfo: () => action<SysInfo>("controller_system", { part: "system" }),
  systemTimezones: () => action<{ timezones: string[] }>("controller_system", { part: "timezones" }),
  systemLogs: () => action<SysLogs>("controller_system", { part: "logs" }),
  systemAction: (change: SysmanAction, reason?: string, director?: string) => action<Outcome>("controller_action", { director, change, reason: reason ?? null }),
  systemNetTest: (host: string | null, port: number | null) => action<{ answer: string[] }>("controller_net_test", { host, port }),
  /** The MQTT page's live watch of the controller's broker: start (or change filter), stop. */
  mqttWatch: (filter: string, clear = false) => action<{ state: MqttWatchState | null }>("mqtt_watch", { filter, clear }),
  mqttStop: () => action<{ state: MqttWatchState | null }>("mqtt_watch", { stop: true }),
  mqttSnapshot: (a: { filter?: string; contains?: string; history?: number; payload_cap?: number; limit?: number } = {}) => action<MqttSnapshot>("mqtt_snapshot", a),
  /** Publish one message (one approval; it can't be taken back). */
  mqttPublish: (topic: string, payload: string, retain: boolean, reason?: string) => action<Outcome>("mqtt_publish", { topic, payload, retain, reason: reason ?? null }),
  networkScan: (a: NetScanArgs) => action<NetScan>("network_scan", { ...a }),
  networkScanStop: () => action<{ stopped: boolean }>("network_scan_stop"),
  /** This computer to the controller, the internet from here, or both; kept in the site's history. */
  speedTest: (target: "controller" | "internet" | "both") => action<{ runs: SpeedRun[]; history: SpeedRun[] }>("speed_test", { target }),
  speedTestHistory: () => action<SpeedHistory>("speed_test_history"),
  setSpeedTestEndpoint: (c: SpeedTestConfig) => action<{ speed_test: SpeedTestConfig }>("speed_test_settings", { ...c }),
  /** Nearby Wi-Fi from this computer against the site's Zigbee channels. */
  wifiChannels: () => action<WifiChannels>("wifi_channels"),
  doctor: (checks?: string[], backup_days?: number) => action<DoctorResult>("doctor", { checks: checks ?? [], backup_days }),
  doctorExport: (path: string, format: "markdown" | "json") => action<{ path: string }>("doctor_export", { path, format }),
  handoverCheck: (checks?: string[]) => action<HandoverResult>("project_handover_check", { checks: checks ?? [] }),
  handoverExport: (path: string, format: "markdown" | "csv" | "json") => action<{ path: string }>("project_handover_export", { path, format }),
  /** Set a controller logger's level (one approved change). */
  setLogLevel: (logger: string, level: string) => action<Outcome>("log_level", { logger, level }),
  /** Follow a controller log file; lines arrive as `controller-log` events with this id. */
  logStart: (file: string) => call<number>("controller_log_start", { director: null, file }),
  logStop: (id: number) => call<void>("controller_log_stop", { id }),
  /** The controller's files over openComposer's SSH key (needs the controller taken over). */
  listFiles: (path: string) => action<FileListing>("list_controller_files", { path }),
  readFile: (path: string, max_bytes?: number) => action<FileText>("read_controller_file", { path, max_bytes: max_bytes ?? null }),
  /** Save a file, or a folder as .tar.gz, at `to` on this computer. */
  downloadFile: (path: string, to: string) => action<{ saved: string; bytes: number; folder: boolean }>("download_controller_file", { path, to }),
  /** One approved change; undo puts back what it replaced. */
  changeFile: (change: FileEdit, reason?: string) => action<Outcome & { notes?: string[] }>("change_controller_file", { change, reason: reason ?? null }),
  /** A root shell for the terminal; output arrives as `terminal-output` events. Rejects with
   *  "CONFIRM_ROOT_SHELL: …" on an Approve Director until asked again with `confirmed`. */
  terminalOpen: (cols: number, rows: number, confirmed: boolean) => call<TerminalOpened>("terminal_open", { director: null, cols, rows, confirmed }),
  terminalInput: (id: number, data: string) => call<void>("terminal_input", { id, data }),
  terminalResize: (id: number, cols: number, rows: number) => call<void>("terminal_resize", { id, cols, rows }),
  terminalClose: (id: number) => call<void>("terminal_close", { id }),
  /** A terminal to a LAN device; output arrives as `lan-terminal-output` events. Rejects with
   *  "HOST_KEY_UNKNOWN:{json}", "HOST_KEY_CHANGED:{json}", "NEEDS_LOGIN: …" or
   *  "CONFIRM_ROOT_SHELL: …" when the window has to ask first. */
  lanOpen: (a: LanOpenArgs, cols: number, rows: number) => action<LanOpened>("lan_terminal_open", { ...a, cols, rows }),
  lanInput: (id: number, data: string) => action<null>("lan_terminal_input", { id, data }),
  lanResize: (id: number, cols: number, rows: number) => action<null>("lan_terminal_resize", { id, cols, rows }),
  lanClose: (id: number) => action<null>("lan_terminal_close", { id }),
  lanLogins: () => action<{ logins: LanLogin[] }>("lan_logins"),
  forgetLanLogin: (l: LanLogin) => action<{ logins: LanLogin[] }>("forget_lan_login", { ...l }),
  forgetHostKey: (host: string, port: number) => action<{ forgotten: boolean }>("forget_host_key", { host, port }),
  searchDrivers: (q: { text?: string; search_type?: string; rows?: number }) =>
    action<{ total: number; sources: Partial<Record<DriverSource, { total?: number; shown?: number; error?: string }>>; drivers: DriverDoc[] }>(
      "search_drivers", { ...q, text: q.text ?? "" }),
  /** Every driver the project's devices run, checked against both databases (read-only). */
  checkDriverUpdates: () => action<DriverUpdateCheck>("check_driver_updates"),
  /** Update these drivers (all found when empty) in one approval; resolves once it is decided,
   *  then waits up to `wait_secs` for devices to report the new versions. */
  updateDrivers: (drivers: { filename: string; from: string }[], reason?: string, wait_secs = 0) =>
    action<UpdateDriversOutcome>("update_drivers", { drivers, reason, wait_secs }),
  /** The batch those drivers would make: versions, devices and flags. Fetches and checks the files; changes nothing. */
  previewDriverUpdates: (drivers: { filename: string; from: string }[]) =>
    action<UpdateDriversPreview>("update_drivers", { drivers, preview: true }),
  /** A page of both online driver sources for a filter, marked with what the library holds. */
  browseDrivers: (f: BrowseFilter, page = 0, facets = false) =>
    action<BrowseResult>("browse_drivers", { ...f, source: f.source ?? "all", page, rows: 50, facets }),
  /** Start downloading picked drivers, or every result of a filter, into the library. */
  downloadDrivers: (a: { drivers?: Pick<BrowsedDriver, "source" | "filename" | "id" | "name" | "version" | "md5">[]; all?: boolean } & BrowseFilter) =>
    action<DownloadJob>("download_drivers", { ...a, source: a.source ?? "all" }),
  /** The download job's progress; or cancel / resume it. */
  driverDownloads: (act: "status" | "cancel" | "resume" = "status") =>
    action<{ job?: DownloadJob | null; message?: string } & Partial<DownloadJob>>("driver_downloads", { action: act }),
  listBackups: () => action<{ backups: BackupInfo[] }>("list_backups"),
  backupNow: (zwave_memory = false) => action<BackupResult>("backup_project", { zwave_memory }),
  /** The Z-Wave agent's controllers, bound nodes and recent pushes (untested). */
  zwave: () => action<ZwaveView>("zwave"),
  /** One approval, then the agent's answers. */
  zwaveControl: (change: ZwaveAction, reason?: string) => action<Outcome & { answers?: ZwaveView["recent"] }>("zwave_control", { action: change, reason }),
  diagnosticsIgnore: (devices: number[], ignore: boolean) => action<Outcome>("diagnostics_ignore", { devices, ignore }),
  resetZigbeeCounters: (server?: number) => action<Outcome>("reset_zigbee_counters", { server }),
  /** The controller's logs as a snapshot zip, as Composer's Device Logs › Download saves it. */
  downloadLogs: (path?: string, device?: number) => action<LogsResult>("download_logs", { path, device }),
  /** The devices whose logs the controller can fetch: itself, other controllers, touch screens. */
  logSources: () => action<{ sources: LogSource[] }>("log_sources"),
  /** A tuner's channel list, from Director's media database. */
  mediaChannels: (device: number) => action<MediaChannels>("media_channels", { device }),
  compare: (from: string, to: string, runtime = false) => action<{ from: string; to: string; diff: Diff; investigation?: { counts: Record<string, number>; possible_matches: { location: string[]; name: string; from: number; to: number }[] } }>("compare_projects", { from, to, runtime }),
  directorRead: (method: string, params: Record<string, unknown> = {}) => action<unknown>("director_read", { method, params }),
  /** Resolves only once the change was approved and applied, declined, or expired. */
  propose: (ops: Op[], reason?: string, director?: string) => action<Outcome>("propose_changes", { director, ops, reason }),
  loadBackup: (backup: string, reason?: string, director?: string) => action<Outcome>("load_backup", { backup, reason, director }),
  /** Empty the whole project (Composer's Clear Project); always asks on a card. */
  clearProject: () => action<Outcome>("clear_project"),
  /** What moving a project to another controller would do; nothing is written. */
  planMigration: (args: MigrationArgs) => action<MigrationPlanResult>("plan_migration", args as unknown as Record<string, unknown>),
  /** Move it: one approval covers the whole plan; progress comes as `migration` events. */
  applyMigration: (args: MigrationArgs) => action<MigrationResult>("apply_migration", args as unknown as Record<string, unknown>),
  /** Propose the changes that take an applied change back; resolves like `propose`. */
  undoChange: (approval_id: string, reason?: string) => action<Outcome>("undo_change", { approval_id, reason }),
  /** Advanced Lighting scenes as a file (all when `scenes` is empty), written to `path` if given. */
  exportScenes: (scenes: string[] = [], path?: string) =>
    action<{ file: SceneFile; path: string | null; scenes: number }>("export_scenes", { scenes, path }),
  /** Bring scenes from a file into this project, as one approval. */
  importScenes: (path: string) => action<SceneImportOutcome>("import_scenes", { path }),
  /** Driver files installed on the controller (needs its web API). */
  controllerDrivers: () => action<{ drivers: ControllerDriver[] }>("controller_drivers"),
  /** Driver files in openComposer's library on this computer. */
  libraryDrivers: () => action<{ drivers: LibraryDriver[] }>("library_drivers"),
  /** Copy a .c4z/.c4i into the library. */
  importDriver: (path: string) => action<LibraryDriver>("import_driver", { path }),
  /** Install-if-needed, add and optionally identify, as one approval. Like `propose`, resolves
   *  once it is decided; fails up front when the file is nowhere openComposer can get it. */
  addDriver: (a: AddDriverArgs) => action<Outcome>("add_driver", { ...a }),
  /** How `old`'s wiring, settings and name would move onto `new` (read-only). */
  planDriverSwap: (old: number, next: number, overrides: SwapOverride[] = []) =>
    action<SwapPlan>("plan_driver_swap", { old, new: next, overrides }),
  /** Propose that plan as one approval; resolves once it is decided. */
  applyDriverSwap: (old: number, next: number, overrides: SwapOverride[] = []) =>
    action<Outcome>("apply_driver_swap", { old, new: next, overrides }),
  /** Devices of the same type that `from`'s programming could move to (read-only). */
  repointCandidates: (from: number) => action<{ from: number; from_name: string; candidates: RepointCandidate[] }>("plan_repoint_programming", { from }),
  /** Every line that acts on `from`, and what it becomes on `to` (read-only). */
  planRepoint: (from: number, to: number) => action<RepointPlan>("plan_repoint_programming", { from, to }),
  /** Propose that plan as one approval; resolves once it is decided. */
  repointProgramming: (from: number, to: number) => action<Outcome>("repoint_programming", { from, to }),
  /** Read a proposal PDF into a draft plan and match drivers (read-only). `agent` reads it with
   *  the user's own Claude Code first. */
  planFromProposal: (path: string, agent = false) => action<PlanSummary>("plan_from_proposal", { path, agent }),
  /** Match drivers again, for the items named (every item when empty). */
  matchPlan: (plan: ProposalPlan, items: string[] = []) => action<PlanSummary>("match_plan", { plan, items }),
  /** Propose the plan, on approval cards; resolves once they're decided. `confirm` is the
   *  project's name, needed to clear a project that has rooms for "new". */
  loadPlan: (plan: ProposalPlan, mode: "add" | "new", confirm?: string) =>
    action<LoadPlanOutcome>("load_plan", { plan, mode, confirm }),
  exportPlan: (plan: ProposalPlan, path: string) => action<{ path: string }>("export_plan", { plan, path }),

  /** Driver icons as data URLs, for the drivers that carry one (.c4z); the rest get none. */
  driverIcons: (filenames?: string[]) => action<{ icons: Record<string, string> }>("driver_icons", { filenames }),
  /** The driver's own web pages (its `<tabs>`), as URLs openComposer serves. */
  driverTabs: (device: number) => action<{ tabs: DriverTab[] }>("driver_tabs", { device }),
  /** The installed driver's own documentation, with its pictures, and its GitHub pages when it
   *  comes from Open C4 Drivers. */
  driverDocs: (device: number) => action<DriverDocs>("driver_docs", { device, images: true }),
  /** What the driver printed since openComposer connected; with `after`, only newer lines. */
  luaOutput: (iddevice: number, after?: number) => action<LuaOutput>("lua_output", { iddevice, after }),
  /** What Director has pushed since openComposer connected (the live event feed), newest last. */
  eventFeed: (after?: number, limit?: number) => action<EventFeed>("event_feed", { after, limit }),
  /** Run Lua in the driver (LUA_COMMANDS). On an Approve Director it waits for its approval card,
   *  even from here; resolves with the outcome when it was declined or expired. The project
   *  isn't re-read afterwards: see `refreshProject`. */
  runLua: (device: number, code: string) =>
    action<{ status: "sent"; reply: string[] } | Outcome>("send_command", { device, command: "LUA_COMMANDS", params: [{ name: "COMMANDS", type: "STRING", value: code }] }),
  /** Re-read the project from Director (Lua runs don't); fires `project-changed`. */
  refreshProject: () => action<{ project: string; items: number }>("refresh_project", {}),
  /** What Composer's own editor for a built-in agent shows (Scheduler, Advanced Lighting…). */
  agentView: (id: number) => action<AgentView>("agent_view", { id }),
  /** The built-in agents openComposer knows, with the item id of each the project has. */
  agentCatalog: (director: string) => action<AgentCatalog>("agent_catalog", { director }),
  /** What a room's navigators show and hide, menu by menu (from the project). */
  roomNavigator: (id: number) => action<RoomNavigator>("room_navigator", { id }),
  /** The room's navigator wallpaper as a data URL, or null when the controller has none for it. */
  roomLiveMenus: (id: number) => action<LiveMenus>("room_live_menus", { id }),
  /** A room's (or one source's) apps, channels, stations and favorites, with artwork keys. */
  sourceContent: (a: { room?: number; device?: number; channels?: boolean }) => action<SourceContent>("list_source_content", a),
  /** A source's or item's artwork as a data URL (`art` null when it has none). */
  sourceArtwork: (a: { art?: string; item?: number }) => action<SourceArtwork>("source_artwork", { ...a, inline: true }),
  /** Play a source, or an app, channel or station in it, as a navigator does (sent at once). */
  playSourceContent: (a: { room: number; source: number; content?: string }) =>
    action<{ status: "sent"; sent: { device: number; command: string }[] }>("play_source_content", a),
  roomWallpaper: (id: number) => action<RoomWallpaper>("room_wallpaper", { id }),
  wallpapers: () => action<Wallpapers>("wallpapers", {}),
  wallpaperImage: (path: string) => action<{ path: string; image: string }>("wallpaper_image", { path }),
  setRoomWallpaper: (room: number, wallpaper: string | null) => action<Outcome>("set_room_wallpaper", { room, wallpaper }),
  projectSettings: () => action<ProjectSettings>("project_settings", {}),
  findPostcode: (postcode: string, country?: string) => action<{ places: PostcodePlace[]; note: string }>("find_postcode", { postcode, country }),
  /** Director's location fields go on one approval card; town, owner and notes save at once. */
  setProjectSettings: (a: Partial<Record<LocationField | "town" | "notes", string>> & { owner?: ProjectOwner }) =>
    action<Outcome & { saved: boolean; kept: ProjectNotes }>("set_project_settings", a),
  lightingDefaults: () => action<LightingDefaultsView>("lighting_defaults", {}),
  setLightingDefaults: (defaults: LightingDefaults) => action<{ saved: boolean; defaults: LightingDefaults }>("set_lighting_defaults", { defaults }),
  /** One approval card bringing the devices (all of them when omitted) to the defaults. */
  applyLightingDefaults: (devices?: number[]) => action<Outcome & { notes?: string[] }>("apply_lighting_defaults", { devices }),
  addWallpaper: (name: string, data: string, room?: number) => action<Outcome>("add_wallpaper", { name, data, room }),
  removeWallpaper: (name: string) => action<Outcome>("remove_wallpaper", { name }),
  /** Copy a room's navigator menus to other rooms (rooms, floors… or the project), as one approval. */
  copyRoomNavigator: (room: number, rooms: number[], lists: string[], order: boolean) =>
    action<CopyOutcome>("copy_room_navigator", { room, rooms, lists, order }),
  /** Have every navigator load its configuration again; approved like a change. */
  refreshNavigators: () => action<Outcome>("refresh_navigators", {}),
  /** The navigators' favorites in order, all rooms or one. */
  favorites: (room?: number) => action<Favorites>("favorites", { room }),
  /** Add experience favorites to every room (empty: all of them); approved like a change. */
  updateFavorites: (experiences: string[]) => action<Outcome>("update_favorites", { experiences }),
  /** Clear every user's favorites and reset rooms to their default icons. Can't be undone. */
  resetFavorites: () => action<Outcome>("reset_favorites", {}),
  /** Clear one user's favorites in every room. Can't be undone. */
  clearUserFavorites: (username: string) => action<Outcome>("clear_user_favorites", { username }),
  /** Controller OS releases the catalogs offer and which devices each would update. */
  osUpdates: (release?: string) => action<OsUpdates>("os_updates", { release }),
  /** Every device the Update Manager agent updates and where an update stands; `ask` false only reads what it pushed since. */
  osUpdateStatus: (ask = true) => action<OsUpdateStatus>("os_update_status", { ask }),
  /** The agent's pre-flight check for a release (untested). */
  osUpdateCheck: (release: string) => action<OsUpdateCheck>("os_update_check", { release }),
  /** Install a release on every device not on it, touch screens included; approved like a change. */
  startOsUpdate: (release: string) => action<StartOsUpdateOutcome>("start_os_update", { release }),
  cancelOsUpdate: () => action<Outcome>("cancel_os_update", {}),
  /** The Custom Buttons agent and what openComposer can read of it. */
  customButtons: () => action<CustomButtons>("custom_buttons", {}),
  /** The remotes bound to a room and the Custom Buttons screens its navigators list. */
  roomRemoteInfo: (room: number) => action<RoomRemoteInfo>("room_remote_info", { room }),
  /** A device's variables right now (power, level, input…). */
  deviceState: (device: number) => action<DeviceState>("device_state", { device }),
  /** Send a command now — the user's own click, so no approval card; refused on read-only Directors. */
  sendCommand: (device: number, command: string, params: CommandParam[] = []) =>
    action<{ status: "sent"; reply: string[] }>("send_command", { device, command, params }),
  /** Run an event's programming now (or only its line `line`), one command after another. Confirm first: it moves devices. */
  runProgramming: (device: number, event: number, line?: number) => action<RunOutcome>("run_programming", { device, event, line }),
  /** Mute one amplifier output for four seconds; the backend unmutes it again. */
  isolateOutput: (device: number, params: CommandParam[]) =>
    action<{ restored: boolean }>("send_command", { device, command: "MUTE_ON", params, mute_seconds: 4 }),

  updateStatus: () => call<UpdateStatus>("update_status"),
  checkForUpdate: () => call<UpdateStatus>("check_for_update"),
  /** Downloads, verifies and installs the update the last check found, then restarts the app;
   *  only ever resolves in the browser fixture. */
  installUpdate: () => call<void>("install_update"),
  setAutoUpdate: (enabled: boolean) => call<void>("set_auto_update", { enabled }),
  setInstallOnQuit: (enabled: boolean) => call<void>("set_install_on_quit", { enabled }),
  /** Snap One service status, cached by the backend for five minutes. */
  serviceStatus: (area?: ServiceArea) => action<ServiceStatus>("service_status", { area }),
  setServiceStatus: (enabled: boolean) => call<void>("set_service_status", { enabled }),
  /** A report as data, to render and print. */
  report: (kind: ReportKind) => action<{ report: Report }>("project_report", { kind, format: "json" }).then((r) => r.report),
  /** Every room against every Watch and Listen source, with why each can't play. */
  mediaGrid: () => action<MediaGrid>("media_grid", { format: "json" }),
  /** Save one of a report's tables as CSV at `path`. */
  saveReportCsv: (kind: ReportKind, table: string, path: string) =>
    action<{ rows: number; path: string }>("project_report", { kind, format: "csv", table, path }),
  /** Save a report as Markdown at `path`. */
  saveReportMarkdown: (kind: ReportKind, path: string) => action<{ path: string }>("project_report", { kind, format: "markdown", path }),
  setReportBranding: (dealer: string, contact: string, logoPath: string | null, clearLogo = false) =>
    call<void>("set_report_branding", { dealer, contact, logoPath, clearLogo }),
  /** The system print dialog for the window (it offers Save as PDF). macOS's webview ignores
   *  `window.print()`, so there it goes through Tauri; the other webviews print it themselves. */
  printWindow: () => (inTauri && /Mac/.test(navigator.userAgent) ? call<void>("print_window") : Promise.resolve(window.print())),
  setDriverAutoUpdate: (enabled: boolean, every_hours?: number) => call<void>("set_driver_auto_update", { enabled, everyHours: every_hours ?? null }),
  /** Stop offering this version at launch; `null` offers every version again. */
  skipUpdate: (version: string | null) => call<void>("skip_update", { version }),
  /** The notes since the version that ran last, once after an update (until dismissed). */
  whatsNew: () => call<WhatsNew | null>("whats_new"),
  dismissWhatsNew: () => call<void>("dismiss_whats_new"),
  /** Keep an appearance (lib/appearance.ts shows it); the app also applies the text size. */
  setAppearance: (appearance: Appearance) => call<void>("set_appearance", { appearance }),
  /** Open an http(s) or mailto link in the default browser rather than in the app's window. */
  openUrl: (url: string) => (inTauri ? call<void>("open_url", { url }) : Promise.resolve(void window.open(url, "_blank", "noopener,noreferrer"))),

  /** The tail of the diagnostic log, to copy and hand back for support. */
  getLogs: () => call<string>("get_logs"),
  /** Open the folder holding the log files in the OS file manager. */
  openLogsDir: () => call<void>("open_logs_dir"),
  /** The Mac's menu bar (app/src/menu.rs); nothing elsewhere. */
  setAppMenu: (menus: unknown) => call<void>("set_app_menu", { menus }),
  /** Diagnostics for a bug report, anonymized. */
  bugReport: (includeLog: boolean) => call<BugReport>("bug_report", { includeLog }),
  /** Save a bug report where the person picks; the path, or null if they cancelled. */
  saveBugReport: (text: string) => call<string | null>("save_bug_report", { text }),
  /** Crashes from earlier runs not yet offered, newest first. */
  crashReports: () => call<CrashRecord[]>("crash_reports"),
  /** Shown once; `never` stops asking at later launches. */
  crashDismiss: (ids: string[], never = false) => call<void>("crash_dismiss", { ids, never }),
  crashAsks: () => call<boolean>("crash_asks"),
  setCrashAsks: (ask: boolean) => call<void>("set_crash_asks", { ask }),
  recordUiCrash: (message: string, stack: string | null, componentStack: string | null) =>
    call<CrashRecord | null>("record_ui_crash", { message, stack, componentStack }),
  exportIdentity: () => call<string | null>("export_identity"),

  /** Tell the backend what the window shows (for the agent's `ui_context`). */
  setUiContext: (context: UiContext) => call<void>("set_ui_context", { context }),

  // Controller takeover (SSH + cert swap). Not part of the agent/MCP surface — a user action.
  /** Whether openComposer has a takeover CA yet, and where it came from. */
  takeoverStatus: () => call<TakeoverStatus>("takeover_status"),
  /** The controller's MAC from the ARP cache (Control4 OUI only), to fill in the takeover form. */
  macForHost: (host: string) => call<string | null>("mac_for_host", { host }),
  /** Adopt a CA folder (found by content), issue a client cert under it, and make it active. */
  adoptGaryCa: (folder: string) => call<{ ca_cn: string; issued_cn: string }>("adopt_gary_ca", { folder }),
  /** Take over a controller. `confirm` is sent true: the UI must confirm before calling. */
  takeOver: (params: TakeoverParams) => call<TakeoverReport>("take_over_controller", { params, confirm: true }),
  /** Undo a takeover on a controller. `confirm` is sent true: the UI must confirm first. */
  revert: (params: RevertParams) => call<TakeoverReport>("revert_takeover", { params, confirm: true }),
  /** What the takeover set up on the active controller, checked over SSH (reads only). */
  takeoverHealth: () => action<TakeoverHealth>("takeover_health", {}),
  /** Propose adding openComposer's CA to the active controller's MQTT broker chain (one approval). */
  trustBroker: () => action<Outcome & { notes?: string[] }>("trust_broker", {}),
};
