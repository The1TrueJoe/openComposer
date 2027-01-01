// Every shape the backend answers with. Mirrors crates/opencomposer-core/src/*.rs, app/src/commands.rs and crates/c4-ops/src/{lib,diff}.rs;
// field names are serde's, so snake_case throughout.

// ---- settings ------------------------------------------------------------------------------

export type AccessMode = "read_only" | "approve" | "auto" | "bypass";
export type Provider = "claude" | "codex";

export interface SavedDirector {
  id: string;
  name: string;
  host: string;
  /** SHA-256 of the controller's TLS certificate, pinned on first connect. */
  fingerprint: string | null;
  mode: AccessMode;
  /** Use the controller's web API (driver files: install, check, full backups). */
  web_api: boolean;
  /** When it isn't `host:443` — a Virtual Director serves it on 127.0.0.1:8443 of its own PC. */
  web_api_addr: string | null;
  web_api_fingerprint: string | null;
  sysman_fingerprint?: string | null;
  /** SOCKS5 proxy every connection to the site goes through, `socks5://host:port`. */
  proxy?: string | null;
  /** The controller's own address, when the host is a forwarded port. */
  address?: string | null;
  /** The controller's MAC, when it can't be looked up from this computer. */
  mac?: string | null;
  /** Devices on the site's network, supplied in the sites file. */
  neighbours?: { address: string; mac: string; name?: string | null }[];
}

export type ThemeMode = "system" | "light" | "dark";

/** Settings > Appearance (crates/opencomposer-core/src/config.rs `Appearance`), applied by lib/appearance.ts. */
export interface Appearance {
  mode: ThemeMode;
  /** `#rrggbb`; null is the built-in blue. */
  accent: string | null;
  density: "comfortable" | "compact";
  text_size: "small" | "default" | "large";
  /** `--conn-<kind>` overrides, `#rrggbb`; a kind not listed keeps its default. */
  connection_colors: Record<string, string>;
}

export interface Config {
  directors: SavedDirector[];
  active_director: string | null;
  mcp: { port: number; lan: boolean; token: string };
  /** Absent from configs written before it existed. */
  appearance?: Appearance;
  agent: { provider: Provider; claude_path: string | null; codex_path: string | null; model: string | null };
  /** `install_on_quit` is absent from configs written before background downloads: on. */
  updates: { auto_check: boolean; skipped?: string | null; install_on_quit?: boolean };
  /** Scheduled driver updates (crates/opencomposer-core/src/driver_updates.rs); off by default. */
  driver_updates?: { auto: boolean; every_hours: number; last_run?: string | null };
  /** The header on reports (absent in configs from before reports). */
  reports?: ReportBranding;
  /** Where Network › Speed test measures the internet (absent before it existed: Cloudflare). */
  speed_test?: SpeedTestConfig;
  /** Snap One service status beside cloud-backed actions; absent in older configs: on. */
  service_status?: boolean;
  /** The first-run setup was finished or skipped; absent in older configs. */
  setup_done?: boolean;
}

// ---- Snap One service status (crates/opencomposer-core/src/service_status.rs) -----------------

export type ServiceArea = "drivers" | "updates" | "remote" | "account";

export interface ServiceComponent { name: string; group: string | null; status: string; status_text: string }

export interface ServiceIncident { name: string; status: string; impact: string; url: string; since: string; until: string | null; components: string[] }

export interface ServiceSummary {
  /** none | minor | major | critical */
  indicator: string;
  description: string;
  updated_at: string;
  url: string;
  /** Only components that aren't operational. */
  components: ServiceComponent[];
  incidents: ServiceIncident[];
  maintenances: ServiceIncident[];
}

/** `available` false: the page couldn't be read, so nothing is shown. */
export interface ServiceStatus {
  enabled: boolean;
  available?: boolean;
  page: string;
  summary?: ServiceSummary;
  /** With an area: one sentence per thing that affects it. */
  notes?: string[];
}

/** crates/opencomposer-core/src/config.rs `SpeedTestConfig`. */
export interface SpeedTestConfig {
  endpoint: SpeedTestEndpoint;
  download_url: string;
  upload_url: string;
}

export type SpeedTestEndpoint = "cloudflare" | "ovh" | "custom";

// ---- reports (crates/opencomposer-core/src/reports) --------------------------------------------------------------

export interface ReportBranding {
  dealer: string;
  contact: string;
  /** A data: URL. */
  logo: string | null;
}

export type ReportKind = "connections" | "programming" | "lighting" | "system" | "homeowner";

export interface ReportFact { label: string; value: string }

// ---- the media grid (crates/opencomposer-core/src/media_grid.rs) ------------------------------------------------

export type MediaMenu = "watch" | "listen";
/** plays; hidden: a path, but the room hides it; no_path: a source in this room that can't play
 *  here; controller_missing: a path, but the controller doesn't offer it; none: no path. */
export type MediaCellStatus = "plays" | "hidden" | "no_path" | "controller_missing" | "none";
export interface MediaCell { source: number; status: MediaCellStatus; reason: string; silent?: boolean }
export interface MediaGridSource { id: number; name: string; room: string | null; driver: string | null; connected: boolean; rooms: number }
export interface MediaGridRoom {
  id: number; name: string; floor: string; hidden: boolean;
  endpoints: { id: number; name: string }[];
  /** "No video end-point", "Nothing reaches …". */
  note: string | null;
  cells: MediaCell[];
}
export interface MediaGridMenu { sources: MediaGridSource[]; rooms: MediaGridRoom[]; counts: { plays: number; hidden: number; gaps: number } }
export interface MediaGrid { project: string; from: "project" | "project and controller"; watch: MediaGridMenu; listen: MediaGridMenu }

export interface ReportTable {
  id: string;
  title: string;
  /** `width`: a share of the table's width, relative to the other columns. */
  columns: { name: string; color?: boolean; width?: number }[];
  rows: string[][];
  /** Rows sharing this column's value are shown under it as a heading. */
  group_by?: number;
  empty: string;
}

export interface ReportScript {
  title: string;
  subtitle?: string;
  lines: { depth: number; text: string; enabled: boolean }[];
}

export type ReportBlock =
  | ({ type: "table" } & ReportTable)
  | ({ type: "script" } & ReportScript)
  | { type: "facts"; facts: ReportFact[] };

/** `room`: one room of the home guide, on a page of its own with "Each room on a new page". */
export interface ReportSection { title: string; intro?: string; blocks: ReportBlock[]; room?: boolean }

export interface Report {
  /** "migration" is the project move's summary (crates/opencomposer-core/src/migration.rs), "handover" the project check; neither is a Reports tab report. */
  kind: ReportKind | "migration" | "doctor" | "handover";
  title: string;
  subject: string;
  generated: string;
  branding: { dealer: string | null; contact: string | null; logo: string | null };
  facts: ReportFact[];
  sections: ReportSection[];
  notes: string[];
}

// ---- self-update (app/src/updates.rs) -------------------------------------------------------

/** Dev builds (`X.Y.Z+<build>`) follow the rolling dev release; tagged builds the latest release. */
export type UpdateChannel = "dev" | "stable";

export interface UpdateStatus {
  current: string;
  channel: UpdateChannel;
  /** False for development builds, which update by rebuilding. */
  supported: boolean;
  checking: boolean;
  installing: boolean;
  available: { version: string; notes: string | null; date: string | null } | null;
  checked_at: string | null;
  /** The last check's or click's error; a background download's is in `download`. */
  error: string | null;
  /** The download of `available`, once one started (absent from older backends). */
  download?: UpdateDownload | null;
}

/** An update's download (app/src/updates.rs `Download`). */
export type UpdateDownload =
  | { state: "downloading"; version: string; downloaded: number; total: number | null }
  | { state: "ready"; version: string }
  | { state: "failed"; version: string; error: string };

// ---- cameras (crates/opencomposer-core/src/cameras.rs) ---------------------------------------------------------------

/** A camera's settings as Composer's Camera Properties shows them, and what its driver offers. */
export interface CameraInfo {
  proxy: number;
  device: number;
  settings: {
    address: string;
    http_port: number | null;
    https_port: number | null;
    rtsp_port: number | null;
    use_https: boolean;
    publicly_accessible: boolean;
    /** Seconds. */
    snapshot_refresh_rate: number | null;
    authentication_required: boolean;
    /** e.g. BASIC. */
    authentication_type: string;
    username: string;
    /** The password itself never leaves the backend. */
    has_password: boolean;
    /** e.g. 16x9. */
    aspect_ratio: string;
    aspect_ratios: string[];
    dynamic_snapshot_urls: boolean;
    dynamic_stream_urls: boolean;
  };
  capabilities: {
    /** Has an H.264 stream. */
    video: boolean;
    /** The driver's `modes`, e.g. ["SNAPSHOT", "MJPEG"]. */
    modes: string[];
    address_readonly: boolean;
    http_port_readonly: boolean;
    show_test_url: boolean;
    pan: boolean;
    tilt: boolean;
    zoom: boolean;
    home: boolean;
    presets: number;
    /** The driver's published defaults, for Load Defaults (`password` is its factory default). */
    defaults: { http_port: number | null; rtsp_port: number | null; authentication_required: boolean; authentication_type: string; username: string; password: string };
  };
}

export type CameraStream = "snapshot" | "mjpeg" | "video";

/** A setting on Composer's Camera Properties page (crates/c4-ops/src/camera.rs). */
export type CameraSetting =
  | "address" | "http_port" | "https_port" | "rtsp_port" | "snapshot_refresh_rate"
  | "publicly_accessible" | "use_https" | "authentication_required" | "authentication_type"
  | "username" | "password" | "aspect_ratio";

/** One change for `set_camera`: flags are "True"/"False", the type BASIC or DIGEST. */
export interface CameraChange {
  setting: CameraSetting;
  value: string;
}

/** A stream's URL: `url` is the real one (copy, open); `shown` has the login masked. */
export interface CameraUrl {
  stream: CameraStream;
  width: number;
  height: number;
  fps: number | null;
  url: string;
  shown: string;
}

/** Where a camera's login comes from (crates/opencomposer-core/src/camera_live.rs). */
export type CameraLoginSource = "typed" | "saved" | "driver" | "none";

/** One camera on the Cameras page: its proxy's settings, or the error reading them. */
export type CameraEntry = (CameraInfo | { proxy: number; device: number; error: string; settings?: undefined; capabilities?: undefined }) & {
  name: string;
  room: string | null;
  /** The device's driver file. */
  driver: string | null;
  login: CameraLoginSource;
  saved_login: boolean;
};

/** A live view: the path on openComposer's local server, behind a token. */
export interface CameraLive {
  token: string;
  /** `cam/<token>/<stream>`, or a data URL in the fixture build. */
  path: string;
  /** openComposer's local server (the MCP port), for the app's window. */
  port: number;
  stream: CameraStream;
  width: number;
  height: number;
  fps: number | null;
  /** The URL with the login masked. */
  shown: string;
  login: CameraLoginSource;
}

export type CameraBlame = "driver" | "address" | "login" | "camera";

/** The camera check: each step from the driver to the video, and whose fault the first failure is. */
export interface CameraCheck {
  ok: boolean;
  blame: CameraBlame | null;
  summary: string;
  /** Which login was used, in words. */
  login: string;
  steps: { id: "driver" | "address" | "snapshot" | "mjpeg" | "video"; label: string; state: "ok" | "fail" | "warn" | "skip"; detail: string; blame?: CameraBlame; codec?: string }[];
}

export interface CameraSnapshot {
  /** A data URL. */
  image: string;
  width: number;
  height: number;
  bytes: number;
  shown: string;
}

/** One release's section of CHANGELOG.md; `version` is "Unreleased" for main since the last one. */
export interface ReleaseNotes {
  version: string;
  date: string | null;
  /** Markdown. */
  notes: string;
}

/** Shown once after an update: the versions moved between and the notes in between, newest first. */
export interface WhatsNew {
  from: string;
  to: string;
  releases: ReleaseNotes[];
}

/** A client certificate found where Composer Pro keeps one (crates/opencomposer-core/src/certs.rs `FoundCert`). */
export interface FoundCert {
  path: string;
  label: string;
  source: string;
}

export interface IdentityStatus {
  loaded: boolean;
  /** False while the stored certificate is being unlocked (macOS may be asking for keychain access). */
  unlocked: boolean;
  label: string | null;
  fingerprint: string | null;
  error: string | null;
}

export interface McpStatus {
  listening: boolean;
  url: string;
  lan: boolean;
  error: string | null;
  /** The port actually bound: the configured one, or a loopback fallback when it was taken. */
  port: number;
}

/** An MCP client asking to sign in through the browser (crates/opencomposer-mcp/src/oauth.rs); the person
 *  approves it here. */
export interface AuthRequest {
  id: string;
  client_name: string;
  redirect_uri: string;
  /** Where the request came from, as the browser reached openComposer. */
  host: string;
}

/** An MCP client signed in that way: revocable. */
export interface McpGrant {
  id: string;
  client_name: string;
  created: string;
  last_used: string | null;
}

/** A driver's own web page (driver.xml `<tabs>`), served by openComposer on 127.0.0.1. */
export interface DriverTab {
  name: string;
  url: string;
}

/** A driver from Open C4 Drivers: where its code, issues and releases are. */
export interface RegistryLinks {
  id: string;
  name: string;
  owner: string;
  tag: string;
  repo_url: string | null;
  issues_url: string | null;
  releases_url: string | null;
}

/** An installed driver's own documentation (`driver_docs`). HTML and Markdown are as the driver
 *  wrote them: sanitise before showing. */
export interface DriverDocs {
  device: number;
  name: string;
  driver: string;
  documentation: {
    path: string;
    /** A PDF has no `content`: it comes in `pdf`. */
    format: "html" | "markdown" | "text" | "pdf";
    from_rtf: boolean;
    content: string;
    /** Pictures by their path in the package, as data URLs. */
    images?: Record<string, string>;
    /** A PDF page, base64. */
    pdf?: string;
  } | null;
  registry?: RegistryLinks;
  hint?: string;
}

export interface LuaLine {
  seq: number;
  /** Director's timestamp (seconds since 1970), 0 when it gave none. */
  time: number;
  text: string;
  new: boolean;
}

export interface LuaOutput {
  iddevice: number;
  last_seq: number;
  lines: LuaLine[];
  hint?: string;
}

/** One thing Director pushed (crates/opencomposer-core/src/event_feed.rs). */
export type FeedType = "variable" | "output" | "data" | "network" | "other";
/** What the feed's filters see: a tapped line is a fired event. */
export type FeedKind = FeedType | "event";
export interface FeedLink {
  device: number;
  event: number;
  name: string;
  lines: number;
}
export interface FeedEntry {
  seq: number;
  at: string;
  type: FeedType;
  device?: number | null;
  /** variable */
  variable?: number;
  value?: string;
  /** output: what the driver printed */
  text?: string;
  /** data */
  command?: string;
  params?: Record<string, string>;
  /** network */
  binding?: number;
  status?: string;
  /** other */
  name?: string;
  device_name?: string;
  room?: number;
  room_name?: string;
  variable_name?: string;
  /** A driver's event, printed by the event tap (driver_event_tap): this entry is that event. */
  fired?: { name: string; device?: number; event?: number };
  /** One line saying what happened. */
  summary: string;
  programming?: FeedLink[];
}
export interface EventFeed {
  director: string;
  last_seq: number;
  kept: number;
  note: string;
  events: FeedEntry[];
}

export interface AppStatus {
  version: string;
  config: Config;
  identity: IdentityStatus;
  mcp: McpStatus;
  /** Ids of Directors with a live session. */
  connected: string[];
  /** This executable, for MCP clients that speak stdio (see `--mcp-stdio`). */
  stdio_command: string;
}

// ---- Directors -----------------------------------------------------------------------------

export interface DirectorInfo {
  host: string;
  name: string;
  uuid: string;
  device_id: number;
  version: string;
  verified_version: boolean;
  server_fingerprint: string;
}

/** The `director` event and the result of `connect_director` (which has `mode` too). */
export interface DirectorEvent {
  id: string;
  connected: boolean;
  info?: DirectorInfo;
}

export interface Announcement {
  kind: string;
  address: string;
  host: string;
  device_type: string;
  primary_proxy: string;
  proxies: string[];
  manufacturer: string;
  model: string;
  driver: string;
  config_url: string;
  max_age: number | null;
  headers: Record<string, string>;
  /** Controllers only: the Director's state from the controller itself ("connected" on
   *  the primary, "disabled" on secondaries); null if it didn't say. */
  director?: string | null;
}

/** A Composer Pro remote-support session detected on this computer (crates/opencomposer-core/src/actions.rs
 *  detect_sidecar / crates/c4-director/src/sidecar.rs). */
export interface SidecarSession {
  /** The virtual adapter's own IPv4 address (10.123.x.y). */
  adapter_ip: string;
  /** The interface it was found on. */
  interface: string;
  /** Address to add as a Director: `<adapter_ip>:5021`. */
  director_addr: string;
  /** Where the controller's web API is on the same relay. */
  web_api_addr: string;
  /** A Director answered on 5021 (a plain TCP probe). */
  reachable: boolean;
}

export interface SidecarDetection {
  detected: boolean;
  any_reachable: boolean;
  sessions: SidecarSession[];
  note: string;
}

// ---- project views (crates/opencomposer-core/src/views.rs) --------------------------------------------------------

export type KindLabel = "project" | "site" | "building" | "floor" | "room" | "device" | "proxy" | "agent" | "item";

export interface TreeNode {
  id: number;
  /** For a device with one proxy, the proxy's name — the one the dealer gave it. */
  name: string;
  kind: KindLabel;
  driver: string | null;
  /** That proxy (folded into the device in the tree); renaming the device renames it. */
  proxy?: number | null;
  children: TreeNode[];
}

export interface Overview {
  project: string;
  counts: {
    rooms: number; devices: number; agents: number; connections: number;
    network_bindings: number; events_with_programming: number;
  };
  rooms: { id: number; name: string; location: string; devices: { id: number; name: string; driver: string | null }[] }[];
  agents: { id: number; name: string; driver: string | null }[];
}

export interface ShortItem {
  id: number;
  name: string;
  kind?: KindLabel;
  driver?: string | null;
}

export interface Peer {
  device: ShortItem;
  binding: number;
  connection: string | null;
  classes: string[];
}

export interface ConnectionDef {
  id: number;
  name: string;
  role: "input" | "output";
  /** Director's connection type: 1 control, 2 proxy, 4 network, 5 video, 6 audio, 7 room. */
  type?: number;
  classes: string[];
  connected_to: Peer[];
}

export interface PropertyView {
  name: string;
  value: string;
  type?: string;
  readonly?: boolean;
  options?: string[];
  min?: string | null;
  max?: string | null;
}

export interface NetworkBinding {
  device: number;
  binding: number;
  /** 1 = IP/SDDP, 3 = Zigbee. */
  address_type: number;
  address: string;
  uuid: string;
  search_type: string;
  status: string;
}

export interface Variable {
  device: number;
  id: number;
  name: string;
  var_type: number;
  readonly: boolean;
  hidden: boolean;
  description: string;
  value: string;
}

export interface CodeLineView {
  depth: number;
  text: string;
  enabled: boolean;
  id: number;
  /** The device the line sends to or tests (crates/opencomposer-core/src/views.rs `code_lines`); 0 for lines that
   *  aren't about a device. */
  target?: number;
  /** Director's code item type: 1 command, 2 If, 3 While, 4 Else, 5 comment, 6 AND/OR. */
  kind?: number;
  /** What the line is (crates/c4-ops/src/program.rs `role`). */
  role?: LineRole;
  /** The line's template as stored (NAME for the target), its command and parameters — what
   *  `add_code` needs to put the same line somewhere else. */
  display?: string;
  command?: string | null;
  params?: { name: string; type: string; value: string }[];
  /** What an If/While tests, read back so it can be edited. */
  condition?: Condition | null;
  /** A Delay's length or a comment's text, read back so it can be edited. */
  control?: Control | null;
  /** An If's AND/OR parts, in order: an AND or OR, then a test, and so on. `text` has them all. */
  parts?: CodePart[];
  /** An If's own test without its parts (set only when it has some). */
  head?: string | null;
}

/** "and" / "or": how an AND/OR part joins its test on (crates/c4-ops/src/program.rs `Joiner`). */
export type Joiner = "and" | "or";

/** One AND/OR part of an If's test (crates/opencomposer-core/src/views.rs `code_lines`). Not a line: it goes with its If. */
export interface CodePart {
  id: number;
  /** 6 for an AND or OR, 2 for a test. */
  kind: number;
  text: string;
  target: number;
  /** Set on an AND or OR. */
  operator?: Joiner | null;
  /** Set on a test, read back so it can be edited. */
  condition?: Condition | null;
}

export type LineRole = "command" | "if" | "while" | "else" | "comment" | "delay" | "stop" | "break" | "variable" | "operator";

export type Logic = "equal" | "not_equal" | "less_than" | "less_than_or_equal" | "greater_than" | "greater_than_or_equal";

/** What an If or While can test on a device (crates/opencomposer-core/src/views.rs `conditionals`). */
export interface ConditionalView {
  id: number | null;
  name: string;
  /** SIMPLE, BOOL, NUMBER, STRING, LIST, ROOM, DEVICE; empty for Control4's built-in proxies. */
  type: string;
  /** The line template: NAME for the device, LOGIC for the comparison. */
  description: string;
  statement: string;
  /** The comparisons it takes; empty when it takes none. */
  logic: Logic[];
  params: ParamDef[];
  /** Why openComposer can't add it, when it can't. */
  unsupported: string | null;
}

/** `get_variables` (crates/opencomposer-core/src/views.rs `variables`). */
export interface VariableRow {
  device: number;
  id: number;
  name: string;
  owner: string;
  type: number;
  type_name: string;
  readonly: boolean;
  hidden: boolean;
  value: string;
  /** Whether openComposer can write lines for its type (String, Number, Float, Boolean). */
  programmable: boolean;
}

export interface VarRef { device: number; id: number }

/** What an If or While tests (crates/c4-ops/src/program.rs `Condition`). */
export type Condition =
  | { type: "device"; target: number; name: string; logic?: Logic | null; params?: CommandParam[] }
  | { type: "variable"; variable: VarRef; logic: Logic; value?: string | null; other?: VarRef | null };

export type Control = { type: "delay"; ms: number } | { type: "stop" } | { type: "break" } | { type: "comment"; text: string };

export type VarAction =
  | { type: "set"; value: string } | { type: "copy"; from: VarRef } | { type: "toggle" }
  | { type: "add" | "subtract" | "multiply" | "divide"; value: string } | { type: "random"; min: string; max: string };

export type LightLedColors = Record<"top_on" | "top_off" | "bottom_on" | "bottom_off", string>;
export type LightLedChanges = Partial<LightLedColors> & { attached?: boolean };

export interface RoutineField {
  id: string;
  label: string;
  kind: "list" | "number" | "time" | "textfield";
  value: string;
  incomplete: boolean;
  choices: { value: string; text: string }[];
  min: number;
  max: number;
  step: number;
}

export interface ItemDetail {
  routine?: RoutineField[] | null;
  light_leds?: (LightLedColors & { device: number }) | null;
  id: number;
  name: string;
  kind: KindLabel;
  path: string;
  room: string | null;
  driver: string | null;
  device: {
    manufacturer: string; model: string; driver_name: string; version: string;
    control_method: string; search_type: string; proxies: string[];
    /** `<capabilities>` as declared, e.g. `supports_color: "True"`. */
    capabilities?: Record<string, string> | null;
  } | null;
  /** The device's only proxy, which holds its name; null otherwise. */
  proxy?: number | null;
  /** The driver's own name for the device, when `name` is its proxy's. */
  driver_title?: string | null;
  properties: PropertyView[];
  actions: { name: string; command: string }[] | null;
  connections: ConnectionDef[];
  network: NetworkBinding[];
  /** The driver's network connections (type 4, ids 6000-6999): what identify binds. */
  network_connections: { id: number; name: string; classes: string[] }[];
  variables: Variable[];
  events: { id: number; /** The proxy, for a device shown with its sole proxy's events. */ device?: number; name: string; programming: CodeLineView[] }[];
  /** What the driver says it can be sent (Composer's device-specific commands); null when the
   *  item has no driver definition. */
  commands: CommandDef[] | null;
  /** What an If or While can test on it; null when the item has no driver definition. */
  conditionals?: ConditionalView[] | null;
  /** Set for a tuner: the item whose channel list Media › Channels edits (it or its sole proxy). */
  channels?: { device: number; search_type: string; kind: ChannelKind } | null;
  children: { id: number; name: string; kind: KindLabel; driver: string | null; connections: ConnectionDef[] }[];
}

/** A command's parameter, declared like a property (crates/c4-project/src/catalog.rs `PropertyDef`). */
export interface ParamDef {
  name: string;
  prop_type: string;
  default: string | null;
  readonly: boolean;
  /** LIST options. */
  items: string[];
  /** What to call each of `items`, when those are ids (a timer's). */
  labels?: string[];
  minimum: string | null;
  maximum: string | null;
}

export interface CommandDef {
  name: string;
  /** Composer's line template; `NAME` stands for the device. */
  description: string;
  params: ParamDef[];
}

/** One parameter of a command being sent (crates/c4-ops/src/lib.rs `CodeParam`). */
export interface CommandParam {
  name: string;
  /** STRING, INTEGER, … as the driver declares it; STRING when left out. */
  type?: string;
  value: string;
}

/** `device_state`: `variables` is GetVariablesByDevice as JSON (attributes prefixed with `@`,
 *  the value as `#text`), read through `lib/control.ts`. */
export interface DeviceState {
  device: number;
  variables: unknown;
}

export interface ConnectionRow {
  device: { id: number; name: string; room: string | null };
  connection: ConnectionDef;
}

export interface ProgrammingEvent {
  device: ShortItem;
  event: number;
  event_name: string | null;
  lines: CodeLineView[];
}

export interface NetworkView {
  diagnostics?: { device: number; binding: number; previous: string; detected: string | null; issue: string; repair: Op | null }[];
  identified: {
    device: { id: number; name: string; path: string };
    address_type: number; address: string; uuid: string; search_type: string; status: string;
  }[];
  discovered: PhysicalDevice[];
  discovered_not_in_project: PhysicalDevice[];
  /** Devices Composer's diagnostics pages leave out (its CP-DiagnosticsIgnoredDevices list). */
  diagnostics_ignored?: number[];
}

/** A change to the Z-Wave mesh (crates/c4-zwave `ZwaveAction`). */
export type ZwaveAction =
  | { zwave: "add_to_mesh"; operation: "enter" | "abort" }
  | { zwave: "remove_from_mesh"; operation: "enter" | "abort" }
  | { zwave: "add_dsk"; pin: string; remainder: string }
  | { zwave: "remove_failed"; node: string }
  | { zwave: "neighbor_update"; node: string }
  | { zwave: "manage_nvm"; operation: "save" | "restore" }
  | { zwave: "authorize_nvm"; restore: boolean };

/** `zwave`: the Z-Wave agent's view. */
export interface ZwaveView {
  agent: number | null;
  controllers: {
    device: number; name: string; status: string; detail: string; enabled: boolean;
    home_id: string | null; roles: string[]; nodes: number; s2: boolean;
  }[];
  error?: string | null;
  can_change_mesh?: boolean;
  why_not?: string | null;
  nodes: { device: number; name: string; room: string | null; binding: number; node: string; label: string | null; status: string }[];
  waiting_for?: { kind: "s2_pin"; node: string; remainder: string; timeout: string } | { kind: "restore_network" } | null;
  recent?: { command: string; result: string; operation: string; actor: string; node?: string | null; says?: string | null }[];
  note: string;
}

export interface PhysicalDevice {
  uuid: string;
  address: string;
  address_type: number;
  device_type: string;
}

export type ZigbeeQuery = "server" | "mesh" | "nodes" | "zaps";

/** Every Zigbee mesh in the project, decoded (crates/opencomposer-core/src/zigbee_status.rs). */
export interface ZigbeeOverview {
  meshes: ZigbeeMesh[];
  summary: { meshes: number; nodes: number; identified: number; online: number; healthy: number; warning: number; critical: number };
  /** Project devices with a Zigbee address no mesh reports. */
  not_on_any_mesh: { device: ZigbeeDeviceRef; address: string; product: string }[];
  warnings: string[];
}

export interface ZigbeeDeviceRef { id: number; name: string; room: string | null; binding: number | null }

/** One controller's Zigbee server and mesh. `server` is the device id Zigbee calls take. */
export interface ZigbeeMesh {
  server: number;
  name: string;
  room: string | null;
  server_state: string | null;
  zap_state: string | null;
  zap_enabled: boolean | null;
  zap_coordinator: boolean | null;
  version: string | null;
  started: number | null;
  status: number | null;
  status_text: string | null;
  channel: number | null;
  pan_id: string | null;
  extended_pan_id: string | null;
  zaps: ZigbeeZap[];
  nodes: ZigbeeNode[];
  errors: string[];
}

export interface ZigbeeZap {
  eui: string;
  address: string;
  channel: number | null;
  pan_id: string | null;
  extended_pan_id: string | null;
  coordinator: boolean;
  configure_as_coordinator: boolean;
  status: number | null;
  status_text: string | null;
  short_address: string | null;
  tx_power: number | null;
  stack_version: number | null;
  protocol_version: number | null;
  stack_id: number | null;
  started: number | null;
  no_buffer_count: number | null;
  rollover_count: number | null;
  device: ZigbeeDeviceRef | null;
}

export type ZigbeeHealth = "healthy" | "warning" | "critical";

export interface ZigbeeNode {
  eui: string;
  short_address: string | null;
  product: string;
  firmware: string | null;
  online: boolean;
  device_type: string | null;
  label: string | null;
  channel: number | null;
  rssi: number | null;
  rx_lqi: number | null;
  battery: number | null;
  signal_strength: number | null;
  awake: boolean | null;
  max_hops: number | null;
  zap: string | null;
  last_contact: number | null;
  boot_count: number | null;
  reboots: number | null;
  counters_since: string | null;
  ap_poll_interval: number | null;
  parent_poll_interval: number | null;
  accepted_packet_failures: number | null;
  accepted_packet_successes: number | null;
  packet_delivery_failures: number | null;
  packet_delivery_successes: number | null;
  inbound_unicast: number | null;
  inbound_multicast: number | null;
  outbound_packets: number | null;
  source_route_failures: number | null;
  many_to_one_route_failures: number | null;
  pending_queue: number | null;
  inflight_queue: number | null;
  updating: boolean;
  update_percentage: number | null;
  update_failed: boolean;
  accepted_failures_per_hour: number | null;
  route_failures_per_hour: number | null;
  reboots_per_day: number | null;
  recent_reboots_per_day: number | null;
  health: ZigbeeHealth;
  health_reasons: string[];
  device: ZigbeeDeviceRef | null;
}

/** A Zigbee mesh management action (crates/c4-zigbee/src/control.rs). */
/** Radio stations (`audio`) or TV channels (`video`) in Director's media database. */
export type ChannelKind = "audio" | "video";

/** One channel of a tuner (crates/c4-media `Channel`). */
export interface Channel {
  id: number;
  device: number;
  kind: ChannelKind;
  name: string;
  /** The channel or station number as text: 101.1, 1080, 7.1. */
  channel: string;
  genre: string;
  description: string;
  audio_only: boolean;
  /** Where its logo is (the media record's img), when it has one. */
  image?: string;
}

export interface ChannelSpec {
  name: string;
  channel: string;
  genre?: string;
  description?: string;
}

export type ChannelChange =
  | { action: "add"; kind: ChannelKind; channel: ChannelSpec; id?: number }
  | { action: "modify"; id: number; kind: ChannelKind; channel: ChannelSpec; before?: ChannelSpec }
  | { action: "remove"; id: number; kind: ChannelKind; before?: ChannelSpec };

/** `media_channels`: a tuner's list. */
export interface MediaChannels {
  device: number;
  name: string;
  search_type: string;
  default_kind: ChannelKind;
  channels: Channel[];
  /** The project's other tuners, to copy a list from (older backends don't say). */
  others?: { device: number; name: string; room: string | null; search_type: string; kind: ChannelKind }[];
}

/** The controller's digital-media scan settings (crates/c4-media `scan::ScanSchedule`). */
export interface ScanSchedule {
  mode: "never" | "every_n_days" | "weekdays";
  frequency: number;
  days_of_week: number;
  time_of_day: number;
  devices: number[];
  audio_extensions: string[];
  video_extensions: string[];
  server_lookup: boolean;
  image_from_lookup: boolean;
  sync_from_tags: boolean;
  remove_stale: boolean;
  playlists: boolean;
  itunes: boolean;
  mqa?: boolean;
}

export type ScanAction =
  | { scan: "set_schedule"; schedule: ScanSchedule }
  | { scan: "scan_now"; schedule: ScanSchedule }
  | { scan: "stop" };

/** A device whose logs the controller can fetch (`log_sources`). */
export interface LogSource {
  device: number;
  name: string;
  room: string | null;
  address: string;
  uuid: string;
  online: boolean;
  /** The controller openComposer is connected to. */
  controller: boolean;
}

export type ZigbeeAction =
  | { zigbee: "permit_join"; seconds: number }
  | { zigbee: "remove_node"; address: string }
  | { zigbee: "identify_access_point"; address: string }
  | { zigbee: "enable_zap"; coordinator: boolean; idowner?: number }
  | { zigbee: "disable_zap" };

/** Which database a search result came from: Control4's or the Open C4 Drivers registry. */
export type DriverSource = "control4" | "openc4drivers";

export interface DriverDoc {
  /** Set on `search_drivers` results. */
  source?: DriverSource;
  /** What `add_driver`/`install_driver` take as `from` to install it: `online` or `registry:<id>`. */
  install_from?: string;
  /** A registry driver's GitHub repository. */
  repo_url?: string;
  filename: string;
  name: string;
  manufacturer: string;
  model: string;
  version: number | null;
  creator: string;
  control_method: string;
  certified: boolean;
  primary_proxy: string;
  proxies: string[];
  search_types: string[];
  connection_names: string[];
  connection_classes: string[];
  date_modified: string;
  md5: string;
  /** The database's categories (Audio/Video, Lights…). */
  categories?: string[];
  /** The oldest controller OS it runs on, e.g. 2.9.0; "" if unsaid. */
  min_os?: string;
}

export interface BackupInfo {
  file: string;
  path: string;
  project: string;
  created: string;
  source: string;
  director: string;
  size: number;
  drivers: number;
  /** What it holds beyond the project and drivers. */
  extras: BackupExtras;
}

export interface BackupExtras {
  media_database: boolean;
  identity_database: boolean;
  images: number;
  announcements: number;
  wallpapers: number;
}

/** What `backup_project` answers: the new file, and which driver files couldn't be included. */
export interface BackupResult extends BackupInfo {
  drivers_missing: string[];
  /** Why driver files were left out altogether (e.g. the web API is off), if they were. */
  note: string | null;
  /** What of the databases, images and wallpapers was left out, and why. */
  extras_notes: string[];
}

// ---- driver updates (crates/opencomposer-core/src/actions.rs check_driver_updates / update_drivers) ----------------

export interface DriverUpdate {
  filename: string;
  name: string;
  current: number | null;
  latest: number;
  source: DriverSource;
  /** Pass as `from` to `update_drivers`. */
  from: string;
  release: string | null;
  notes_url: string | null;
  devices: number[];
  /** A .c4z: its devices move to the new version in place. */
  in_place: boolean;
  /** The oldest controller OS the new version runs on, when its source says. */
  min_os?: string | null;
}

export interface DriverUpdateCheck {
  updates: DriverUpdate[];
  up_to_date: string[];
  /** Drivers neither source lists. */
  unknown: number;
  /** File names more than one registry driver uses, so not checked there. */
  ambiguous: string[];
  checked: number;
  sources: Record<DriverSource, { ok?: boolean; error?: string }>;
}

/** Something about one driver in a batch update to look at before approving. */
export interface BatchFlag {
  kind: "restart" | "newer_os" | "forced" | "unknown_version";
  message: string;
  /** Could leave devices not working; the preview leaves these unticked. */
  risky: boolean;
}

/** One driver in a batch update, as `update_drivers` lists it (with `preview`, before anything changes). */
export interface BatchRow {
  filename: string;
  name: string;
  current: number | null;
  new_version: string;
  from: string;
  /** Where the file came from, in words. */
  source: string;
  devices: { id: number; name: string; room: string | null }[];
  restart: boolean;
  flags: BatchFlag[];
}

/** Per driver, what went and what didn't after a batch update. */
export interface BatchReportRow {
  filename: string;
  name?: string;
  from_version?: number | null;
  to_version?: string;
  status: "updated" | "waiting" | "failed" | "not_sent" | "skipped";
  message: string;
  devices?: number;
  devices_updated?: number;
  skipped_because?: string;
}

export interface UpdateDriversPreview {
  status: "preview" | "nothing_to_update";
  message: string;
  controller_os?: string;
  drivers: BatchRow[];
  restart?: boolean;
  risky?: number;
  skipped: { filename: string; status: string; message: string }[];
}

export type UpdateDriversOutcome = Omit<Partial<Outcome>, "status" | "message"> & {
  status: Outcome["status"] | "nothing_to_update";
  message: string;
  skipped: { filename: string; status: string; message: string }[];
  drivers?: BatchRow[];
  report?: BatchReportRow[];
  note?: string;
};

// ---- the driver library's online sources (crates/opencomposer-core/src/driver_library.rs) ----

/** A browse result: a Control4 database entry or a registry listing, with what the library has. */
export interface BrowsedDriver {
  source: DriverSource;
  filename: string;
  name: string;
  manufacturer?: string | null;
  model?: string | null;
  /** Control4's version (registry listings don't carry one). */
  version?: number | null;
  md5?: string;
  /** Registry id. */
  id?: string;
  tag?: string;
  categories?: string[];
  install_from: string;
  in_library: boolean;
  library_version: number | null;
  /** The library's copy is at the listed version or newer. */
  current: boolean;
}

export interface FacetRow { name: string; control4: number; openc4drivers: number }

export interface BrowseFilter { text?: string; manufacturer?: string; category?: string; model?: string; source?: DriverSource | "all" }

export interface BrowseResult {
  total: number;
  page: number;
  rows: number;
  max_per_run: number;
  sources: Partial<Record<DriverSource, { total?: number; shown?: number; error?: string }>>;
  drivers: BrowsedDriver[];
  facets?: { manufacturers: FacetRow[]; categories: FacetRow[] };
}

export interface DownloadItem {
  source: DriverSource;
  filename: string;
  name: string;
  id: string;
  version: number | null;
  state: "pending" | "done" | "skipped" | "failed";
  message: string | null;
}

export interface DownloadJob {
  id: string;
  label: string;
  started: string;
  finished: string | null;
  running: boolean;
  cancelled: boolean;
  /** Cut short (the app quit, say): Resume carries on. */
  interrupted: boolean;
  counts: { total: number; pending: number; done: number; skipped: number; failed: number };
  failed: DownloadItem[];
  items?: DownloadItem[];
}

/** A controller snapshot (its logs) saved by `download_logs`. */
export interface LogsResult {
  path: string;
  /** The file name the controller gave it. */
  name: string;
  kb: number;
  /** Files in the zip. */
  files: number;
  /** The device whose logs these are, when not the controller's own. */
  device?: string | null;
}

/** One driver file installed on the controller, as its web API lists it (`controller_drivers`).
 *  The shape is the controller's own (camelCase), so every field but the file name is optional. */
export interface ControllerDriver {
  filename: string;
  name?: string;
  manufacturer?: string;
  model?: string;
  version?: string | number | null;
  searchTypes?: string[];
  /** Proxy names; some firmware lists objects with a `name` instead of strings. */
  proxies?: unknown[];
  primaryProxy?: string;
  isAgent?: boolean;
  isProxy?: boolean;
  isCombo?: boolean;
  md5sum?: string;
  created?: string;
  modified?: string;
  certified?: boolean;
  category?: string;
}

/** A driver file read from disk (crates/c4-drivers/src/lib.rs `LocalDriver`). */
export interface LocalDriver {
  filename: string;
  is_agent?: boolean;
  has_agent_proxy?: boolean;
  name: string;
  manufacturer: string;
  model: string;
  version: number | null;
  creator: string;
  control_method: string;
  search_types: string[];
  proxies: string[];
  /** Network connection ids (type 4): what identifying the device binds. */
  network_bindings: number[];
  size: number;
}

/** A file in openComposer's driver library (crates/opencomposer-core/src/library.rs). */
export interface LibraryDriver extends LocalDriver {
  path: string;
  /** `library`: openComposer's own folder; `composer`: Composer Pro's folders on this PC. */
  source: "library" | "composer";
}

/** `add_driver`: install the file if needed, add the device, optionally identify it — one approval. */
export interface AddDriverArgs {
  room: number;
  filename: string;
  name?: string;
  identify?: {
    /** A discovered physical device's `uuid`, or SDDP's `<Type>-<Host>`. */
    address: string;
    /** The SDDP type, e.g. `Denon:AVR-X2100W`. */
    search_type: string;
    address_type?: number;
    binding?: number;
  };
  /** Where to install the file from if the controller lacks it, e.g. `registry:<id>`. */
  from?: string;
  reason?: string;
}

// ---- semantic diff (crates/c4-ops/src/diff.rs) ---------------------------------------------------

/** `ItemKind` serialized by serde: a word, or `{ other: code }` for kinds we don't name. */
export type ItemKind = Exclude<KindLabel, "item"> | { other: number };

export interface ItemRef {
  id: number;
  name: string;
  item_kind: ItemKind;
  /** Where it lives, top-down, e.g. ["House", "Main", "Living"]. */
  location: string[];
}

export interface Endpoint {
  device: ItemRef;
  binding: number;
  connection: string | null;
}

export interface DiffConnection {
  consumer: Endpoint;
  provider: Endpoint;
  classes: string[];
}

export interface CodeLine {
  op: "same" | "added" | "removed";
  depth: number;
  text: string;
  enabled: boolean;
}

export type Change =
  | { kind: "item_added"; item: ItemRef; driver: string | null; descendants: number }
  | { kind: "item_removed"; item: ItemRef; driver: string | null; descendants: number }
  | { kind: "item_renamed"; item: ItemRef; from: string; to: string }
  | { kind: "item_moved"; item: ItemRef; from: string[]; to: string[] }
  | { kind: "driver_changed"; item: ItemRef; from: string | null; to: string | null }
  | { kind: "property_changed"; item: ItemRef; property: string; from: string | null; to: string | null }
  | { kind: "connection_added"; connection: DiffConnection }
  | { kind: "connection_removed"; connection: DiffConnection; cascade: boolean }
  | { kind: "network_added"; item: ItemRef; binding: number; address_type: number; address: string; uuid: string; search_type: string }
  | { kind: "network_removed"; item: ItemRef; binding: number; address_type: number; address: string; uuid: string; search_type: string; cascade: boolean }
  | { kind: "network_changed"; item: ItemRef; binding: number; field: string; from: string; to: string }
  | { kind: "variable_added"; owner: ItemRef; id: number; name: string; value: string }
  | { kind: "variable_removed"; owner: ItemRef; id: number; name: string; value: string; cascade: boolean }
  | { kind: "variable_changed"; owner: ItemRef; id: number; name: string; field: string; from: string; to: string }
  | { kind: "programming_changed"; owner: ItemRef; event: number; event_name: string | null; lines: CodeLine[] }
  /** A Scheduler event; `when` reads like "Every day at Sunset, from 2024-06-16". */
  | { kind: "schedule_added"; owner: ItemRef; id: number; name: string; when: string }
  | { kind: "schedule_removed"; owner: ItemRef; id: number; name: string; when: string; cascade: boolean }
  | { kind: "schedule_changed"; owner: ItemRef; id: number; name: string; field: string; from: string; to: string }
  /** Something another built-in agent keeps (a lighting scene, an announcement, a Wake/Sleep
   *  room, a notification); `details` are its settings as [setting, value]. */
  | { kind: "agent_record_added"; owner: ItemRef; what: string; id: number; name: string; details: [string, string][] }
  | { kind: "agent_record_removed"; owner: ItemRef; what: string; id: number; name: string; details: [string, string][]; cascade: boolean }
  /** One setting changed; "none" for a setting (a light in a scene) that was added or removed. */
  | { kind: "agent_record_changed"; owner: ItemRef; what: string; id: number; name: string; field: string; from: string; to: string };

export interface Diff {
  changes: Change[];
  summary: { added: number; removed: number; changed: number };
}

// ---- ops (crates/c4-ops/src/lib.rs) ----------------------------------------------------------------

export type LocationKind = "site" | "building" | "floor";

/** What `edit_code` turns a line into. */
export type EditedLine =
  | { op: "add_code"; target: number; command: string; params?: { name: string; type?: string; value: string }[]; display: string }
  | { op: "add_conditional"; loop: boolean; condition: Condition; display?: string }
  | { op: "add_control"; control: Control }
  | { op: "add_variable_command"; variable: VarRef; action: VarAction; display?: string }
  /** An AND/OR part flipped. */
  | { op: "operator"; operator: Joiner };

export type Op =
  | { op: "reboot_secondary"; device: number; address: string; uuid: string }
  | { op: "add_device"; room: number; name: string; driver: string }
  | { op: "add_room"; floor: number; name: string }
  | { op: "add_location"; parent: number; kind: LocationKind; name: string }
  | { op: "remove_item"; id: number }
  | { op: "rename_item"; id: number; name: string }
  | { op: "move_item"; id: number; parent: number; before: number | null }
  | { op: "add_connection"; consumer_device: number; consumer_binding: number; provider_device: number;
      provider_binding: number; class: string; consumer_name: string }
  | { op: "remove_connection"; consumer_device: number; consumer_binding: number; class: string }
  | { op: "repair_network_binding"; device: number; binding: number; previous: string; detected: string; address: string; search_type: string }
  | { op: "add_network_binding"; device: number; binding: number; address_type: number; address: string; search_type: string }
  | { op: "remove_network_binding"; device: number; binding: number }
  /** Checked against the driver's property schema before anyone is asked. */
  | { op: "set_property"; device: number; name: string; value: string }
  /** Show or hide a device in one of a room's navigator menus (`list` as stored, or "ALL"). */
  | { op: "set_room_visibility"; room: number; list: string; device: number; hidden: boolean }
  /** Put a room's menu in this order: every device it lists, first shown first (hidden ones go last). */
  | { op: "set_room_menu_order"; room: number; list: string; devices: number[] }
  /** Have every navigator load its configuration again (Composer's File > Refresh Navigators). */
  | { op: "refresh_navigators" }
  /** Custom Buttons menus on the Custom Buttons agent; each button has a Press and a Release event. */
  | { op: "add_button_menu"; agent: number; menu: ButtonMenu }
  | { op: "modify_button_menu"; agent: number; room: number | null; name: string; menu: ButtonMenu }
  | { op: "remove_button_menu"; agent: number; room: number | null; name: string }
  /** Replace a room's favorites, in order (`before` as read, for undo). Refused: how one room's list is stored isn't known. */
  | { op: "set_favorites"; room: number; favorites: FavoriteRef[]; before: FavoriteRef[] }
  | { op: "add_wallpaper"; name: string }
  | { op: "remove_wallpaper"; name: string }
  | { op: "set_room_wallpaper"; room: number; agent: number; wallpaper: string | null; before?: string | null }
  /** One of a camera's own settings, on its camera proxy; `before` is kept for undo (never a password). */
  | { op: "set_camera_setting"; camera: number; setting: CameraSetting; value: string; before?: string | null }
  | { op: "set_project_location"; field: LocationField; value: string; before?: string | null }
  | { op: "run_action"; device: number; command: string }
  /** Sent at once from the app's own controls; approved like a change when an assistant asks. */
  | { op: "send_command"; device: number; command: string; params?: CommandParam[] }
  | { op: "add_code"; device: number; event: number; parent?: number; before?: number; target: number;
      command: string; params?: { name: string; type?: string; value: string }[]; display: string }
  | { op: "remove_code"; device: number; event: number; id: number }
  /** `display` is filled in by the backend when empty. */
  | { op: "add_conditional"; device: number; event: number; parent: number; before: number; loop: boolean; condition: Condition; display?: string }
  | { op: "add_else"; device: number; event: number; parent: number; before: number }
  | { op: "add_control"; device: number; event: number; parent: number; before: number; control: Control }
  | { op: "add_variable_command"; device: number; event: number; parent: number; before: number; variable: VarRef; action: VarAction; display?: string }
  | { op: "move_code"; device: number; event: number; id: number; parent: number; before: number }
  | { op: "set_code_enabled"; device: number; event: number; id: number; enabled: boolean }
  /** Change line `id` in place: what it becomes, in an add op's terms without a place. */
  | { op: "edit_code"; device: number; event: number; id: number; line: EditedLine }
  /** Copy lines (with what's nested under them and their AND/OR parts; an If brings its Else) from any event to `before` under `parent`. */
  | { op: "copy_code"; device: number; event: number; parent: number; before: number; from_device: number; from_event: number; ids: number[] }
  /** Join a test on to If `id`'s test with AND or OR, before part `before` (an AND/OR; 0 = the end). */
  | { op: "add_condition_part"; device: number; event: number; id: number; before: number; operator: Joiner; condition: Condition; display?: string }
  /** Take an AND/OR part out (a test with the AND/OR before it). */
  | { op: "remove_condition_part"; device: number; event: number; id: number }
  /** Scheduler events (Composer's Scheduler agent). Modify keeps the entry's creator/category. */
  | { op: "add_schedule_entry"; agent: number; entry: ScheduleSpec }
  | { op: "modify_schedule_entry"; agent: number; id: number; entry: ScheduleSpec; creator: number; category: string }
  | { op: "remove_schedule_entry"; agent: number; id: number }
  /** Project variables (the Variables agent, device 100001). Director picks the new id. */
  | { op: "add_variable"; name: string; type: "boolean" | "color" | "device" | "float" | "number" | "string"; value?: string }
  | { op: "remove_variable"; id: number }
  /** Other built-in agents (crates/c4-ops/src/agent_ops.rs); ids come from `agent_view`. */
  | { op: "add_lighting_scene"; agent: number; name: string }
  | { op: "rename_lighting_scene"; agent: number; scene: number; name: string }
  | { op: "remove_lighting_scene"; agent: number; scene: number }
  /** Adds the light to the scene if it isn't in it; replaces its steps if it is. */
  | { op: "set_scene_light"; agent: number; scene: number; light: number; steps: LightStep[] }
  | { op: "remove_scene_light"; agent: number; scene: number; light: number }
  | { op: "add_announcement"; agent: number; announcement: AnnouncementSpec }
  | { op: "modify_announcement"; agent: number; id: number; announcement: AnnouncementSpec }
  | { op: "remove_announcement"; agent: number; id: number }
  | { op: "add_wake_sleep_room"; agent: number; room: number }
  | { op: "modify_wake_sleep_room"; agent: number; id: number; settings: WakeSleepSpec }
  | { op: "remove_wake_sleep_room"; agent: number; id: number }
  | { op: "add_push_notification"; agent: number; template: PushTemplateSpec }
  | { op: "modify_push_notification"; agent: number; id: number; template: PushTemplateSpec }
  | { op: "remove_push_notification"; agent: number; id: number }
  | { op: "add_email_template"; agent: number; template: EmailTemplateSpec }
  | { op: "modify_email_template"; agent: number; id: number; template: EmailTemplateSpec }
  | { op: "remove_email_template"; agent: number; id: number }
  | { op: "add_timer"; agent: number; timer: TimerSpec }
  | { op: "modify_timer"; agent: number; id: number; timer: TimerSpec }
  | { op: "remove_timer"; agent: number; id: number }
  | { op: "set_scene_settings"; agent: number; scene: number; settings: SceneSettings }
  | { op: "set_scene_member_options"; agent: number; scene: number; light: number; options: MemberOptions }
  /** A macro's steps are programming under event = its id on the Macros agent. */
  | { op: "add_macro"; agent: number; name: string }
  | { op: "remove_macro"; agent: number; id: number }
  | { op: "set_media_session_volume"; agent: number; upper_volume: number }
  /** Media Sessions room groups; the result notes say if the agent kept different rooms. */
  | { op: "add_room_group"; agent: number; name: string; rooms: number[] }
  | { op: "modify_room_group"; agent: number; id: number; name: string; rooms: number[] }
  | { op: "remove_room_group"; agent: number; id: number }
  /** Communication agent groups. Members go by the group's name, in ring order. */
  | { op: "add_intercom_group"; agent: number; name: string }
  | { op: "remove_intercom_group"; agent: number; id: number }
  | { op: "rename_intercom_group"; agent: number; id: number; name: string }
  | { op: "set_intercom_group_members"; agent: number; group: string; devices: number[] }
  | { op: "set_intercom_ring_type"; agent: number; group: string; ring_type: RingType }
  | { op: "set_intercom_timeout"; agent: number; seconds: number; before?: number | null }
  /** Communication Server, external device and Advanced settings. Untested on a controller. */
  | { op: "intercom_setting"; agent: number; change: IntercomChange }
  /** Media Scenes agent. Untested on a controller. */
  | { op: "add_media_scene"; agent: number; name: string }
  | { op: "modify_media_scene"; agent: number; id: number; scene: { name: string; rooms: MediaSceneRoom[] } }
  | { op: "remove_media_scene"; agent: number; id: number }
  | { op: "set_media_scene_options"; agent: number; id: number; options: { always_active: boolean; discrete_volume: boolean; initial_volume: number } }
  /** Access and Identity agents. Untested on a controller; codes and passwords are never sent back. */
  | { op: "set_access"; agent: number; user?: string; change: AccessChange }
  | { op: "identity_user"; agent: number; change: IdentityChange }
  /** Every room's favorites, on the UI Configuration agent: add experience favorites, or reset them all (no undo). */
  | { op: "ui_favorites"; agent: number; change: FavoritesChange }
  /** A touch screen's UI settings, on its navigator (uidevice.c4i). Untested, needs a touch screen. */
  | { op: "set_touch_screen_ui"; device: number; setting: TouchScreenSetting }
  /** One of each built-in agent per project; `agent_catalog` lists them. */
  | { op: "add_agent"; kind: AgentKind; name: string }
  | { op: "add_driver_agent"; driver: string; name: string; from_library?: boolean }
  /** Manage the Zigbee mesh (no project change; acts on live hardware, approved like a write). */
  | { op: "zigbee_control"; iddevice: number; action: ZigbeeAction }
  /** Generated by file installs and additions from the library. The bytes stay on the server. */
  | { op: "install_driver"; filename: string; source: string }
  /** Deletes a .c4z from the controller; refused while a device runs it. No project change. */
  | { op: "remove_driver_file"; filename: string }
  /** Only ever produced by `update_driver`: replaces a driver devices already run. */
  | { op: "update_driver"; filename: string; source: string; agent: number; restart: boolean }
  /** Only ever produced by `start_os_update`: the controller installs `release` on devices not on it. */
  | { op: "start_os_update"; agent: number; release: string; catalog: string; changes: string[] }
  /** The Z-Wave mesh, through the Z-Wave agent (untested). */
  | { op: "zwave_control"; agent: number; action: ZwaveAction }
  /** Zero a Zigbee server's node health counters (untested). */
  | { op: "reset_zigbee_counters"; server: number }
  | { op: "set_diagnostics_ignored"; devices: number[]; variable?: number }
  /** One channel of a tuner's list (Director's media database; no project change). */
  | { op: "media_channel"; device: number; change: ChannelChange }
  /** The controller's media scan settings, Scan Now and Stop (untested). */
  | { op: "media_scan"; action: ScanAction }
  /** Only ever produced by `cancel_os_update` (untested). */
  | { op: "cancel_os_update"; agent: number }
  /** Only ever produced by `load_backup`; the XML is not serialized back. */
  | { op: "load_project"; label: string }
  /** Only ever produced by `clear_project`. */
  | { op: "clear_project" }
  /** Only ever produced by `change_controller_file` (and its undo). */
  | { op: "controller_file"; change: FileChange }
  /** Only ever produced by `controller_shell`. */
  | { op: "controller_shell"; command: string; cwd?: string }
  /** Only ever produced by `run_programming`. */
  | { op: "run_script"; device: number; event: number; line?: number }
  /** Only ever produced by Settings › Takeover's fix (and its undo). */
  | { op: "broker_trust"; trust: boolean };

// ---- project move (crates/opencomposer-core/src/migration.rs, crates/c4-migrate/src/lib.rs) -----------------------------

export interface MigrationArgs {
  /** `live`, `live:<director>` or `backup:<file>`. */
  source: string;
  /** A saved Director's id. */
  target: string;
  target_model?: string | null;
  model_file?: string | null;
  target_usn?: string | null;
  controller?: number | null;
  /** Old controller connection id → new id, or null to leave it on the old controller. */
  ports?: Record<number, number | null>;
  channels?: boolean;
  confirm?: string | null;
  reason?: string | null;
}
export interface MigrationTarget { name: string; address: string; version: string; model: string | null; usn: string; search_type: string; project: string; devices: number }
export type PortStatus = "same" | "moved" | "check" | "reassign";
export interface PortOption { id: number; name: string }
export interface PortMove {
  kind: string; from_id: number; from_name: string; links: string[];
  to_id: number | null; to_name: string | null; status: PortStatus; reason: string;
  suggestion: PortOption | null; options: PortOption[];
}
export interface MigrationRebind { device: number; name: string; what: string; from: string; to: string; automatic: boolean }
export interface MigrationDriver { filename: string; devices: number; state: "on_target" | "upload" | "missing"; from: string | null }
export interface MigrationCheck { key: string; title: string; detail: string; todo: string; untested?: boolean }
export type MigrationStepKind = "backup" | "upload" | "load" | "add_controller" | "rewire" | "identity" | "addresses" | "channels" | "refresh";
export interface MigrationPlan {
  source_label: string;
  source_project: string;
  target: MigrationTarget;
  os: { from: string; to: string; verdict: "same" | "upgrade" | "older" | "unknown"; notes: string[] };
  refused: string | null;
  warnings: string[];
  confirm_name: string | null;
  controller: { device: number; name: string; room: number; from_driver: string; from_model: string; to_driver: string; to_model: string; to_name: string } | null;
  ports: PortMove[];
  rebinds: MigrationRebind[];
  drivers: MigrationDriver[];
  channels: { device: number; name: string; channels: Channel[] }[];
  checklist: MigrationCheck[];
  steps: { kind: MigrationStepKind; title: string }[];
}
export interface MigrationStep { kind: MigrationStepKind; title: string; status: "pending" | "running" | "done" | "failed" | "skipped"; detail: string }
export interface MigrationOutcome { steps: MigrationStep[]; target_backup: string | null; lost_connections: string[]; lost_items: string[]; finished: boolean }
export interface MigrationPlanResult { plan: MigrationPlan; models_from: { old: string | null; new: string | null }; summary: string }
export interface MigrationResult { outcome: MigrationOutcome; plan: MigrationPlan; report: Report; summary: string; undo: { backup: string; director: string } | null }

// ---- approvals (crates/opencomposer-core/src/approvals.rs) -----------------------------------------------------------

export type ApprovalStatus = "pending" | "denied" | "expired" | "applying" | "applied" | "failed";

export interface Verification {
  matched: number;
  missing: string[];
  side_effects: Diff;
}

export interface Approval {
  id: string;
  created: string;
  decided: string | null;
  director_id: string;
  director_name: string;
  project: string;
  source: string;
  reason: string | null;
  ops: Op[];
  descriptions: string[];
  diff: Diff;
  status: ApprovalStatus;
  note: string | null;
  error: string | null;
  applied: { created: number[]; notes: string[] }[];
  restore_point: string | null;
  verification: Verification | null;
  /** Set once applied: whether it can be undone and what an undo leaves as it is. */
  undo?: UndoInfo | null;
  /** The change this one undid. */
  undo_of?: string | null;
  /** What each driver file being installed or updated is, read from the file. */
  drivers?: DriverFile[];
  /** What each controller file change touches now, with the diff of a text edit. */
  files?: FilePreview[];
}

/** A driver file an approval puts on the controller (crates/opencomposer-core/src/approvals.rs `DriverFile`). */
export interface DriverFile {
  filename: string;
  name: string | null;
  manufacturer: string | null;
  model: string | null;
  version: number | null;
  control_method: string | null;
  kb: number;
  /** `file <path>`, `backup <file>` or `Director <name>`. */
  source: string;
  /** null when the controller couldn't be asked. */
  installed: boolean | null;
  installed_version: number | null;
  in_use: number;
}

export interface UndoInfo {
  /** Changes an undo would propose; 0 means only the restore point can take it back. */
  changes: number;
  not_undone: string[];
  undone_by: string | null;
}

/** An Advanced Lighting scenes file (`export_scenes`). */
export interface SceneFile {
  format: "opencomposer.lighting-scenes";
  version: number;
  project: string;
  scenes: { name: string; lights: { name: string; room: string | null; steps: LightStep[] }[] }[];
}

export interface SceneImportOutcome extends Outcome {
  added: string[];
  updated: string[];
  unmatched: string[];
}

/** What `propose_changes` / `load_backup` resolve with once a decision is made. */
/** `plan_driver_swap` (crates/c4-ops/src/swap.rs `SwapPlan`). */
export type SwapConfidence = "chosen" | "same" | "name" | "guess";
export interface SwapConn { owner: number; id: number; name: string; consumer: boolean; conn_type: number; classes: string[] }
export interface SwapMapping {
  from: SwapConn;
  links: { device: number; binding: number; label: string; class: string }[];
  to: SwapConn | null;
  confidence: SwapConfidence | null;
  reason: string;
  candidates: SwapConn[];
  already: boolean;
}
export interface SwapPlan {
  old: number;
  new: number;
  old_name: string;
  new_name: string;
  mappings: SwapMapping[];
  properties: { name: string; from: string; to: string }[];
  renames: [number, string][];
  code: { event: string; line: string; on_old: boolean }[];
  notes: string[];
  changes: number;
}
export interface SwapOverride { from_owner: number; from_id: number; to_owner?: number; to_id?: number }

/** `plan_repoint_programming` (crates/c4-ops/src/repoint.rs): one line that acts on the old device. */
export interface RepointLine {
  device: number;
  event: number;
  owner: string;
  event_name: string;
  id: number;
  /** An AND/OR part of an If's test. */
  part: boolean;
  role: string;
  before: string;
  /** The line as it will read; null when it stays. */
  after: string | null;
  skipped: string | null;
}
export interface RepointPlan {
  from: number;
  to: number;
  from_name: string;
  to_name: string;
  pairs: { from: number; to: number; driver: string }[];
  lines: RepointLine[];
  moved: number;
  skipped: number;
  notes: string[];
}
/** A device the lines could move to (`plan_repoint_programming` without `to`). */
export interface RepointCandidate { id: number; name: string; room: string | null; driver: string; same_driver: boolean }

/** A draft project read from a proposal PDF (crates/c4-proposal/src/model.rs `Plan`). */
export type PlanKind =
  | "tv" | "projector" | "receiver" | "amplifier" | "soundbar" | "matrix" | "video_source" | "audio_source"
  | "speaker" | "keypad" | "lighting" | "thermostat" | "camera" | "doorbell" | "lock" | "controller"
  | "touchscreen" | "remote" | "network" | "power" | "passive" | "other";
export type PlanConfidence = "none" | "low" | "medium" | "high";
export interface PlanDriver {
  filename: string;
  name: string;
  manufacturer: string;
  model: string;
  source: string;
  /** Where to get it when it isn't on the controller or in the library. */
  install_from: string | null;
  score: number;
  reason: string;
}
export interface PlanItem {
  id: string;
  name: string;
  manufacturer: string;
  model: string;
  description: string;
  quantity: number;
  kind: PlanKind;
  buttons: number | null;
  driver: PlanDriver | null;
  candidates: PlanDriver[];
  confidence: PlanConfidence;
  skip: boolean;
  page: number;
  line: string;
}
export interface PlanRoom { name: string; items: PlanItem[] }
export interface PlanLink {
  id: string;
  kind: "video" | "audio" | "zone";
  from: string;
  from_unit: number;
  to: string | null;
  to_unit: number;
  room: string | null;
  output: number | null;
  label: string;
  reason: string;
  accepted: boolean;
}
export interface ProposalPlan {
  source: string;
  /** "tables", "lines" or "agent". */
  read_by: string;
  rooms: PlanRoom[];
  connections: PlanLink[];
  notes: string[];
}
export interface PlanSummary { plan: ProposalPlan; rooms: number; items: number; loadable: number; unmatched: number }
export interface LoadPlanOutcome {
  status: ApprovalStatus | "unchanged";
  message: string;
  /** One outcome per approval card: clear (new only), rooms and devices, connections. */
  steps: Outcome[];
  /** Ticked connections no free port was found for. */
  not_wired: string[];
}

/** `run_programming`: the approval's outcome, plus each step the runner took. */
export interface RunOutcome extends Outcome {
  steps: { text: string; status: "sent" | "waited" | "failed"; error?: string }[];
  planned: number;
  note: string;
}
/** `rename_many`: what to do to each name (crates/opencomposer-core/src/rename.rs). */
export type RenameRule = { type: "add_room" } | { type: "remove_room" } | { type: "replace"; find: string; with?: string; match_case?: boolean };
export interface RenameManyArgs { items?: number[]; room?: number; rule: RenameRule }
/** One item's old and new name; `id` holds the name (a device's only proxy), `skipped` says why it stays. */
export interface RenameRow { item: number; id: number; room: string | null; old: string; new: string; skipped?: string }
export interface RenamePreview { renames: RenameRow[]; changing: number }
/** `copy_settings` (crates/opencomposer-core/src/copy_settings.rs). */
export type SettingGroup = "led_colors" | "button_colors" | "rates" | "levels" | "other";
export interface CopySettingsArgs { from: number; to: number[]; groups?: SettingGroup[] }
export interface CopyTarget {
  device: number; name: string; room: string | null;
  changes: { group: SettingGroup; name: string; from: string; to: string }[];
  skipped?: string;
}
export interface CopyPreview {
  from: { id: number; name: string };
  /** What the source has to copy, group by group. */
  groups: { group: SettingGroup; label: string; settings: string[] }[];
  targets: CopyTarget[];
  changing: number;
}

export interface Outcome {
  status: ApprovalStatus | "unchanged";
  message: string;
  approval_id: string;
  changes: string[];
  created_item_ids: number[];
  restore_point: string | null;
  verification: { predicted_changes_seen: number; predicted_but_missing: string[]; other_changes_director_made: number } | null;
  /** `load_backup`: what the backup holds that wasn't put back on the controller. */
  not_restored?: string[];
  not_restored_note?: string;
}

export interface Attention {
  kind: string;
  id: string;
  title: string | null;
}

// ---- activity and the agent ------------------------------------------------------------------

export interface Activity {
  seq: number;
  at: string;
  source: string;
  tool: string;
  summary: string;
  ok: boolean;
  ms: number;
}

export type Entry =
  | { role: "user"; text: string; at: string }
  | { role: "assistant"; text: string; streaming: boolean }
  | { role: "tool"; id: string; name: string; input: unknown; output: unknown | null; is_error: boolean }
  | { role: "status"; text: string }
  | { role: "error"; text: string };

export type Effort = "low" | "medium" | "high" | "xhigh" | "max";

export interface ConversationInfo {
  id: string;
  provider: Provider;
  title: string;
  created: string;
  busy: boolean;
  entries: Entry[];
  cost_usd: number;
  /** Model alias or id; null = the CLI's default (or Settings › Agent's). */
  model: string | null;
  /** Claude's effort level; null = default. */
  effort: Effort | null;
  /** openComposer tools the CLI loaded when it started; null until it has. 0 means the chat
   *  can't see the project (the backend also pushes an error entry saying why). */
  tools: number | null;
}

export interface ProviderStatus {
  provider: Provider;
  installed: boolean;
  path: string | null;
  version: string | null;
}

// ---- the window and assistants (actions::ui_context / ui_show) -------------------------------

/** What the window shows, reported with `set_ui_context` so assistants can resolve "this". */
export interface UiContext {
  view: string;
  director: { id: string; name: string } | null;
  item: { id: number; name: string; kind: KindLabel; path: string } | null;
  inspector_tab: string | null;
}

/** `ui_show`: an assistant steering the window. Unknown values are ignored, not errors. */
export interface UiCommand {
  view?: string;
  item?: number;
  tab?: string;
  approvals: boolean;
}

/** Every event the backend emits, by name. */
export interface Events {
  approval: Approval;
  attention: Attention;
  activity: Activity;
  agent: ConversationInfo;
  config: Config;
  mcp: McpStatus;
  director: DirectorEvent;
  "project-changed": { director: string };
  backups: BackupInfo[];
  "ui-command": UiCommand;
  "mcp-auth": AuthRequest;
  "mcp-auth-decided": { id: string; approve: boolean };
  identity: { unlocked: boolean };
  update: UpdateStatus;
  "update-progress": { version?: string; downloaded: number; total: number | null };
  "takeover-progress": TakeoverProgress;
  "controller-log": ControllerLogEvent;
  "terminal-output": TerminalOutputEvent;
  "terminal-exit": TerminalExitEvent;
  "lan-terminal-output": TerminalOutputEvent;
  "lan-terminal-exit": TerminalExitEvent;
  migration: { director: string; outcome: MigrationOutcome };
  "driver-downloads": DownloadJob;
  /** An item of the Mac's menu bar was chosen: its id (app/src/menu.rs). */
  menu: string;
  "event-feed": { director: string; events: FeedEntry[]; lagged: boolean };
  /** A controller restart being followed changed state. */
  recovery: { director: string };
  /** The MQTT watch has something new, at most 4 times a second. */
  mqtt: { director: string };
  /** The shared live reader's reading, about every 5 s while a window watches. */
  "system-live": { director: string; poll?: ProcPoll; error?: string };
  /** A driver project's build log grew or its build ended. An empty path: every project. */
  "build-log": { path: string };
  /** Browser mode only, from the window's own connection: `reconnecting` while the event
   *  socket is down, `live` once it is back. */
  link: { state: "live" | "reconnecting" };
  /** Browser mode only: the event socket is back after a drop. Read what is shown once. */
  resync: Record<string, never>;
}

// ---- built-in agents' own views (crates/opencomposer-core/src/agent_views.rs, crates/c4-ops/src/agents.rs) --------------

export type Weekday = "sunday" | "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday";
export type Frequency = "once" | "daily" | "weekly" | "monthly" | "yearly";
export type TimeBase = "clock" | "sunrise" | "sunset";
export type Nth = "first" | "second" | "third" | "fourth" | "last";

/** What can be set on a scheduled event (Composer's "Edit Entry" dialog). */
export interface ScheduleSpec {
  name: string;
  enabled: boolean;
  time_base: TimeBase;
  /** clock: minutes after midnight; sunrise/sunset: offset, negative = before. */
  minutes: number;
  randomize_minutes: number;
  /** YYYY-MM-DD */
  start_date: string;
  /** Start on the Nth weekday of the start date's month instead; no weekday with "last" = last day. */
  start_on: { nth: Nth; weekday: Weekday | null } | null;
  repeat: Frequency;
  every: number;
  days: Weekday[];
  end_date: string | null;
}

export interface NamedRef { id: number; name: string; room: string | null }

export interface ScheduleRow {
  id: number;
  name: string;
  enabled: boolean;
  locked: boolean;
  hidden: boolean;
  /** The agent that made it (Update Manager…); null for people's own. */
  creator: NamedRef | null;
  category: string;
  time: string;
  repeat: string;
  start: string;
  end: string | null;
  /** Controller-local `YYYY-MM-DDTHH:MM`; null when disabled or expired. */
  next: { at: string; timezone: string } | null;
  spec: ScheduleSpec;
  programming: CodeLineView[];
}

/** A white by colour temperature, or a colour by hue (0–359) and saturation (0–100). */
export type LightColor = { kelvin: number } | { hue: number; saturation: number };

/** One step of a light in an Advanced Lighting scene: after `delay_ms`, go to `level` (0–100)
 *  and/or `color`, ramping over `rate_ms`. null = leave it alone in this step. */
export interface LightStep { delay_ms: number; level: number | null; rate_ms: number; color: LightColor | null }

/** `scene_from_room`: lights to read and how (crates/opencomposer-core/src/scene_fill.rs). */
export interface SceneFromRoomArgs { agent: number; scene: number; lights?: number[]; room?: number; skip_off?: boolean; rate_ms?: number }
/** One light as read: what the scene does with it now, what it's at, what it becomes; `skipped` says why it stays. */
export interface SceneCapture {
  light: number; name: string; room: string | null; member: boolean; was: LightStep[];
  level: number | null; color: LightColor | null; steps: LightStep[]; skipped?: string;
}
export interface ScenePreview { scene: { id: number; name: string }; lights: SceneCapture[]; changing: number }

/** Keypad LED colours, `rrggbb`. */
export interface SceneLeds {
  top_active: string; top_inactive: string; bottom_active: string; bottom_inactive: string; toggle_active: string; toggle_inactive: string;
}
/** A scene's properties besides its lights (set_scene_settings sends the whole set). */
export interface SceneSettings { toggle: number | null; track: boolean; hold_rate_up_ms: number; hold_rate_down_ms: number; leds: SceneLeds }
/** How a scene treats one light. Tracking codes are the agent's own: level 0–4, colour 0–2. */
export interface MemberOptions {
  flash: boolean; ignore_ramp: boolean;
  /** 0 don't track, 1 is off, 2 is on, 3 on at `track_level`, 4 at the scene's final level. */
  level_tracking: number; track_level: number;
  /** 0 don't track, 1 a specific colour (`track_color`), 2 the scene's final colour. */
  color_tracking: number; track_color?: LightColor | null;
}

export interface LightingSceneView {
  id: number; name: string; active: boolean; ramp_capable: boolean;
  /** Its "(Toggle)" companion scene. */
  toggle: { id: number; name: string } | null;
  /** Programming lines under its events. */
  programmed: number;
  settings: SceneSettings;
  members: { device: NamedRef; steps: (LightStep & { text: string })[]; options: MemberOptions }[];
}

export interface AnnouncementVolume { id: number; volume: number | null }

/** What add/modify_announcement take. An image or sound still containing "••••" keeps the
 *  current one's hidden login. */
export interface AnnouncementSpec {
  name: string; audio: string | null; text: string; image: string | null;
  display_seconds: number; ok_button: boolean;
  rooms: AnnouncementVolume[]; screens: number[]; touchscreen_audio: AnnouncementVolume[];
}

export interface AnnouncementView {
  id: number; name: string; audio: string | null; text: string | null; image: string | null;
  display_seconds: number; ok_button: boolean;
  rooms: { room: NamedRef; volume: number | null }[];
  screens: { device: NamedRef; onscreen: boolean | null }[];
  touchscreen_audio: { device: NamedRef; volume: number | null }[];
  programmed: number;
  spec: AnnouncementSpec;
}

/** A room's Wake/Sleep defaults. `visible`: offered on touchscreens; `enabled`: on by default. */
export interface WakeSleepSpec {
  /** HH:MM, 24-hour. */
  wake_time: string;
  /** Empty = every day. */
  wake_days: Weekday[];
  sleep_minutes: number;
  /** light 0 = all the room's lights. */
  lights: { visible: boolean; enabled: boolean; light: number; ramp_minutes: number };
  /** source 0 = the room's TV; item 0 = none. */
  media: { visible: boolean; enabled: boolean; source: number; kind: string; item: number; tv_only: boolean };
  /** blind 0 = all the room's blinds. */
  blinds: { visible: boolean; enabled: boolean; blind: number };
  /** Setpoint in °F whatever the display scale. */
  temperature: { visible: boolean; enabled: boolean; mode: string; setpoint_f: number };
}

export interface MediaChoice { id: number; name: string; kind: string }

export interface WakeSleepRoomView {
  id: number; room: NamedRef; settings: WakeSleepSpec;
  /** The ids resolved: "All lights in the room" for 0. */
  light: NamedRef; blind: NamedRef; source: string | null; item: string | null;
  sources: MediaChoice[]; items: MediaChoice[]; temperature_modes: string[];
}

export interface PushTemplateSpec {
  name: string; category: number; severity: number; subject: string; message: string; timestamp: boolean;
  attachments: { owner: number; id: number }[];
}

export interface EmailTemplateSpec { name: string; to: string; subject: string; body: string; timestamp: boolean }

export interface PushTemplateView {
  id: number; name: string; subject: string; message: string; timestamp: boolean;
  category: string | null; severity: string | null; attachments: NamedRef[]; spec: PushTemplateSpec;
}

export interface EmailTemplateView { id: number; name: string; subject: string; message: string; to: string; spec: EmailTemplateSpec }

export interface LightingData { scenes: LightingSceneView[]; lights: NamedRef[] }
export interface AnnouncementsData {
  announcements: AnnouncementView[]; rooms: NamedRef[]; screens: NamedRef[]; touchscreens: NamedRef[];
  /** Sound files other announcements use (the controller's list is only reachable over SMB). */
  sounds: string[]; display_seconds: number[];
}
export interface WakeSleepData { rooms: WakeSleepRoomView[]; available_rooms: NamedRef[]; hospitality: boolean; lights: NamedRef[]; blinds: NamedRef[] }
export interface PushData {
  templates: PushTemplateView[]; categories: { id: number; name: string }[]; severities: { id: number; name: string }[];
  attachment_providers: { owner: NamedRef; id: number; label: string }[];
}
export interface EmailData { templates: EmailTemplateView[] }

export interface TimerSpec { name: string; interval_ms: number; repeating: boolean }
export interface TimerView {
  id: number; name: string;
  /** The interval in words: "4 h", "45 min 15 s". */
  interval: string;
  state: "stopped" | "running" | "paused";
  events: { event: number; name: string; programming: CodeLineView[] }[];
  spec: TimerSpec;
}

/** What an agent stores that openComposer shows as is: XML as a tree, secrets already masked. */
export interface StateNode { name: string; attrs?: [string, string][]; text?: string; children?: StateNode[]; truncated?: boolean }

export type AgentKind =
  | "scheduler" | "advanced_lighting" | "announcements" | "wake_sleep" | "push_notification" | "email_notification"
  | "screen_saver" | "timer" | "macros" | "media_scenes" | "media_sessions" | "access" | "identity" | "communication" | "custom_buttons";
export interface AgentCatalogEntry { kind: AgentKind; title: string; driver: string; id: number | null }
export interface AgentCatalog {
  agents: AgentCatalogEntry[];
  driver_agents?: { title: string; driver: string; source?: "library" | "composer" | "controller"; from_library: boolean; id: number | null }[];
  driver_error?: string;
}

export interface MacroView { id: number; name: string; steps: CodeLineView[] }
export interface RoomGroupView { id: number; name: string; rooms: NamedRef[] }
/** `eligible`: the room plays Control4 digital media, so a group can have it (all true when the agent couldn't say). */
export type GroupRoom = NamedRef & { eligible: boolean; audio: boolean | null; video: boolean | null };
export interface MediaSessionsData { upper_volume: number | null; min: number; max: number; groups: RoomGroupView[]; rooms: GroupRoom[]; eligible_known?: boolean }

export type RingType = "RING_ALL" | "HUNT";
export interface IntercomMember { id: number; name: string; room: string; door_station: boolean; mobile_user: boolean; user?: string }
/** One endpoint's own state. Do Not Disturb and Monitor Mode are set on the device, not here. */
export interface IntercomEndpoint {
  id: number; name: string; door_station: boolean; has_camera: boolean; has_dnd: boolean; dnd: string;
  has_monitor_mode: boolean; monitor_mode: string; auto_answer: string; exclude_from_nav: boolean; state: number | null;
}
export interface IntercomExDevice { id: number; caller_id: string; sip_aor: string; email: string; door_station: boolean; mobile_user: boolean; exclude_from_nav: boolean }
export interface CommServerController { name: string; address: string; extension: string; group: string }
export type CommServerMode = "disabled" | "client" | "server";
export type IntercomOption = "gateway_tls" | "gateway_srtp" | "strict_security" | "new_alt_camera_mode" | "snapshot_on_doorbell";
/** An external device as sent; the password is never sent back. */
export interface ExDeviceSpec {
  caller_id: string; sip_aor: string; password?: string | null; email?: string; door_station?: boolean; mobile_user?: boolean; exclude_from_nav?: boolean;
  alt_camera?: { name: string; device: number; proxy: number } | null; custom_button1?: string | null; custom_button2?: string | null;
}
export type IntercomChange =
  | { setting: "comm_server_mode"; mode: CommServerMode }
  | { setting: "comm_server_address"; address: string }
  | { setting: "add_comm_server_controller"; controller: CommServerController }
  | { setting: "edit_comm_server_controller"; original: string; controller: CommServerController }
  | { setting: "remove_comm_server_controller"; name: string }
  | { setting: "add_comm_server_event"; name: string }
  | { setting: "edit_comm_server_event"; original: string; name: string }
  | { setting: "remove_comm_server_event"; name: string }
  | { setting: "option"; option: IntercomOption; on: boolean }
  | { setting: "refresh_gateway" }
  | { setting: "add_external_device"; device: ExDeviceSpec }
  | { setting: "edit_external_device"; id: number; device: ExDeviceSpec }
  | { setting: "remove_external_device"; id: number };
/** SIP passwords never reach the UI. */
export interface CommunicationData {
  endpoints: IntercomEndpoint[];
  groups: { id: number; name: string; ring_type: RingType; members: IntercomMember[] }[];
  devices: (IntercomMember & { can_join: boolean; item: NamedRef | null })[];
  exdevices: IntercomExDevice[];
  timeout: number | null; timeout_range: [number, number];
  comm_server: { mode: CommServerMode | null; mode_text: string; address: string; controllers: CommServerController[]; events: { id: number; name: string }[]; can_be_server: boolean };
  proxy_server: { device_name: string; device: number | null; proxy: number | null; proxy_type: number | null };
  gateway_status: string | null; sip_proxy_ip: string | null;
  options: Partial<Record<IntercomOption, boolean | null>>;
}

export interface MediaSceneRoom {
  room: number; volume: number; selections_linked: boolean; volume_linked: boolean; mute_linked: boolean; room_off_linked: boolean; set_initial_volume: boolean;
}
export interface MediaSceneView {
  id: number; name: string; always_active: boolean; discrete_volume: boolean; initial_volume: number; room_count: number;
  rooms: { settings: MediaSceneRoom; room: NamedRef }[];
}
export interface MediaScenesData { scenes: MediaSceneView[]; all_rooms: NamedRef[] }

export type FeatureMode = "Unlocked" | "Locked" | "Hidden";
/** The access code itself never reaches the UI. */
export interface AccessData {
  code_set: boolean; active: boolean; hide_digits: boolean; lock_timeout: number | null;
  features: { feature: string; label: string; mode: FeatureMode | null; locked: boolean; hideable: boolean }[];
}
export type AccessChange =
  | { setting: "active"; on: boolean } | { setting: "hide_digits"; on: boolean } | { setting: "code"; code: string }
  | { setting: "lock_timeout"; value: number } | { setting: "feature"; feature: string; mode: FeatureMode };
export type IdentityChange =
  | { action: "add_user"; username: string; password: string } | { action: "set_password"; username: string; password: string }
  | { action: "remove_user"; username: string } | { action: "clear_preferences"; username: string } | { action: "clear_favorites"; username: string };
/** `experiences` empty adds all of them (FAVORITE_EXPERIENCES). */
export type FavoritesChange = { action: "add_experiences"; experiences: string[] } | { action: "reset" };
export type TouchScreenSetting =
  | { setting: "default_user"; username: string } | { setting: "return_home_timeout"; seconds: number }
  | { setting: "screensaver_mode"; mode: string } | { setting: "screensaver_start_time"; seconds: number };
export interface IdentityData {
  /** 0 portal, 1 stock, 2 local. No passwords. */
  users: { username: string; display_name: string; kind: number }[];
  stored: StateNode | null;
  screens: (NamedRef & { default_user: string | null; touchscreen: boolean })[];
  primary_user: string; return_home: number[]; screensaver_start: number[]; screensaver_modes: string[];
}

interface AgentViewBase { id: number; title: string; agent: { id: number; name: string } }
export type AgentView =
  | { id: number; view: null }
  | (AgentViewBase & { view: "scheduler"; data: { sun: { sunrise: string; sunset: string; timezone: string } | null; entries: ScheduleRow[] } })
  | (AgentViewBase & { view: "advanced_lighting"; data: LightingData })
  | (AgentViewBase & { view: "announcements"; data: AnnouncementsData })
  | (AgentViewBase & { view: "wake_sleep"; data: WakeSleepData })
  | (AgentViewBase & { view: "push_notification"; data: PushData })
  | (AgentViewBase & { view: "email_notification"; data: EmailData })
  | (AgentViewBase & { view: "timer"; data: { timers: TimerView[] } })
  /** Read-only: the touchscreens' photo screen saver. */
  | (AgentViewBase & { view: "screen_saver"; data: { device: NamedRef | null; picture_path: string; photo_seconds: number } })
  | (AgentViewBase & { view: "macros"; data: { macros: MacroView[] } })
  | (AgentViewBase & { view: "media_sessions"; data: MediaSessionsData })
  | (AgentViewBase & { view: "media_scenes"; data: MediaScenesData })
  | (AgentViewBase & { view: "access"; data: AccessData })
  | (AgentViewBase & { view: "identity"; data: IdentityData })
  | (AgentViewBase & { view: "communication"; data: CommunicationData });

// Controller takeover (SSH + cert swap). Params fields keep the Rust snake_case names
// serde reads; the UI gates the call behind a confirmation.
export interface TakeoverStatus {
  has_ca: boolean;
  ca_label: string | null;
  ca_cn: string | null;
}
export interface TakeoverParams {
  host: string;
  os_version: string;
  account_email?: string | null;
  account_password?: string | null;
  dealer_password?: string | null;
  mac?: string | null;
  reboot: boolean;
  /** Also set up the OS-4.2 MQTT bus (patch api.pem). Off unless asked. */
  mqtt?: boolean;
}
/** Undoing a takeover needs the same way back in; no cert is issued. */
export type RevertParams = Omit<TakeoverParams, "mqtt">;
export interface TakeoverReport {
  era: string;
  patched: string[];
  already_patched: string[];
  missing: string[];
  rebooted: boolean;
  /** Empty on a revert (no cert issued). */
  issued_cn: string;
  ca_label: string;
  mqtt_patched?: boolean;
  /** Whether openComposer installed its own SSH key for password-free logins next time. */
  key_installed?: boolean;
  /** A trust file changed and the controller wasn't restarted: it applies when it next is. */
  restart_needed?: boolean;
}

/** One thing the takeover sets up, checked on the active controller (`takeover_health`). */
export interface TakeoverCheck {
  id: string;
  /** `restart`: done, but it applies when the controller next restarts. */
  state: "ok" | "problem" | "restart" | "n/a" | "unknown";
  title: string;
  detail: string;
  /** What fixes it: `trust_broker`, or `restart_controller` (the controller restart op). */
  fix: string | null;
}
export interface TakeoverHealth {
  director: string;
  host: string;
  checks: TakeoverCheck[];
}

/** The stages a takeover/revert reports as it runs (crates/opencomposer-core/src/takeover.rs `Prog`). */
export type TakeoverStage = "connect" | "trust" | "mqtt" | "reboot" | "identity";
export type TakeoverStepStatus = "running" | "ok" | "skip" | "error";
/** One live step update during a takeover or revert. */
export interface TakeoverProgress {
  host: string;
  stage: TakeoverStage;
  status: TakeoverStepStatus;
  detail: string;
}

// ---- a room's navigator menus (crates/opencomposer-core/src/views.rs `navigator`) ----------------------------------

export interface NavigatorEntry {
  id: number;
  name: string;
  kind: KindLabel;
  driver: string | null;
  /** The room the device lives in. */
  room: string | null;
  room_id: number | null;
  hidden: boolean;
  /** Its place in the menu when set by hand; null when never ordered. */
  order: number | null;
}

export interface NavigatorMenu {
  /** As the room stores it: `OrderedWatchList`… */
  list: string;
  /** Watch, Listen, Lights… */
  label: string;
  entries: NavigatorEntry[];
}

/** A part of the project's location Director keeps (`c4_ops::location`). */
export type LocationField = "postcode" | "latitude" | "longitude" | "time_zone" | "country";

/** Director's location fields, as it stores them. */
export interface ProjectLocation {
  postcode: string;
  latitude: string;
  longitude: string;
  time_zone: string;
  country_code: string;
  country_name: string;
  /** Director's own town name: shown, not changed (no call sets it). */
  city_name: string;
}

export interface ProjectOwner { name: string; phone: string; email: string; address: string }

/** What openComposer keeps about a project that Director doesn't. */
export interface ProjectNotes { owner: ProjectOwner; notes: string; town: string; lighting?: LightingDefaults }

/** What new dimmers and keypads get (lighting_defaults.rs). Colours are six hex digits; rates ms. */
export interface LightingDefaults {
  offer_on_add: boolean;
  paddle: { top_on: string; top_off: string; bottom_on: string; bottom_off: string } | null;
  keypad: { on: string; off: string } | null;
  rates: { click_up: number; click_down: number; hold_up: number; hold_down: number } | null;
}

export interface LightingDefaultsView {
  defaults: LightingDefaults;
  /** The colours Director keeps in the project (no call changes them). */
  director: Record<"top_on" | "top_off" | "bottom_on" | "bottom_off" | "toggle_on" | "toggle_off" | "backlight", string>;
  /** Dimmers, switches and keypads in the project. */
  devices: number;
}

export interface ProjectSettings {
  project: string;
  location: ProjectLocation;
  /** Today's sunrise and sunset there (24-hour, the project's zone); null without a place or zone. */
  sun: { date: string; sunrise: string | null; sunset: string | null } | null;
  time_zone_known: boolean;
  kept: ProjectNotes;
  postcode_countries: string[];
  countries: { code: string; name: string }[];
}

/** A postcode from the built-in table. */
export interface PostcodePlace {
  country: string;
  country_name: string;
  postcode: string;
  place: string;
  region: string;
  latitude: number;
  longitude: number;
  time_zone: string;
}

/** A wallpaper rooms can use; `path` is what `set_room_wallpaper` takes. */
export interface WallpaperItem { label: string; name: string; path: string }
export interface Wallpapers { stock: WallpaperItem[]; custom: WallpaperItem[] }
/** What a room shows now: the image (a data URL) and its `current` setting. */
export interface RoomWallpaper { room: number; wallpaper: string | null; path: string | null; current: string | null }

/** A room's menus as the controller hands them to navigators (`room_live_menus`). */
export interface LiveMenus {
  room: number;
  menus: { kind: string; list: string | null; sources: { id: number; name: string | null; kind: string | null }[] }[];
}

export interface RoomNavigator {
  room: number;
  name: string;
  /** The whole room is hidden from navigators. */
  hidden: boolean;
  /** False when Director has never stored lists for this room (a new room). */
  stored: boolean;
  menus: NavigatorMenu[];
}

/** One of a room's favorites as the controller keeps it and an op carries it
 *  (crates/c4-project/src/navigator.rs `Favorite`). `id` is empty for one not stored yet. */
export interface FavoriteRef { id: string; room: number; path: string; menu?: string | null }
/** A favorite as `favorites` reads it: a name (the device's, or what it opens), its room's name and the device a pin opens. */
export interface Favorite extends FavoriteRef { name: string; room_name: string; item: number | null }
export interface Favorites { favorites: Favorite[]; /** Users who have favorites, for clearing one user's. */ users?: string[] }

/** One controller OS release a catalog offers (`os_updates`), and the devices it would update. */
export interface OsRelease { release: string; catalog: string; updates: string[] }
export interface OsUpdates {
  controller: { version: string };
  devices: { id: number; name: string; model: string; address: string; version: string; online: boolean; state: string }[];
  available: OsRelease[];
  target: { release: string; catalog: string; updates: { device: string; from: string; packages: { packages: number; bytes: number } | null }[] } | null;
  catalog_errors: string[];
}
export type OsDeviceKind = "controller" | "touch_screen" | "remote" | "other";
/** One device the Update Manager agent updates, as `os_update_status` reports it. */
export interface OsUpdateDevice {
  id: number; name: string; room: string | null; kind: OsDeviceKind; model: string; address: string; version: string;
  online: boolean; state: string; failed?: string; percent: number | null; step: { state: string; package: string } | null; controller: boolean;
}
export interface OsUpdateStatus {
  agent: number | null;
  /** Whether the agent answered this time (a Virtual Director answers nothing). */
  answered: boolean;
  state?: "unknown" | "idle" | "updating" | "pending" | null;
  windows?: boolean | null;
  restriction?: string | null;
  devices: OsUpdateDevice[];
  update_info?: { model: string; packages: number | null; bytes: number | null; target_version: string; count: number | null }[];
  retrieved?: Record<string, number>;
  downloaded?: { done: number; total: number } | null;
  updated?: { done: number; total: number } | null;
  messages?: string[];
  restarting?: boolean;
  finished?: boolean;
  firmware_note: string;
  note: string | null;
}
export interface OsUpdateCheck {
  release: string; answered: boolean; can_update?: boolean | null; status?: string;
  tests?: { kind: string; title: string; passed: boolean; message: string }[];
  disallowed_drivers?: { device: number | null; name: string; room: string; driver: string }[];
  note: string;
}
export type StartOsUpdateOutcome = Outcome & { messages?: string[]; started?: boolean; note?: string };

/** A Custom Buttons menu: a named screen of up to six buttons, in one room or every room (`room: null`). */
export interface ButtonMenu { room: number | null; name: string; buttons: string[] }
/** A menu as the agent lists it: its place (1-4) and each button's Press and Release events. */
export type CustomButtonMenu = ButtonMenu & {
  place: number; room_name: string | null;
  events: { id: number; name: string; slot: string; press_event: number; release_event: number }[];
};
/** The Custom Buttons agent (`custom_buttons`). `readable` is false when its menus couldn't be read. */
export interface CustomButtons {
  agent: { id: number; name: string } | null;
  menus: CustomButtonMenu[];
  readable: boolean;
  limits: { menus: number; buttons: number; name?: number };
}

/** A Control4 handheld remote openComposer draws (crates/c4-project/src/remote.rs `Model`). */
export type RemoteModel = "sr250" | "sr260" | "neeo" | "halo";
/** One of a room's own remotes and what an SR remote keeps in its state. */
export interface BoundRemote {
  id: number; name: string; driver: string | null; model: RemoteModel;
  /** `ShowDeviceList` lists the sources when Watch or Listen is pressed; otherwise the last one is picked. */
  settings: { button_behavior: string | null; discrete_volume_bar: boolean | null };
}
/** A Custom Buttons screen (the agent's GET_ALL_SCREENS); room 0 shows in every room. */
export interface ButtonScreen { id: number; room: number; name: string; buttons: { id: number; name: string }[] }
export interface RoomRemoteInfo {
  room: number;
  remotes: BoundRemote[];
  custom_buttons: { agent: { id: number; name: string } | null; screens: ButtonScreen[] };
}

/** What `copy_room_navigator` answers: an outcome, plus rooms with no stored menus to copy onto. */
export type CopyOutcome = Outcome & { skipped?: { id: number; name: string }[] };

// ---- the controller itself (crates/c4-sysman/src/sysinfo.rs, crates/opencomposer-core/src/system.rs) ------------------------

export interface SysMemory {
  total_kb: number; free_kb: number; available_kb: number; used_kb: number;
  buffers_kb: number; cached_kb: number; swap_total_kb: number; swap_free_kb: number;
}
export interface SysLoad { one: number; five: number; fifteen: number; running: number; tasks: number }
export interface SysProcess { pid: number; name: string; rss_kb: number; cpu: number; kernel: boolean }
/** Doctor's driver memory (crates/opencomposer-core/src/driver_memory.rs). */
export interface DriverMemoryGroup {
  name: string; drivers: number[]; bytes: number;
  /** Summed daily lows, one per `days` entry; null when none of its drivers has that day. */
  history: (number | null)[];
  share_of_drivers: number; share_of_controller: number | null;
}
export interface DriverMemoryReport {
  drivers: {
    id: number; name: string; bytes: number; daily: number | null; baseline: number[]; growing: boolean; last: number;
    lows: (number | null)[]; category: string; room: { id: number; name: string } | null;
  }[];
  /** End of each day's window (Unix seconds), oldest first. */
  days: number[];
  categories?: DriverMemoryGroup[];
  rooms?: DriverMemoryGroup[];
  controller_memory_bytes: number | null;
}
export interface ProcPoll { load: SysLoad | null; memory: SysMemory; processes: SysProcess[] }
export interface SysService { symptom?: string; restart_impact?: string; name: string; enabled: boolean; state: string }
export interface SysDisk { filesystem: string; mount: string; size_kb: number; used_kb: number; available_kb: number; network: boolean }
export interface SysInterface {
  name: string; mac: string | null; ipv4: string | null; netmask: string | null; ipv6: string[];
  up: boolean; running: boolean; loopback: boolean; mtu: number | null;
  rx_bytes: number; tx_bytes: number; rx_errors: number; tx_errors: number;
}
export interface SysSocket { proto: string; local_address: string; local_port: number; remote_address: string; remote_port: number; state: string }
export interface PsRow { pid: number; user: string; vsz_kb: number; state: string; command: string }
export interface SysPackage { name: string; version: string; arch: string; description: string }
export interface SysInfo {
  uname: string; disks: SysDisk[]; memory: SysMemory; interfaces: SysInterface[]; sockets: SysSocket[];
  hosts: string[]; processes: PsRow[]; packages: SysPackage[]; kernel: string; wireless: string;
}
export interface SysAbout {
  common_name: string; model: string | null; mac: string | null; uuid: string; service_tag: string;
  system_version: string; hostname: string; nameservers: string[]; director_host: boolean;
  date: string; time: string; timezone: string;
}
export interface SysOverview {
  about: SysAbout; load: SysLoad | null; memory: SysMemory; processes: number;
  most_memory: SysProcess[]; most_cpu: SysProcess[]; services: SysService[] | null;
  uname: string | null; disks: SysDisk[] | null; interfaces: SysInterface[] | null;
}
export interface SysLogger { logger: string; type: string; level: string; status: string; appender: string; destination: string }
export interface SysLogs { files: string[]; loggers: SysLogger[]; levels: string[] }
/** What the controller's system manager may be asked to do (crates/c4-sysman/src/lib.rs). */
export type SysmanAction =
  | { action: "start_service" | "stop_service" | "restart_service" | "pause_service" | "continue_service"; service: string }
  | { action: "sync_time" }
  | { action: "set_timezone"; timezone: string }
  | { action: "reboot" };
/** "Report a bug": the anonymized diagnostics and what goes in the issue's fields. */
export interface BugReport { text: string; version: string; os: string; controller: string | null; removed: [string, number][] }

/** A panic or window error from an earlier run, already anonymized (crates/opencomposer-core/src/crash.rs). */
export interface CrashRecord {
  id: string;
  at: string;
  source: "backend" | "ui";
  message: string;
  location: string | null;
  thread: string | null;
  version: string;
  os: string;
  /** Seen this many times before it was offered. */
  count: number;
  text: string;
  offered: boolean;
}

export interface ControllerLogEvent { id: number; lines: string[]; ended?: boolean; error?: string | null }

// ---- the controller's files and terminal (crates/c4-files, opencomposer-core files.rs, terminal.rs) ----

export type FileKind = "file" | "folder" | "link" | "other";

export interface FileEntry {
  name: string;
  path: string;
  kind: FileKind;
  size: number;
  /** Seconds since 1970. */
  modified: number;
  /** `rwxr-xr-x` */
  mode: string;
  owner: string;
  group: string;
  target?: string;
  target_kind?: FileKind;
}

export interface FileListing {
  path: string;
  entries: FileEntry[];
  /** How many there were, when more than 5000 were left out. */
  truncated_from?: number;
}

export interface FileText {
  path: string;
  size: number;
  text?: string;
  binary: boolean;
  truncated: boolean;
  note?: string;
}

/** What a change kept of what it replaced (undo puts it back). */
export type FileKept =
  | { kind: "nothing" }
  | { kind: "file"; copy: string; size: number }
  | { kind: "folder"; copy: string; size: number }
  | { kind: "link"; target: string };

export type FileChange =
  | { change: "write"; path: string; text?: string; from?: string; kept?: FileKept }
  | { change: "delete"; path: string; kept?: FileKept }
  | { change: "rename"; from: string; to: string }
  | { change: "new_folder"; path: string }
  | { change: "restore"; path: string; copy: FileKept; kept?: FileKept };

/** A change as the window asks for it. */
export type FileEdit =
  | { change: "write"; path: string; text: string }
  | { change: "upload"; from: string; to: string; name?: string }
  | { change: "delete"; path: string }
  | { change: "rename"; from: string; to: string }
  | { change: "new_folder"; path: string };

export interface FilePreview {
  path: string;
  /** What's there now, in a few words. */
  now: string;
  /** A unified diff, for text written over text or a new text file. */
  diff?: string;
}

export interface TerminalOpened {
  id: number;
  director: string;
  host: string;
}

/** `data` is base64. */
/** A terminal to a LAN device (crates/opencomposer-core/src/lan_terminal.rs). */
export type LanProtocol = "ssh" | "telnet";

export interface LanOpenArgs {
  host: string;
  port: number | null;
  protocol: LanProtocol;
  user: string | null;
  password: string | null;
  save: boolean;
  accept_host_key: string | null;
  confirmed: boolean;
}

export interface LanOpened {
  id: number;
  host: string;
  port: number;
  protocol: LanProtocol;
  /** `admin@10.0.0.2`, `telnet 10.0.0.9:23`, `root on Main House (192.168.1.25)`. */
  label: string;
  /** Set when the host is a saved site's controller. */
  controller: string | null;
  notes: string[];
}

export interface LanLogin {
  host: string;
  port: number;
  protocol: LanProtocol;
  user: string;
}

export interface TerminalOutputEvent {
  id: number;
  data: string;
}

export interface TerminalExitEvent {
  id: number;
  code: number | null;
  error: string | null;
}
