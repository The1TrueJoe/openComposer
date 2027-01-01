/** A stand-in backend for a plain browser (`npm run dev` outside Tauri).
 *
 *  It answers every command the real one does, from the fixture house in `fixtures.ts`, and
 *  emits the same events: proposals become approval cards and wait for a decision, approving
 *  one edits the fixture project and fires `project-changed`, the agent streams its replies.
 *  `?fresh` in the URL starts with no certificate and no Directors, to see onboarding. */

import type { FileChange, Channel, ChannelChange, LogSource, ZwaveAction, ConnectionRow, DriverDocs, LuaLine, ReportKind, MigrationArgs, MigrationOutcome, MigrationStep,
  AccessMode, Activity, Announcement, Approval, ProposalPlan, LoadPlanOutcome, BackupInfo, BatchReportRow, BatchRow, DriverFile, DriverUpdate, DriverUpdateCheck, SwapConn, SwapMapping, SwapOverride, SwapPlan, Change, CodeLineView, CodePart, CommandParam, Condition, Config, ConnectionDef, ControllerDriver,
  AuthRequest, ConversationInfo, DirectorInfo, Effort, McpGrant, Entry, Events, ItemDetail, ItemKind, ItemRef, LibraryDriver, McpStatus, Op, Outcome, Peer, Provider,
  RoomNavigator, SceneFile, SpeedTestEndpoint, TreeNode, UiContext, UpdateStatus, ReleaseNotes, CameraSetting, TakeoverCheck, TakeoverHealth, TakeoverStage, TakeoverStepStatus, ZigbeeDeviceRef, ZigbeeMesh, ZigbeeNode, ZigbeeOverview,
  FeedEntry,
  RenameRow, RenameRule, SettingGroup,
} from "../api/types";
import type { ActionName } from "../api/actions.gen";
import changelogText from "../../../CHANGELOG.md?raw";
import { version as appVersion } from "../../package.json";
import { splitContext } from "./agent.ts";
import { agentCatalog, agentDriver, exampleAgents, sceneCapture, agentView, customButtonMenus, applyAgentOp, macroProgramming, applySchedule, describeAgentOp, describeSchedule, isOtherAgentOp, peopleSchedules, predictAgentOp, predictSchedule, repeatText, timeText, timerCommand, timerProgramming } from "./mockAgents.ts";
import { rgbToHsv, roomSources, xyToKelvin, xyToRgb } from "./control.ts";
import { mockReport, type ReportCtx } from "./mockReports.ts";
import { mockMediaGrid } from "./mockMediaGrid.ts";
import { mockArtwork, mockCableChannels, mockPlaySteps, mockSourceContent, sourceFixture, SRC, type SourceCtx } from "./mockSources.ts";
import { migrationSteps, mockMigrationPlan, mockMigrationReport } from "./mockMigration.ts";
import { mockProposalPlan, summarize } from "./mockProposal.ts";
import { logStart, logStop, systemAct } from "./mockSystem.ts";
import { mockLibrary } from "./mockLibrary.ts";
import { filesAct, lanAct, terminalClose, terminalInput, terminalOpen } from "./mockFiles.ts";
import { speedAct, toolsAct, wifiAct } from "./mockTools.ts";
import { handover } from "./mockHandover.ts";
import { DRIVER_DEV_ACTIONS, driverDevAct } from "./mockDriverDev.ts";
import { CAMERA_ACTIONS, camerasAct } from "./mockCameras.ts";
import { PROJECT_ACTIONS, applyLocation, describeLocation, lightingOps, projectAct, projectChanges } from "./mockProject.ts";
import { repointCandidates, repointOps, repointPlan } from "./mockRepoint.ts";
import { feedAct } from "./mockFeed.ts";
import { DEFAULT_APPEARANCE, normalize as normalizeAppearance, stored as storedAppearance } from "./appearance.ts";
import {
  BACKUPS, DIRECTORS, DRIVERS, SDDP, ZIGBEE, agentApproval, historyApprovals, seedConversations, seedLibrary, seedProject, showcaseApproval,
  type MItem, type MProject,
} from "./fixtures";

// ---- events --------------------------------------------------------------------------------

type Handler = (payload: never) => void;
const listeners = new Map<string, Set<Handler>>();

function emit<K extends keyof Events>(event: K, payload: Events[K]) {
  // Cloned, so a component holding a payload never sees it change underneath it.
  for (const h of listeners.get(event) ?? []) (h as (p: Events[K]) => void)(structuredClone(payload));
}

export async function listen<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void): Promise<() => void> {
  const set = listeners.get(event) ?? new Set();
  set.add(handler as Handler);
  listeners.set(event, set);
  return () => set.delete(handler as Handler);
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = () => new Date().toISOString();
const fresh = typeof location !== "undefined" && new URLSearchParams(location.search).has("fresh");

// ---- state ---------------------------------------------------------------------------------

const project: MProject = seedProject();
const config: Config = {
  directors: fresh ? [] : structuredClone(DIRECTORS),
  active_director: fresh ? null : "d-main",
  mcp: { port: 7710, lan: true, token: "3f9a1c0e5d7b42a8c6e1f0b9d2a4c7e8f1a3b5c7d9e0f2a4" },
  // The real app keeps it in its config; here it lasts as long as this browser's copy.
  appearance: storedAppearance() ?? structuredClone(DEFAULT_APPEARANCE),
  agent: { provider: "claude", claude_path: null, codex_path: null, model: null },
  updates: { auto_check: true },
  reports: { dealer: "Northline Home Systems", contact: "(303) 555-0142 · service@northline.example", logo: null },
  driver_updates: { auto: false, every_hours: 24, last_run: null },
  service_status: true,
  // `?fresh` is a first launch: the setup opens.
  setup_done: !fresh,
};
const update: UpdateStatus = {
  current: "0.3.11", channel: "stable", supported: true, checking: false, installing: false,
  available: null, checked_at: null, error: null, download: null,
};
/** `?update`: the launch check finds a new version (later checks always do). `?whatsnew`: this
 *  launch follows an update from 0.3.10, so "What's new" opens. Notes are the real changelog's. */
const flags = typeof location !== "undefined" ? new URLSearchParams(location.search) : new URLSearchParams();
let updateChecks = 0;
let whatsNewShown = !flags.has("whatsnew");
function changelogSections(): ReleaseNotes[] {
  return changelogText.split(/^## /m).slice(1).map((sec) => {
    const [head, ...rest] = sec.split("\n");
    const [version, date] = head.split(/ — | - /);
    return { version: version.trim(), date: date?.trim() ?? null, notes: rest.join("\n").trim() };
  }).filter((r) => r.notes);
}
let identity = fresh
  ? { loaded: false, unlocked: true, label: null as string | null, fingerprint: null as string | null, error: null as string | null }
  : { loaded: true, unlocked: true, label: "client.pem (Example Integration)", fingerprint: "a4:9e:20:7c:1b:f3:58:d2:6a:0e", error: null };
const connected = new Set<string>(fresh ? [] : ["d-main"]);
const approvals: Approval[] = fresh ? [] : [showcaseApproval(), agentApproval(), ...historyApprovals()];
const waiting = new Map<string, (o: Outcome) => void>();
const conversations: ConversationInfo[] = fresh ? [] : seedConversations();
const activity: Activity[] = [];
const restorePoints: BackupInfo[] = [];
let seq = 0;
let nextId = 1000;
/** Driver files on the mock controller: everything the project uses, plus what gets installed. */
const installed = new Set([...project.items.values()].flatMap((i) => (i.driver ? [i.driver] : [])));
/** Driver files left on the controller with no device: the project check finds them. */
const leftover = new Set(["sonos_amp_v2.c4z", "lutron_caseta_old.c4z"]);
if (!fresh) installed.add(exampleAgents[0].filename);
let library: LibraryDriver[] = fresh ? [] : [...seedLibrary(), exampleAgents[1]];
/** browse_drivers and the download job, filling `library` as it goes. */
const online = mockLibrary(DRIVERS, () => library, (d) => {
  library = [...library.filter((x) => x.filename.toLowerCase() !== d.filename.toLowerCase()), d];
}, (j) => emit("driver-downloads", j));
/** MCP sign-ins: `?auth` in the URL has a client ask a few seconds after load. */
const authPending: AuthRequest[] = [];
/** The takeover CA, once generated or adopted (mock only). */
let takeoverCa: { label: string; cn: string } | null = null;
// The fixture controller was taken over before openComposer patched the broker's chain.
let brokerTrusted = false;
let brokerPending = false;
let grants: McpGrant[] = fresh ? [] : [
  { id: "g-1", client_name: "Claude Code", created: new Date(Date.now() - 6 * 86_400_000).toISOString(), last_used: new Date(Date.now() - 20 * 60_000).toISOString() },
];
if (typeof location !== "undefined" && new URLSearchParams(location.search).has("auth")) {
  setTimeout(() => {
    const req = { id: `auth-${Date.now().toString(36)}`, client_name: "Claude Code", redirect_uri: "http://localhost:53682/callback", host: "127.0.0.1:7710" };
    authPending.push(req);
    emit("mcp-auth", req);
    emit("attention", { kind: "mcp-auth", id: req.id, title: `${req.client_name} wants to connect to openComposer` });
  }, 2500);
}

/** A driver's web tab, standing in for the page openComposer would serve from its package. */
function tabPage(title: string, device: string): string {
  const html = `<!doctype html><meta charset="utf-8"><style>body{font:13px -apple-system,sans-serif;margin:0;padding:18px;color:#1d2129;background:#fff}`
    + `@media (prefers-color-scheme:dark){body{background:#1e1f24;color:#e7e9ee}}h1{font-size:15px;margin:0 0 10px}`
    + `.g{display:grid;grid-template-columns:repeat(3,72px);gap:8px}button{height:40px;border-radius:8px;border:1px solid #8884;background:transparent;color:inherit;font:inherit}</style>`
    + `<h1>${title}: ${device}</h1><p>The driver's own page (mock). In the app this is served by openComposer from the driver package.</p>`
    + `<div class="g">${["Power", "Up", "Menu", "Left", "OK", "Right", "Back", "Down", "Home"].map((b) => `<button>${b}</button>`).join("")}</div>`;
  return `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
}

/** What the window last said it shows (`set_ui_context`); the mock agent reads it. */
let uiContext: UiContext | null = null;

function mcpStatus(): McpStatus {
  return { listening: true, url: `http://${config.mcp.lan ? "192.168.1.25" : "127.0.0.1"}:${config.mcp.port}/mcp`, lan: config.mcp.lan, error: null,
    port: config.mcp.port };
}

function info(id: string): DirectorInfo {
  const d = config.directors.find((x) => x.id === id)!;
  return {
    host: d.host, name: d.name, uuid: `c4-${id}`, device_id: 44, version: "3.4.3.741215", verified_version: true,
    server_fingerprint: d.fingerprint ?? "5f:1c:9a:e2:44:0b:8d:37",
  };
}

function log(source: string, tool: string, summary: string, ok = true, ms = 40 + Math.round(Math.random() * 300)) {
  const a: Activity = { seq: seq++, at: now(), source, tool, summary, ok, ms };
  activity.push(a);
  emit("activity", a);
}

for (const [i, [tool, summary]] of ([
  ["project_overview", ""], ["get_item", "id=22"], ["list_connections", "class=HDMI"], ["get_item", "id=44"],
  ["search_drivers", "text=lg oled"], ["propose_changes", "2 ops"], ["discover_sddp", "4s"], ["zigbee", "nodes"],
] as const).entries()) {
  if (!fresh) activity.push({ seq: seq++, at: new Date(Date.now() - (60 - i * 6) * 60_000).toISOString(),
    source: i % 3 ? "MCP client" : "In-app agent", tool, summary, ok: tool !== "zigbee", ms: 30 + i * 47 });
}

// A real MCP client reads in bursts; keep the Activity tab alive the same way.
if (!fresh) {
  setInterval(() => {
    const tools = [["project_overview", ""], ["get_item", "id=20"], ["find_items", "query=kitchen"], ["get_programming", "device=32"]];
    const [tool, summary] = tools[Math.floor(Math.random() * tools.length)];
    log("MCP client", tool, summary);
  }, 20_000);
}

// ---- Zigbee (mirrors crates/opencomposer-core/src/zigbee_status.rs) ------------------------------------------

/** Nodes an approved remove_node took off the mesh, and meshes opened for pairing. */
const zigbeeRemoved = new Set<string>();
const zigbeeJoinOpen = new Map<number, number>();

type ZNodeSeed = { eui: string; product: string; online: boolean; rssi: number; routeFailures: number; reboots: number; battery?: number };

function zigbeeNode(z: ZNodeSeed, zap: string): ZigbeeNode {
  const binding = project.network.find((n) => n.address_type === 3 && n.address.toLowerCase() === z.eui);
  const device: ZigbeeDeviceRef | null = binding
    ? { id: binding.device, name: item(binding.device).name, room: ancestors(binding.device).find((a) => a.kind === "room")?.name ?? null, binding: binding.binding }
    : null;
  const hours = 286.8;
  const reasons = [
    ...(!z.online ? ["offline"] : []),
    ...(z.rssi <= -80 ? [`weak signal (${z.rssi} dBm)`] : []),
    ...(z.routeFailures / hours >= 1 ? [`${(z.routeFailures / hours).toFixed(2)} route failures an hour`] : []),
  ];
  return {
    eui: z.eui, short_address: `0x${(parseInt(z.eui.slice(-4), 16) ^ 0x5a5a).toString(16).padStart(4, "0")}`, product: z.product,
    firmware: "03.26.17", online: z.online, device_type: z.battery != null ? "end device" : "type 1", label: null, channel: null,
    rssi: z.rssi, rx_lqi: Math.max(0, 255 + z.rssi * 2), battery: z.battery ?? null, signal_strength: z.rssi > -60 ? 4 : z.rssi > -75 ? 3 : 1,
    awake: false, max_hops: 1, zap, last_contact: Math.floor(Date.now() / 1000) - (z.online ? 40 : 86_400 * 3), boot_count: 176, reboots: z.reboots,
    counters_since: "2026-12-01 17:41:08", ap_poll_interval: 300, parent_poll_interval: 0, accepted_packet_failures: 0,
    accepted_packet_successes: 16_999, packet_delivery_failures: 406, packet_delivery_successes: 16_543, inbound_unicast: 23_680,
    inbound_multicast: 285, outbound_packets: 16_949, source_route_failures: z.routeFailures, many_to_one_route_failures: 0, pending_queue: 0,
    inflight_queue: 0, updating: false, update_percentage: 0, update_failed: false, accepted_failures_per_hour: 0,
    route_failures_per_hour: Math.round((z.routeFailures / hours) * 100) / 100, reboots_per_day: Math.round((z.reboots * 24 / hours) * 100) / 100,
    recent_reboots_per_day: Math.round((z.reboots / 7) * 100) / 100,
    health: !z.online ? "critical" : reasons.length ? "warning" : "healthy", health_reasons: reasons, device,
  };
}

function zigbeeMesh(server: number, name: string, room: string, channel: number, pan: string, zap: string, ip: string, seeds: ZNodeSeed[]): ZigbeeMesh {
  return {
    server, name, room, server_state: "Running", zap_state: "Running", zap_enabled: true, zap_coordinator: true,
    version: "3.4.3.741215-res", started: 1_796_146_868, status: 1, status_text: "Mesh up", channel, pan_id: pan,
    extended_pan_id: `0x${zap.split("").reverse().join("")}`,
    zaps: [{ eui: zap, address: `${ip}:7910`, channel, pan_id: pan, extended_pan_id: null, coordinator: true, configure_as_coordinator: true,
      status: 1, status_text: "Mesh up", short_address: "0x0000", tx_power: 3, stack_version: 18_208, protocol_version: 4, stack_id: 2,
      started: 1_796_164_880, no_buffer_count: 0, rollover_count: 0, device: { id: server, name, room, binding: null } }],
    nodes: seeds.filter((z) => !zigbeeRemoved.has(z.eui)).map((z) => zigbeeNode(z, zap)),
    errors: [],
  };
}

function zigbeeOverview(server?: number): ZigbeeOverview {
  const meshes = [
    zigbeeMesh(44, item(44).name, "Theater", 25, "0x4c2f", "000fff0000f7a3d1", "192.168.1.30", [
      { eui: "000fff0000a1b2c3", product: "c4:control4_light:LDZ-101", online: true, rssi: -48, routeFailures: 12, reboots: 1 },
      { eui: "000fff0000a1b2d4", product: "c4:control4_keypad:KPZ-6B1", online: true, rssi: -57, routeFailures: 40, reboots: 2 },
      { eui: "000fff0000c90011", product: "c4:control4_light:LSZ-101", online: true, rssi: -84, routeFailures: 420, reboots: 3 },
      { eui: "000fff0000c90012", product: "c4:control4_sr250:C4-SR250", online: false, rssi: -88, routeFailures: 0, reboots: 0, battery: 15 },
    ]),
    zigbeeMesh(1005, "Pool House EA-1", "Pool House", 20, "0x91d3", "000fff00008a71b2", "192.168.1.31", [
      { eui: "000fff000042181a", product: "c4:control4_sr250b:C4-SR250B", online: true, rssi: -61, routeFailures: 8, reboots: 4, battery: 90 },
    ]),
  ].filter((m) => server == null || m.server === server);
  const nodes = meshes.flatMap((m) => m.nodes);
  const count = (h: string) => nodes.filter((n) => n.health === h).length;
  const warnings = Object.keys(Object.fromEntries(zigbeeJoinOpen)).length
    ? [...zigbeeJoinOpen].filter(([, s]) => s > 0).map(([id]) => `The mesh on ${id === 44 ? item(44).name : `#${id}`} is open for pairing.`)
    : [];
  return {
    meshes,
    summary: { meshes: meshes.length, nodes: nodes.length, identified: nodes.filter((n) => n.device).length, online: nodes.filter((n) => n.online).length,
      healthy: count("healthy"), warning: count("warning"), critical: count("critical") },
    not_on_any_mesh: project.network
      .filter((n) => n.address_type === 3 && !nodes.some((z) => z.eui === n.address.toLowerCase()))
      .map((n) => ({ device: { id: n.device, name: item(n.device).name, room: ancestors(n.device).find((a) => a.kind === "room")?.name ?? null, binding: n.binding },
        address: n.address, product: n.search_type })),
    warnings,
  };
}

// ---- project views (mirror crates/opencomposer-core/src/views.rs) -------------------------------------------------

function item(id: number): MItem {
  const it = project.items.get(id);
  if (!it) throw `no item #${id} in this project`;
  return it;
}

function ancestors(id: number): MItem[] {
  const out: MItem[] = [];
  for (let p = project.items.get(id)?.parent ?? null; p != null; p = project.items.get(p)?.parent ?? null) {
    const it = project.items.get(p);
    if (!it) break;
    if (it.kind !== "project") out.unshift(it);
  }
  return out;
}

const path = (id: number) => [...ancestors(id).map((a) => a.name), item(id).name].join(" › ");
const roomOf = (id: number) => (item(id).kind === "room" ? item(id) : [...ancestors(id)].reverse().find((a) => a.kind === "room"));
const short = (id: number) => {
  const it = project.items.get(id);
  return it ? { id, name: it.name, kind: it.kind, driver: it.driver } : { id, name: `#${id}` };
};

// ---- renaming many (mirrors crates/opencomposer-core/src/rename.rs) ------------------------------

const SEPS = /^[\s\-–:_·|,]+/;
function stripRoom(name: string, room: string): string | null {
  const r = room.trim();
  if (!r || name.slice(0, r.length).toLowerCase() !== r.toLowerCase()) return null;
  const rest = name.slice(r.length);
  if (rest && !SEPS.test(rest)) return null;
  return rest.replace(SEPS, "");
}
const tidyName = (s: string) => s.split(/\s+/).filter(Boolean).join(" ");

function mockRenames(items: number[] = [], room: number | undefined, rule: RenameRule): RenameRow[] {
  const ids = [...new Set(items)];
  if (room != null) for (const c of item(room).children) if (item(c).kind === "device" && !ids.includes(c)) ids.push(c);
  if (!ids.length) throw "Choose the items to rename, or a room.";
  return ids.map((id) => {
    const it = item(id);
    const roomName = it.kind === "room" ? null : roomOf(id)?.name ?? null;
    const row = (next: string | null, skipped?: string): RenameRow =>
      ({ item: id, id, room: roomName, old: it.name, new: next ?? it.name, ...(skipped || next === it.name ? { skipped: skipped ?? "Stays the same" } : {}) });
    if (rule.type !== "replace" && it.kind !== "device") return row(null, "Only devices take their room's name");
    if (rule.type === "add_room") {
      if (!roomName) return row(null, "Not in a room");
      return stripRoom(it.name, roomName) != null ? row(null, "Starts with the room's name already") : row(tidyName(`${roomName} ${it.name}`));
    }
    if (rule.type === "remove_room") {
      if (!roomName) return row(null, "Not in a room");
      const rest = stripRoom(it.name, roomName);
      return rest == null ? row(null, "Doesn't start with the room's name") : !rest.trim() ? row(null, "Nothing would be left of the name") : row(tidyName(rest));
    }
    if (!rule.find) return row(null, "Say what to find");
    const re = new RegExp(rule.find.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), rule.match_case ? "g" : "gi");
    const next = tidyName(it.name.replace(re, () => rule.with ?? ""));
    return next ? row(next) : row(null, "Nothing would be left of the name");
  });
}

// ---- copying settings (mirrors crates/opencomposer-core/src/copy_settings.rs) -------------------

const COPY_DENY = new Set(["address", "ip", "host", "hostname", "port", "mac", "serial", "url", "uri", "user", "username", "login", "account", "id", "uuid",
  "zigbee", "zwave", "network", "debug", "log", "logging", "trace", "version", "firmware", "driver", "name", "email", "location",
  "latitude", "longitude", "timezone", "ssid", "channel", "pan", "eui", "status", "model",
  "room", "device", "section", "number", "index", "floor", "zone", "area", "label", "title", "node", "house", "building", "site"]);
const GROUP_LABEL: Record<SettingGroup, string> = { led_colors: "LED colours", button_colors: "Button colours", rates: "Ramp and click rates", levels: "Levels", other: "Other settings" };
function settingGroup(name: string): SettingGroup | null {
  if (/password|passcode|passphrase|secret|token|api ?key|pin code|private key/i.test(name)) return null;
  const w = name.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
  const has = (l: string[]) => w.some((x) => l.includes(x));
  if (w.some((x) => COPY_DENY.has(x))) return null;
  if (has(["led", "leds", "color", "colour", "colors", "colours", "backlight"])) return "led_colors";
  if (has(["rate", "rates", "ramp", "click", "hold", "fade", "delay", "time", "timeout", "duration", "speed"])) return "rates";
  if (has(["level", "levels", "preset", "trim", "min", "minimum", "max", "maximum", "brightness", "dim", "dimming", "low", "high"])) return "levels";
  return "other";
}

function mockCopySettings(from: number, to: number[], groups: SettingGroup[]) {
  const props = (id: number) => itemDetail(id).properties.filter((x) => !x.readonly).flatMap((x) => {
    const g = settingGroup(x.name);
    return g ? [{ group: g, name: x.name, value: String(x.value ?? "") }] : [];
  });
  const mine = props(from);
  const want = (g: SettingGroup) => (groups.length ? groups.includes(g) : g !== "other");
  const ops: Op[] = [];
  const targets = to.map((t) => {
    const base = { device: t, name: item(t).name, room: roomOf(t)?.name ?? null, changes: [] as { group: SettingGroup; name: string; from: string; to: string }[] };
    if (t === from) return { ...base, skipped: "It's the one being copied from" };
    if ((item(t).driver ?? "").toLowerCase() !== (item(from).driver ?? "").toLowerCase()) return { ...base, skipped: "Runs a different driver" };
    const theirs = props(t);
    for (const s of mine) {
      if (!want(s.group)) continue;
      const now = theirs.find((x) => x.name === s.name);
      if (now && now.value !== s.value) {
        base.changes.push({ group: s.group, name: s.name, from: now.value, to: s.value });
        ops.push({ op: "set_property", device: t, name: s.name, value: s.value });
      }
    }
    return base.changes.length ? base : { ...base, skipped: "Matches already" };
  });
  const offered = (Object.keys(GROUP_LABEL) as SettingGroup[]).flatMap((g) => {
    const settings = mine.filter((s) => s.group === g).map((s) => s.name);
    return settings.length ? [{ group: g, label: GROUP_LABEL[g], settings }] : [];
  });
  const changing = targets.filter((t) => !("skipped" in t)).length;
  return { ops, preview: { from: { id: from, name: item(from).name }, groups: offered, targets, changing } };
}

// ---- a room's navigator menus ------------------------------------------------------------------

/** Which menu a proxy belongs in, by its proxy file (the fixture has no stored room lists). */
const MENU_OF: [RegExp, string[]][] = [
  [/^(tv|dvd|tuner|satellite|cable|uibutton)/, ["OrderedWatchList"]],
  [/^media_player/, ["OrderedWatchList", "OrderedListenList"]],
  [/^receiver/, ["OrderedListenList"]],
  [/^light/, ["OrderedLightList"]],
  [/^thermostat/, ["OrderedComfortList"]],
  [/^(lock|security|contact)/, ["OrderedSecurityList"]],
  [/^camera/, ["OrderedCameraList"]],
  [/^blind/, ["OrderedBlindList"]],
];
const MENU_LABELS: [string, string][] = [
  ["OrderedWatchList", "Watch"], ["OrderedListenList", "Listen"], ["OrderedLightList", "Lights"], ["OrderedLightSceneList", "Lighting scenes"],
  ["OrderedComfortList", "Comfort"], ["OrderedSecurityList", "Security"], ["OrderedCameraList", "Cameras"], ["OrderedBlindList", "Shades"],
  ["OrderedContactRelayList", "Contacts & relays"], ["OrderedPoolList", "Pool & spa"], ["OrderedMovieList", "Movies"], ["OrderedMusicList", "Music"],
  ["OrderedTVList", "TV"], ["OrderedRadioList", "Radio"],
];
/** `room:list:device` → hidden, once someone changes it. */
const menuOverrides = new Map<string, boolean>();
/** `room:list` → device ids in the order set by hand (none in the fixture: the backend refuses
 *  a new order until it is captured, so this stays as Director would have it). */
const menuOrders = new Map<string, number[]>();

/** What the source-content fixture reads from the project (lib/mockSources.ts). */
function sourceCtx(): SourceCtx {
  return {
    items: project.items,
    bindings: project.bindings,
    entries: (room) => navigatorOf(room).menus
      .filter((m) => m.list === "OrderedWatchList" || m.list === "OrderedListenList")
      .flatMap((m) => m.entries.filter((e) => !e.hidden).map((e) => [m.list === "OrderedWatchList" ? "watch" : "listen", e.id] as ["watch" | "listen", number])),
    channels: (id) => (id === SRC.cableProxy ? mockCableChannels() : MOCK_TUNERS.has(owner(id)) ? sortedChannels(owner(id)) : null),
  };
}

function navigatorOf(room: number): RoomNavigator {
  const r = item(room);
  if (r.kind !== "room") throw `#${room} isn't a room in this project`;
  const proxies = [...project.items.values()].filter((i) => i.kind === "proxy" && i.driver);
  const menus = MENU_LABELS.map(([list, label]) => {
    const entries = proxies
      .filter((p) => MENU_OF.some(([re, lists]) => re.test(p.driver!) && lists.includes(list)))
      .map((p) => {
        const home = roomOf(p.id);
        // Like Director's defaults: a room offers its own devices and hides everyone else's.
        const hidden = menuOverrides.get(`${room}:${list}:${p.id}`) ?? home?.id !== room;
        const order = menuOrders.get(`${room}:${list}`)?.indexOf(p.id) ?? -1;
        return { id: p.id, name: p.name, kind: p.kind, driver: p.driver, room: home?.name ?? null, room_id: home?.id ?? null, hidden, order: order < 0 ? null : order };
      })
      // Hand-ordered first, the rest by name, as navigators list them.
      .sort((a, b) => (a.order ?? Infinity) - (b.order ?? Infinity) || a.name.localeCompare(b.name));
    return { list, label, entries };
  });
  return { room, name: r.name, hidden: false, stored: true, menus };
}

/** Stock wallpapers: a name and two colours for a painted gradient. */
const STOCK_WALLPAPERS: [string, string, string][] = [
  ["3.0-a-dusk.jpg", "#1d2b53", "#f29e6d"], ["3.0-c-slate.jpg", "#1b1d22", "#3a3f48"], ["3.0-d-seaglass.jpg", "#1f6f6a", "#9be0d0"],
  ["3.0-g-bananas.jpg", "#2f4d1f", "#e8d36a"], ["3.0-h-lagoon.jpg", "#05385a", "#3fc1c9"], ["3.0-l-ginkgo.jpg", "#3d4a1c", "#d8c25a"],
  ["3.0-s-californiasunset.jpg", "#3a1c4a", "#ff8a5c"], ["3.0-t-rust.jpg", "#3b1a0e", "#b5562a"],
];
const customWallpapers = new Map<string, string>();
const roomWallpapers = new Map<number, string | null>([[10, "/media/wallpaper/onscreen/default/3.0-a-dusk.jpg"]]);
/** The mock camera proxy's GET_PROPERTIES, by setting name (`set_camera_setting` writes here). */
const cameraProps: Record<string, string> = {
  address: "192.168.1.107", http_port: "80", https_port: "443", rtsp_port: "554", use_https: "False", publicly_accessible: "False",
  snapshot_refresh_rate: "60", authentication_required: "True", authentication_type: "BASIC", username: "viewer", password: "fixture-pass",
  aspect_ratio: "16x9",
};
const CAMERA_LABELS: Record<string, string> = {
  address: "address", http_port: "HTTP port", https_port: "HTTPS port", rtsp_port: "RTSP port", snapshot_refresh_rate: "snapshot refresh rate",
  publicly_accessible: "publicly accessible", use_https: "use HTTPS", authentication_required: "authentication required",
  authentication_type: "authentication type", username: "username", password: "password", aspect_ratio: "aspect ratio",
};
const wallpaperLabel = (path: string) => {
  const file = path.split("/").pop() ?? path, m = /^3\.0-[a-z]-(.+)\.\w+$/.exec(file);
  return m ? m[1] : file;
};
function wallpaperImage(path: string): string {
  const file = path.split("/").pop() ?? "";
  if (path.includes("/custom/")) return customWallpapers.get(file) ?? WALLPAPER;
  if (file === "3.0-a-dusk.jpg") return WALLPAPER;
  const [, a, b] = STOCK_WALLPAPERS.find(([n]) => n === file) ?? ["", "#222", "#555"];
  return `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient></defs><rect width="1920" height="1080" fill="url(#g)"/><circle cx="1500" cy="300" r="380" fill="#fff" opacity=".07"/></svg>`)}`;
}

/** A painted dusk sky for the Living Room, so the preview shows a wallpaper; others have none. */
const LOGO = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 48"><rect x="2" y="6" width="36" height="36" rx="6" fill="#1f4e79"/>`
  + `<path d="M11 32V16l9 9 9-9v16" fill="none" stroke="#fff" stroke-width="3.2" stroke-linejoin="round"/>`
  + `<text x="48" y="31" font-family="Helvetica, Arial, sans-serif" font-size="17" font-weight="700" fill="#1f4e79">NORTHLINE</text></svg>`;
const WALLPAPER = `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 800">
<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1d2b53"/><stop offset=".55" stop-color="#7e4a8c"/><stop offset="1" stop-color="#f29e6d"/></linearGradient></defs>
<rect width="1280" height="800" fill="url(#s)"/><circle cx="930" cy="560" r="120" fill="#ffd9a0" opacity=".85"/>
<path d="M0 620 L180 520 L330 600 L520 470 L720 590 L900 500 L1080 610 L1280 540 L1280 800 L0 800Z" fill="#2a1f3d"/>
<path d="M0 700 L240 640 L460 690 L700 620 L960 690 L1280 640 L1280 800 L0 800Z" fill="#160f24"/></svg>`)}`;

function connectionRows(device: number | null, cls?: string, unconnectedOnly = false): ConnectionRow[] {
  const rows: ConnectionRow[] = [];
  for (const id of project.catalog.keys()) {
    const it = project.items.get(id);
    if (!it) continue;
    if (device != null && device !== id && it.parent !== device) continue;
    for (const c of connectionsOf(id)) {
      if (unconnectedOnly && c.connected_to.length) continue;
      if (cls && !c.classes.includes(cls)) continue;
      rows.push({ device: { id, name: it.name, room: roomOf(id)?.name ?? null }, connection: c });
    }
  }
  return rows;
}

function itemRef(id: number): ItemRef {
  const it = item(id);
  const kind: ItemKind = it.kind === "item" ? { other: 0 } : it.kind;
  return { id, name: it.name, item_kind: kind, location: ancestors(id).map((a) => a.name) };
}

function tree(id: number): TreeNode {
  const it = item(id);
  return { id, name: it.name, kind: it.kind, driver: it.driver, children: it.children.map(tree) };
}

function connectionName(device: number, binding: number) {
  return project.catalog.get(device)?.connections.find((c) => c.id === binding)?.name ?? null;
}

function connectionsOf(id: number): ConnectionDef[] {
  const dev = project.catalog.get(id);
  if (!dev) return [];
  return dev.connections.map((c) => {
    const peers: Peer[] = [];
    for (const b of project.bindings) {
      if (b.consumer_device === id && b.consumer_binding === c.id) {
        peers.push({ device: short(b.provider_device), binding: b.provider_binding, connection: connectionName(b.provider_device, b.provider_binding), classes: b.classes });
      } else if (b.provider_device === id && b.provider_binding === c.id) {
        peers.push({ device: short(b.consumer_device), binding: b.consumer_binding, connection: b.consumer_name, classes: b.classes });
      }
    }
    return { id: c.id, name: c.name, role: c.consumer ? "input" : "output", classes: c.classes, connected_to: peers };
  });
}

const SENSITIVE = ["password", "passcode", "passphrase", "secret", "token", "api key", "apikey", "pin code", "private key"];
const masked = (name: string, value: string) =>
  SENSITIVE.some((s) => name.toLowerCase().includes(s)) && value ? "••••••" : value;

function itemDetail(id: number): ItemDetail {
  const it = item(id);
  const dev = project.catalog.get(id);
  const timer = it.driver?.includes("agent_timer") ? timerProgramming() : it.driver?.includes("agent_macros") ? macroProgramming() : null;
  const properties = dev?.properties.length
    ? dev.properties.map((d) => ({
        name: d.name, value: masked(d.name, it.properties[d.name] ?? d.default ?? ""), type: d.prop_type,
        readonly: !!d.readonly, options: d.items ?? [], min: d.minimum ?? null, max: d.maximum ?? null,
      }))
    : Object.entries(it.properties).map(([name, value]) => ({ name, value: masked(name, value) }));
  return {
    id, name: it.name, kind: it.kind, path: path(id), room: roomOf(id)?.name ?? null, driver: it.driver,
    device: dev ? { manufacturer: dev.manufacturer, model: dev.model, driver_name: dev.driver_name, version: dev.version,
      control_method: dev.control_method, search_type: dev.search_type, proxies: dev.proxies, capabilities: CAPS.get(id) ?? null } : null,
    properties,
    actions: dev ? dev.actions.map(([name, command]) => ({ name, command })) : null,
    connections: connectionsOf(id),
    network: project.network.filter((n) => n.device === id),
    network_connections: project.network.some((n) => n.device === id) ? [{ id: 6001, name: "IP Connection", classes: ["TCP"] }] : [],
    variables: project.variables.filter((v) => v.device === id),
    events: (timer?.events ?? Object.entries(dev?.events ?? {}).map(([eid, name]) => ({ id: Number(eid), name })))
      .map((e) => ({ ...e, programming: project.programming.get(`${id}:${e.id}`) ?? [] })),
    commands: timer?.commands ?? (dev ? dev.commands ?? [] : null),
    conditionals: dev ? dev.conditionals ?? [] : null,
    channels: MOCK_TUNERS.has(id) ? { device: id, search_type: "FM", kind: "audio" } : null,
    children: it.children.map((c) => ({ ...short(c), kind: item(c).kind, driver: item(c).driver, connections: connectionsOf(c) })),
  };
}

/** Composer's diagnostics ignore list, as the mock project holds it. */
let diagnosticsIgnored: number[] = [];

// ---- media channels ----------------------------------------------------------------------------

/** The receiver's FM tuner keeps a channel list in the media database, as a real one would. */
const MOCK_TUNERS = new Map<number, Channel[]>([[22, [
  { id: 1, device: 22, kind: "audio", name: "KQED", channel: "88.5", genre: "News", description: "Public radio", audio_only: true },
  { id: 2, device: 22, kind: "audio", name: "KFOG", channel: "104.5", genre: "Rock", description: "", audio_only: true },
  { id: 3, device: 22, kind: "audio", name: "KDFC", channel: "90.3", genre: "Classical", description: "", audio_only: true },
]], [42, [
  { id: 4, device: 42, kind: "audio", name: "KQED", channel: "88.5", genre: "News", description: "Public radio", audio_only: true },
  { id: 5, device: 42, kind: "audio", name: "KCSM", channel: "91.1", genre: "Jazz", description: "", audio_only: true },
  { id: 6, device: 42, kind: "audio", name: "KALW", channel: "91.7", genre: "Talk", description: "", audio_only: true },
  { id: 7, device: 42, kind: "audio", name: "KSAN", channel: "107.7", genre: "Rock", description: "", audio_only: true },
]]]);
let nextMediaId = 8;
const channelNumber = (c: string) => c.split(/[.-]/).map((p) => Number(p) || 0);
function sortedChannels(device: number): Channel[] {
  return [...(MOCK_TUNERS.get(device) ?? [])].sort((a, b) => {
    const [x, y] = [channelNumber(a.channel), channelNumber(b.channel)];
    for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
    return a.name.localeCompare(b.name);
  });
}
function describeChannel(device: number, c: ChannelChange): string {
  const what = c.kind === "audio" ? "station" : "channel";
  const name = `“${item(device).name}”`;
  const was = (MOCK_TUNERS.get(device) ?? []).find((x) => "id" in c && x.id === c.id);
  switch (c.action) {
    case "add": return `Add ${what} ${c.channel.channel} “${c.channel.name}” to ${name}`;
    case "modify": return was ? `Change ${what} ${was.channel} “${was.name}” on ${name} to ${c.channel.channel} “${c.channel.name}”` : `Change ${what} #${c.id} on ${name}`;
    case "remove": return was ? `Delete ${what} ${was.channel} “${was.name}” from ${name}` : `Delete ${what} #${c.id} from ${name}`;
  }
}
function applyChannel(device: number, c: ChannelChange) {
  const list = MOCK_TUNERS.get(device);
  if (!list) throw `#${device} keeps no channel list`;
  const spec = "channel" in c ? c.channel : null;
  if (spec && list.some((x) => x.id !== ("id" in c ? c.id : -1) && x.name.toLowerCase() === spec.name.trim().toLowerCase() && x.channel === spec.channel.trim())) {
    throw `this tuner already has “${spec.name}” on ${spec.channel}`;
  }
  const row = (id: number, s: NonNullable<typeof spec>): Channel =>
    ({ id, device, kind: c.kind, name: s.name.trim(), channel: s.channel.trim(), genre: s.genre ?? "", description: s.description ?? "", audio_only: c.kind === "audio" });
  if (c.action === "add") return void list.push(row(nextMediaId++, c.channel));
  const at = list.findIndex((x) => x.id === c.id);
  if (at < 0) throw `this tuner has no channel #${c.id}; read its list again`;
  if (c.action === "modify") list.splice(at, 1, row(c.id, c.channel));
  else list.splice(at, 1);
}

// ---- proposals ---------------------------------------------------------------------------------

function describeFile(c: FileChange): string {
  switch (c.change) {
    case "write": return c.from ? `Upload ${c.from.split(/[\\/]/).pop()} to ${c.path}` : `Save ${c.path} on the controller`;
    case "delete": return `Delete ${c.path} from the controller (openComposer keeps a copy to put back)`;
    case "rename": return `Rename ${c.from} to ${c.to} on the controller`;
    case "new_folder": return `Create the folder ${c.path} on the controller`;
    case "restore": return `Put ${c.path} back on the controller from openComposer's copy`;
  }
}

/** What an op will do, as the backend would show it. Good enough for a preview. */
function describe(op: Op): string {
  const n = (id: number) => `“${project.items.get(id)?.name ?? `#${id}`}”`;
  switch (op.op) {
    case "add_device": return `Add “${op.name}” (${op.driver}) to ${n(op.room)}`;
    case "add_room": return `Add room “${op.name}” to ${n(op.floor)}`;
    case "add_location": return `Add ${op.kind} “${op.name}” to ${n(op.parent)}`;
    case "add_agent": return `Add the ${op.kind.replace(/_/g, " ")} agent “${op.name}” to the project`;
    case "add_driver_agent": return `Add “${op.name}” (${op.driver}) as a project agent`;
    case "remove_item": return `Remove ${project.items.get(op.id)?.kind ?? "item"} ${n(op.id)}`;
    case "rename_item": return `Rename ${n(op.id)} to “${op.name}”`;
    case "move_item": return `Move ${n(op.id)} to ${n(op.parent)}`;
    case "add_connection": return `Connect ${n(op.provider_device)} #${op.provider_binding} → ${n(op.consumer_device)} #${op.consumer_binding} (${op.class})`;
    case "remove_connection": return `Disconnect ${n(op.consumer_device)} #${op.consumer_binding} (${op.class})`;
    case "add_network_binding": return `Identify ${op.device === 0 ? "the new device" : n(op.device)} as ${op.search_type} at ${op.address}`;
    case "remove_network_binding": return `Remove network identity of ${n(op.device)}`;
    case "set_property": return `Set ${n(op.device)} property “${op.name}” to “${masked(op.name, op.value)}”`;
    case "add_wallpaper": return `Add wallpaper ${op.name} to the controller`;
    case "remove_wallpaper": return `Delete wallpaper ${op.name} from the controller`;
    case "set_room_wallpaper": return op.wallpaper ? `Show wallpaper ${wallpaperLabel(op.wallpaper)} in ${n(op.room)}` : `Clear the wallpaper of ${n(op.room)}`;
    case "set_project_location": return describeLocation(op);
    case "set_camera_setting": return op.setting === "password" ? `Change the camera password of ${n(op.camera)}`
      : `Set the camera ${CAMERA_LABELS[op.setting]} of ${n(op.camera)} to ${op.value}${op.before != null ? ` (was ${op.before})` : ""}`;
    case "set_room_visibility": {
      const label = MENU_LABELS.find(([k]) => k === op.list)?.[1] ?? op.list;
      const [verb, prep] = op.hidden ? ["Hide", "from"] : ["Show", "in"];
      return op.list === "ALL" ? `${verb} ${n(op.device)} ${prep} every menu in ${n(op.room)}` : `${verb} ${n(op.device)} ${prep} the ${label} menu of ${n(op.room)}`;
    }
    case "install_driver": return `Install driver file ${op.filename} from ${op.source}`;
    case "update_driver": return `Update driver ${op.filename} from ${op.source}${op.restart ? "; Director will restart" : ""}`;
    case "remove_driver_file": return `Delete driver file ${op.filename} from the controller`;
    case "start_os_update": return `Update ${op.changes.length ? op.changes.join(", ") : "devices"} to OS ${op.release}; they restart`;
    case "zwave_control": return `Z-Wave ${op.action.zwave.replace(/_/g, " ")}${"operation" in op.action ? ` (${op.action.operation})` : ""} (untested)`;
    case "reset_zigbee_counters": return `Reset the Zigbee node health counters on ${item(op.server).name} (untested)`;
    case "set_diagnostics_ignored": return op.devices.length ? `Leave ${op.devices.map((d) => item(d).name).join(", ")} out of Composer's diagnostics` : "Leave no device out of Composer's diagnostics";
    case "media_channel": return describeChannel(op.device, op.change);
    case "media_scan": return op.action.scan === "stop" ? "Stop the media scan (untested)" : op.action.scan === "scan_now" ? "Scan storage for media now (untested)" : "Set the media scan settings (untested)";
    case "cancel_os_update": return "Cancel the OS update waiting to start (untested)";
    case "run_action": return `Run action “${op.command}” on ${n(op.device)}`;
    case "zigbee_control":
      switch (op.action.zigbee) {
        case "permit_join": return op.action.seconds === 0 ? "Close the Zigbee join window" : `Open the Zigbee mesh to pair a device for ${op.action.seconds}s`;
        case "remove_node": return `Remove Zigbee node ${op.action.address} from the mesh`;
        case "identify_access_point": return `Flash the identify light on Zigbee access point ${op.action.address}`;
        case "enable_zap": return `Enable device ${op.iddevice} as a Zigbee access point${op.action.coordinator ? ", as the mesh coordinator" : ""}`;
        case "disable_zap": return `Disable the Zigbee access point on device ${op.iddevice}`;
      }
    case "send_command": {
      const ps = (op.params ?? []).map((p) => `${p.name}=${p.value}`).join(", ");
      return `Send ${op.command}${ps ? ` (${ps})` : ""} to ${n(op.device)}`;
    }
    case "add_code": return `Add to ${n(op.device)} programming: “${op.display.replace("NAME", project.items.get(op.target)?.name ?? "")}”`;
    case "remove_code": return `Remove programming line #${op.id} from ${n(op.device)}`;
    case "add_conditional":
    case "add_control":
    case "add_variable_command": return `Add to ${n(op.device)} programming: “${lineText(op)}”`;
    case "add_else": return `Add an Else to ${n(op.device)} programming`;
    case "move_code": return `Move “${findLine(op.device, op.event, op.id)?.text ?? `line #${op.id}`}” in ${n(op.device)} programming`;
    case "set_code_enabled":
      return `${op.enabled ? "Enable" : "Disable"} “${findLine(op.device, op.event, op.id)?.text ?? `line #${op.id}`}” in ${n(op.device)} programming`;
    case "edit_code": {
      const part = findPart(op.device, op.event, op.id);
      if (part) return `Change “${part.part.text}” in “${part.line.text}” in ${n(op.device)} programming`;
      return `Change “${findLine(op.device, op.event, op.id)?.text ?? `line #${op.id}`}” in ${n(op.device)} programming`;
    }
    case "add_condition_part": return `Add ${op.operator.toUpperCase()} to “${findLine(op.device, op.event, op.id)?.text ?? `line #${op.id}`}” in ${n(op.device)} programming`;
    case "remove_condition_part": {
      const part = findPart(op.device, op.event, op.id);
      return `Take “${part?.part.text ?? `part #${op.id}`}” out of “${part?.line.text ?? "its If"}” in ${n(op.device)} programming`;
    }
    case "copy_code": {
      const one = op.ids.length === 1 ? findLine(op.from_device, op.from_event, op.ids[0])?.text : undefined;
      return `Copy ${one ? `“${one}”` : `${op.ids.length} lines`} into ${n(op.device)} programming`;
    }
    case "load_project": return `Replace the whole project with ${op.label}`;
    case "clear_project": return "Clear the whole project: every room, device, connection and line of programming";
    case "set_room_menu_order": {
      const label = MENU_LABELS.find(([k]) => k === op.list)?.[1] ?? op.list;
      return `Reorder the ${label} menu of ${n(op.room)}: ${op.devices.slice(0, 3).map(n).join(", ")}${op.devices.length > 3 ? ", …" : ""}`;
    }
    case "refresh_navigators": return "Refresh every navigator (touch screens, remotes, on-screen menus and apps)";
    case "add_button_menu": {
      const k = op.menu.buttons.filter((b) => b.trim()).length;
      return `Add Custom Buttons menu “${op.menu.name.trim()}” to ${op.menu.room == null ? "every room" : n(op.menu.room)} (${k} button${k === 1 ? "" : "s"})`;
    }
    case "modify_button_menu": return `Change Custom Buttons menu “${op.name.trim()}”${op.menu.name.trim() !== op.name.trim() ? `, now “${op.menu.name.trim()}”` : ""}`;
    case "remove_button_menu": return `Remove Custom Buttons menu “${op.name.trim()}” from ${op.room == null ? "every room" : n(op.room)}`;
    case "set_favorites": return `Set the favorites of ${n(op.room)}: ${op.favorites.length} (was ${op.before.length})`;
    case "ui_favorites":
      if (op.change.action === "reset") return "Reset every user's favorites to each room's defaults (can't be undone)";
      return op.change.experiences.length
        ? `Add experience favorites (${op.change.experiences.join(", ").replace(/_/g, " ")}) to the rooms they apply to`
        : "Add every experience favorite to the rooms they apply to";
    case "reboot_secondary": return `Reboot secondary controller ${n(op.device)}`;
    case "set_touch_screen_ui": return `Change a UI setting of ${n(op.device)}: ${op.setting.setting.replace(/_/g, " ")} (untested, needs a touch screen)`;
    case "add_schedule_entry":
    case "modify_schedule_entry":
    case "remove_schedule_entry": return describeSchedule(op, item(op.agent).name);
    // The browser preview keeps no project variables; these are only described.
    case "repair_network_binding": return `Refresh ${n(op.device)} at ${op.detected}`;
    case "add_variable": return `Add ${op.type} variable “${op.name.trim()}”`;
    case "remove_variable": return `Remove variable #${op.id}`;
    case "controller_file": return describeFile(op.change);
    case "controller_shell": return `Run on the controller as root${op.cwd ? `, in ${op.cwd}` : ""}: ${op.command}`;
    case "run_script": return op.line != null
      ? `Run line #${op.line} of ${n(op.device)} programming now. It moves the device it names`
      : `Run ${n(op.device)} programming for event ${op.event} now, each command in turn. It moves the devices it names`;
    case "broker_trust": return op.trust
      ? "Add openComposer's certificate authority to the controller's MQTT broker chain (the original is backed up). It takes effect when the controller next restarts"
      : "Put back the controller's MQTT broker chain without openComposer's certificate authority. It takes effect when the controller next restarts";
    default: return describeAgentOp(op, agentCtx);
  }
}

function subtree(id: number): number[] {
  const it = project.items.get(id);
  return it ? [id, ...it.children.flatMap(subtree)] : [];
}

function predict(ops: Op[]): Change[] {
  const changes: Change[] = [];
  // Director assigns real ids; a preview only needs distinct ones.
  let guess = nextId;
  // Only a device can be the implicit target of an identify in this batch.
  let lastDevice: ItemRef | null = null;
  const agents = new Set([...project.items.values()].filter((i) => i.kind === "agent").map((i) => i.driver?.toLowerCase()));
  const scratch: Map<string, CodeLineView[]> = new Map(project.programming);
  for (const op of ops) {
    switch (op.op) {
      case "add_device":
      case "add_room":
      case "add_location": {
        const parent = op.op === "add_device" ? op.room : op.op === "add_room" ? op.floor : op.parent;
        const kind: ItemKind = op.op === "add_device" ? "device" : op.op === "add_room" ? "room" : op.kind;
        const added = { id: guess++, name: op.name, item_kind: kind, location: [...ancestors(parent).map((a) => a.name), item(parent).name] };
        if (op.op === "add_device") {
          if (agents.has(op.driver.toLowerCase()) || exampleAgents.some((a) => a.filename === op.driver.toLowerCase())) throw "Use Add agent for project agents.";
          lastDevice = added;
        }
        changes.push({ kind: "item_added", driver: op.op === "add_device" ? op.driver : "roomdevice.c4i", descendants: 0, item: added });
        break;
      }
      case "add_agent":
      case "add_driver_agent": {
        const driver = op.op === "add_agent" ? agentDriver(op.kind) : op.driver;
        if (agents.has(driver.toLowerCase())) throw "the project already has that agent";
        agents.add(driver.toLowerCase());
        const added: ItemRef = { id: guess++, name: op.name, item_kind: "agent", location: [item(1).name] };
        changes.push({ kind: "item_added", driver, descendants: 0, item: added });
        break;
      }
      case "remove_item": {
        const ids = new Set(subtree(op.id));
        changes.push({ kind: "item_removed", item: itemRef(op.id), driver: item(op.id).driver, descendants: ids.size - 1 });
        for (const b of project.bindings.filter((b) => ids.has(b.consumer_device) || ids.has(b.provider_device))) {
          changes.push({ kind: "connection_removed", cascade: true, connection: bindingConnection(b) });
        }
        for (const nb of project.network.filter((x) => ids.has(x.device))) {
          changes.push({ kind: "network_removed", item: itemRef(nb.device), binding: nb.binding, address_type: nb.address_type,
            address: nb.address, uuid: nb.uuid, search_type: nb.search_type, cascade: true });
        }
        for (const v of project.variables.filter((x) => ids.has(x.device))) {
          changes.push({ kind: "variable_removed", owner: itemRef(v.device), id: v.id, name: v.name, value: v.value, cascade: true });
        }
        break;
      }
      case "rename_item":
        changes.push({ kind: "item_renamed", item: { ...itemRef(op.id), name: op.name }, from: item(op.id).name, to: op.name });
        break;
      case "move_item":
        changes.push({ kind: "item_moved", item: itemRef(op.id), from: ancestors(op.id).map((a) => a.name),
          to: [...ancestors(op.parent).map((a) => a.name), item(op.parent).name] });
        break;
      case "add_connection":
        changes.push({ kind: "connection_added", connection: bindingConnection({ ...op, classes: [op.class] }) });
        break;
      case "remove_connection": {
        const b = project.bindings.find((x) => x.consumer_device === op.consumer_device && x.consumer_binding === op.consumer_binding && x.classes.includes(op.class));
        if (!b) throw `${item(op.consumer_device).name} connection #${op.consumer_binding} has no ${op.class} connection to remove`;
        changes.push({ kind: "connection_removed", cascade: false, connection: bindingConnection(b) });
        break;
      }
      case "add_network_binding":
        if (!op.device && !lastDevice) throw "Identify needs a device added earlier in the same change.";
        changes.push({ kind: "network_added", item: op.device === 0 && lastDevice ? lastDevice : itemRef(op.device), binding: op.binding, address_type: op.address_type,
          address: op.address, uuid: op.address, search_type: op.search_type });
        break;
      case "remove_network_binding": {
        const nb = project.network.find((x) => x.device === op.device && x.binding === op.binding);
        if (!nb) throw `${item(op.device).name} has no network binding #${op.binding}`;
        changes.push({ kind: "network_removed", item: itemRef(op.device), binding: nb.binding, address_type: nb.address_type,
          address: nb.address, uuid: nb.uuid, search_type: nb.search_type, cascade: false });
        break;
      }
      case "add_wallpaper":
      case "remove_wallpaper":
        break;
      case "set_room_wallpaper":
        if (item(op.room).kind !== "room") throw `A wallpaper must go in a room, but #${op.room} “${item(op.room).name}” is ${item(op.room).kind}`;
        break;
      case "set_camera_setting":
        if (item(op.camera).driver !== "camera.c4i") throw `#${op.camera} “${item(op.camera).name}” isn't a camera: give the camera's camera proxy (driver camera.c4i)`;
        break;
      case "set_room_visibility":
        if (item(op.room).kind !== "room") throw `A menu setting must go in a room, but #${op.room} “${item(op.room).name}” is ${item(op.room).kind}`;
        item(op.device);
        break;
      case "set_property": {
        const def = project.catalog.get(op.device)?.properties.find((p) => p.name === op.name);
        if (!def) throw `“${item(op.device).name}” has no property “${op.name}” (get_item lists its properties)`;
        if (def.readonly) throw `“${item(op.device).name}” property “${op.name}” is read-only; the driver sets it`;
        if (def.items?.length && !def.items.includes(op.value)) throw `“${op.name}” must be one of: ${def.items.join(", ")}`;
        const before = item(op.device).properties[op.name] ?? def.default ?? null;
        changes.push({ kind: "property_changed", item: itemRef(op.device), property: op.name,
          from: before == null ? null : masked(op.name, before), to: masked(op.name, op.value) });
        break;
      }
      case "add_code":
      case "remove_code":
      case "add_conditional":
      case "add_else":
      case "add_control":
      case "add_variable_command":
      case "move_code":
      case "set_code_enabled":
      case "edit_code":
      case "copy_code":
      case "add_condition_part":
      case "remove_condition_part": {
        // Ops on one event build on each other: one change per event.
        const { owner, event, lines } = codeEdit(op, scratch);
        scratch.set(`${owner}:${event}`, lines);
        const change: Change = { kind: "programming_changed", owner: itemRef(owner), event, event_name: project.catalog.get(owner)?.events[event] ?? null, lines };
        const at = changes.findIndex((c) => c.kind === "programming_changed" && c.owner.id === owner && c.event === event);
        if (at >= 0) changes[at] = change;
        else changes.push(change);
        break;
      }
      case "install_driver":
      case "update_driver":
      case "remove_driver_file":
      case "start_os_update":
      case "run_action":
      case "send_command":
      case "zigbee_control":
      case "zwave_control":
      case "reset_zigbee_counters":
      case "set_diagnostics_ignored":
      case "media_channel":
      case "media_scan":
      case "cancel_os_update":
      case "ui_favorites":
        break;
      case "add_schedule_entry":
      case "modify_schedule_entry":
      case "remove_schedule_entry":
        changes.push(...predictSchedule(op, agentCtx));
        break;
      default:
        if (isOtherAgentOp(op)) changes.push(...predictAgentOp(op, agentCtx));
        break;
      case "load_project":
        changes.push({ kind: "property_changed", item: itemRef(20), property: "Power On Delay (ms)", from: "2500", to: "3000" });
        break;
      case "clear_project":
        for (const id of item(1).children.filter((c) => item(c).kind !== "agent")) {
          changes.push({ kind: "item_removed", item: itemRef(id), driver: item(id).driver, descendants: 0 });
        }
        break;
    }
  }
  return changes;
}

function bindingConnection(b: { consumer_device: number; consumer_binding: number; provider_device: number; provider_binding: number; consumer_name: string; classes: string[] }) {
  return {
    classes: b.classes,
    consumer: { device: itemRef(b.consumer_device), binding: b.consumer_binding, connection: b.consumer_name || connectionName(b.consumer_device, b.consumer_binding) },
    provider: { device: itemRef(b.provider_device), binding: b.provider_binding, connection: connectionName(b.provider_device, b.provider_binding) },
  };
}

/** Do it, for real (to the fixture). Returns ids Director would have assigned. */
function apply(op: Op): number[] {
  switch (op.op) {
    case "add_device":
    case "add_room":
    case "add_location": {
      const id = nextId++;
      const parent = op.op === "add_device" ? op.room : op.op === "add_room" ? op.floor : op.parent;
      project.items.set(id, { id, name: op.name, kind: op.op === "add_device" ? "device" : op.op === "add_room" ? "room" : op.kind, parent, children: [],
        driver: op.op === "add_device" ? op.driver : op.op === "add_room" ? "roomdevice.c4i" : null, properties: {} });
      item(parent).children.push(id);
      if (op.op === "add_device") {
        const doc = DRIVERS.find((d) => d.filename === op.driver);
        project.catalog.set(id, {
          manufacturer: doc?.manufacturer ?? "", model: doc?.model ?? "", driver_name: doc?.name ?? op.driver, version: String(doc?.version ?? 1),
          control_method: doc?.control_method ?? "", search_type: doc?.search_types[0] ?? "", proxies: doc?.proxies ?? [],
          connections: (doc?.connection_names ?? []).map((name, i) => ({ id: 2000 + i, name, consumer: !/out/i.test(name), classes: [doc?.connection_classes[0] ?? "HDMI"] })),
          events: {}, properties: [], actions: [],
        });
      }
      return [id];
    }
    case "remove_item": {
      const ids = new Set(subtree(op.id));
      const parent = item(op.id).parent;
      if (parent != null) item(parent).children = item(parent).children.filter((c) => c !== op.id);
      for (const id of ids) project.items.delete(id);
      project.bindings = project.bindings.filter((b) => !ids.has(b.consumer_device) && !ids.has(b.provider_device));
      project.network = project.network.filter((n) => !ids.has(n.device));
      project.variables = project.variables.filter((v) => !ids.has(v.device));
      return [];
    }
    case "rename_item":
      item(op.id).name = op.name;
      return [];
    case "move_item": {
      const it = item(op.id);
      if (it.parent != null) item(it.parent).children = item(it.parent).children.filter((c) => c !== op.id);
      item(op.parent).children.push(op.id);
      it.parent = op.parent;
      return [];
    }
    case "add_connection":
      project.bindings.push({ consumer_device: op.consumer_device, consumer_binding: op.consumer_binding, provider_device: op.provider_device,
        provider_binding: op.provider_binding, consumer_name: op.consumer_name, classes: [op.class] });
      return [];
    case "remove_connection":
      project.bindings = project.bindings.filter((b) => !(b.consumer_device === op.consumer_device && b.consumer_binding === op.consumer_binding && b.classes.includes(op.class)));
      return [];
    case "add_network_binding":
      project.network = project.network.filter((n) => !(n.device === op.device && n.binding === op.binding));
      project.network.push({ device: op.device, binding: op.binding, address_type: op.address_type, address: op.address, uuid: op.address,
        search_type: op.search_type, status: "online" });
      return [];
    case "remove_network_binding":
      project.network = project.network.filter((n) => !(n.device === op.device && n.binding === op.binding));
      return [];
    case "set_property":
      item(op.device).properties[op.name] = op.value;
      return [];
    case "add_wallpaper":
      return [];
    case "remove_wallpaper":
      customWallpapers.delete(op.name);
      return [];
    case "set_room_wallpaper":
      roomWallpapers.set(op.room, op.wallpaper);
      return [];
    case "set_camera_setting":
      cameraProps[op.setting] = op.value;
      return [];
    case "set_room_visibility": {
      const lists = op.list === "ALL" ? MENU_LABELS.map(([k]) => k) : [op.list];
      for (const l of lists) menuOverrides.set(`${op.room}:${l}:${op.device}`, op.hidden);
      return [];
    }
    case "install_driver":
    case "update_driver":
      installed.add(op.filename);
      return [];
    case "remove_driver_file":
      installed.delete(op.filename);
      leftover.delete(op.filename);
      return [];
    case "send_command":
      command(op.device, op.command, op.params ?? []);
      return [];
    case "add_code":
    case "remove_code":
    case "add_conditional":
    case "add_else":
    case "add_control":
    case "add_variable_command":
    case "move_code":
    case "set_code_enabled":
    case "edit_code":
    case "copy_code":
    case "add_condition_part":
    case "remove_condition_part": {
      const { owner, event, lines } = codeEdit(op);
      project.programming.set(`${owner}:${event}`, lines.filter((l) => l.op !== "removed").map(({ op: _, ...l }) => l));
      return [];
    }
    case "run_action":
      return [];
    case "zigbee_control":
      if (op.action.zigbee === "remove_node") zigbeeRemoved.add(op.action.address);
      if (op.action.zigbee === "permit_join") zigbeeJoinOpen.set(op.iddevice, op.action.seconds);
      return [];
    case "start_os_update":
    case "zwave_control":
    case "reset_zigbee_counters":
    case "media_scan":
    case "cancel_os_update":
    case "ui_favorites":
      return [];
    case "set_diagnostics_ignored":
      diagnosticsIgnored = [...op.devices];
      return [];
    case "media_channel":
      applyChannel(op.device, op.change);
      return [];
    case "add_agent":
    case "add_driver_agent": {
      const id = nextId++;
      const driver = op.op === "add_agent" ? agentDriver(op.kind) : op.driver;
      project.items.set(id, { id, name: op.name, kind: "agent", parent: 1, children: [], driver, properties: {} });
      item(1).children.push(id);
      return [id];
    }
    case "load_project":
      return [];
    case "set_project_location":
      applyLocation(op);
      return [];
    case "add_schedule_entry":
    case "modify_schedule_entry":
    case "remove_schedule_entry":
      applySchedule(op, agentCtx);
      return [];
    default:
      if (isOtherAgentOp(op)) applyAgentOp(op, agentCtx);
      return [];
  }
}

/** What the agent fixtures need from the project (mockAgents.ts). */
const agentCtx = {
  ref: (id: number) => ({ id, name: project.items.get(id)?.name ?? `#${id}`, room: null }),
  itemRef: (id: number) => itemRef(id),
  programming: (agent: number, event: number) => project.programming.get(`${agent}:${event}`) ?? [],
  dropProgramming: (agent: number, event: number) => { project.programming.delete(`${agent}:${event}`); },
};

/** An event's script after one programming op, each line marked as the diff shows it. Placement
 *  follows Director's rules (crates/c4-ops/src/program.rs): lines nest only in an If, While or Else,
 *  nothing goes between an If and its Else, and an If moves and goes with its Else. */
type Marked = CodeLineView & { op: "same" | "added" | "removed" };
type CodeOp = Extract<Op, { op: "add_code" | "remove_code" | "add_conditional" | "add_else" | "add_control" | "add_variable_command" | "move_code" | "set_code_enabled" | "copy_code" | "edit_code" | "add_condition_part" | "remove_condition_part" }>;
const roleOfLine = (l: CodeLineView) => l.role ?? (l.kind === 2 ? "if" : l.kind === 3 ? "while" : l.kind === 4 ? "else" : l.kind === 5 ? "comment" : "command");

function findLine(device: number, event: number, id: number): CodeLineView | undefined {
  return project.programming.get(`${device}:${event}`)?.find((l) => l.id === id);
}

/** An AND/OR part and the If it belongs to. */
function findPart(device: number, event: number, id: number): { line: CodeLineView; part: CodePart } | undefined {
  for (const line of project.programming.get(`${device}:${event}`) ?? []) {
    const part = line.parts?.find((x) => x.id === id);
    if (part) return { line, part };
  }
  return undefined;
}

/** An If's text with its AND/OR parts, as the backend renders it. */
const joinParts = (head: string, parts: CodePart[]) => [head, ...parts.map((x) => x.text)].join(" ");

const LOGIC_TEXT: Record<string, string> = { equal: "Equal To", not_equal: "Not Equal To", less_than: "Less Than",
  less_than_or_equal: "Less Than Or Equal To", greater_than: "Greater Than", greater_than_or_equal: "Greater Than Or Equal To" };
const varName = (r: { device: number; id: number }) => project.variables.find((v) => v.device === r.device && v.id === r.id)?.name ?? `variable ${r.id}`;
const varRow = (r: { device: number; id: number }) => project.variables.find((v) => v.device === r.device && v.id === r.id);

/** A new line's text, as the backend writes it when the op leaves it empty. */
function lineText(op: Extract<Op, { op: "add_conditional" | "add_control" | "add_variable_command" }>): string {
  if (op.op === "add_control") {
    const c = op.control;
    if (c.type === "delay") {
      const [n, u] = c.ms % 60000 === 0 ? [c.ms / 60000, "minute"] : c.ms % 1000 === 0 ? [c.ms / 1000, "second"] : [c.ms, "millisecond"];
      return `delay ${n} ${u}${n === 1 ? "" : "s"}`;
    }
    return c.type === "comment" ? c.text : c.type === "stop" ? "Stop" : "Break";
  }
  if (op.op === "add_variable_command") {
    const me = varName(op.variable), a = op.action, bool = varRow(op.variable)?.var_type === 4;
    const val = (x: string) => (bool ? (/^(1|true)$/i.test(x) ? "True" : "False") : x);
    switch (a.type) {
      case "set": return `${me} = ${val(a.value)}`;
      case "toggle": return `Toggle ${me}`;
      case "copy": return `Set ${me} to the value of ${varName(a.from)}`;
      case "random": return `${me} = Random Number Between ${a.min} and ${a.max}`;
      default: return `${me} = ${me} ${{ add: "+", subtract: "-", multiply: "*", divide: "/" }[a.type]} ${a.value}`;
    }
  }
  const word = op.loop ? "While" : "If", c = op.condition;
  if (c.type === "variable") {
    const me = varName(c.variable);
    if (c.other) return `${word} ${me} is ${LOGIC_TEXT[c.logic].toUpperCase()} the value in ${varName(c.other)}`;
    if (varRow(c.variable)?.var_type === 4) return `${word} ${me} is ${(c.logic === "equal") === /^(1|true)$/i.test(c.value ?? "") ? "True" : "False"}`;
    return `${word} ${me} ${LOGIC_TEXT[c.logic].toUpperCase()} ${c.value ?? ""}`;
  }
  const def = project.catalog.get(c.target)?.conditionals?.find((d) => d.name === c.name);
  if (!def) throw `“${item(c.target).name}” has no conditional “${c.name}”`;
  if (def.unsupported) throw def.unsupported;
  let t = def.description;
  if (c.logic) t = t.replace(/\bLOGIC\b/, LOGIC_TEXT[c.logic]);
  for (const p of c.params ?? []) t = t.replace(def.type && p.name === "VALUE" ? /\b(INTEGER|NUMBER|STRING|DEVICE|ROOM|VALUE)\b/ : new RegExp(`\\b${p.name}\\b`), p.value);
  return `${word} ${t.replace(/\bNAME\b/g, item(c.target).name)}`;
}

function codeEdit(op: CodeOp, base: Map<string, CodeLineView[]> = project.programming): { owner: number; event: number; lines: Marked[] } {
  item(op.device);
  const old = (base.get(`${op.device}:${op.event}`) ?? []) as (CodeLineView & { op?: Marked["op"] })[];
  const lines: Marked[] = old.map((l) => ({ ...l, op: l.op ?? "same" }));
  const at = (id: number) => lines.findIndex((l) => l.id === id && l.op !== "removed");
  /** Rows of line `i`, what's nested under it, and (for an If) its Else and what's under that. */
  const group = (i: number) => {
    const d = lines[i].depth;
    const end = (k: number) => { let j = k + 1; while (j < lines.length && (lines[j].op === "removed" || lines[j].depth > d)) j++; return j; };
    let j = end(i);
    if (roleOfLine(lines[i]) === "if" && j < lines.length && lines[j].depth === d && roleOfLine(lines[j]) === "else") j = end(j);
    return [...Array(j - i).keys()].map((k) => i + k).filter((k) => lines[k].op !== "removed");
  };
  const must = (id: number) => {
    const i = at(id);
    if (i < 0) throw `${item(op.device).name} event ${op.event} has no programming line #${id}`;
    return i;
  };
  /** Where a line goes, by Director's rules: the row to insert at and its depth. */
  const placeAt = (parent: number, before: number, kind: number): [number, number] => {
    const p = parent ? must(parent) : -1;
    if (p >= 0 && !["if", "while", "else"].includes(roleOfLine(lines[p]))) throw "Lines can only go inside an If, While or Else.";
    const depth = p >= 0 ? lines[p].depth + 1 : 0;
    let idx = before ? must(before) : -1;
    if (idx < 0) {
      idx = p >= 0 ? p + 1 : lines.length;
      while (p >= 0 && idx < lines.length && (lines[idx].op === "removed" || lines[idx].depth >= depth)) idx++;
    }
    if (idx < lines.length && lines[idx].op !== "removed" && roleOfLine(lines[idx]) === "else" && lines[idx].depth === depth) throw "Nothing can go between an If and its Else.";
    if (kind === 4) {
      let k = idx - 1;
      while (k >= 0 && (lines[k].op === "removed" || lines[k].depth > depth)) k--;
      if (k < 0 || lines[k].depth !== depth || roleOfLine(lines[k]) !== "if") throw "An Else goes right after an If (one without an Else already).";
    }
    return [idx, depth];
  };
  const idsOf = (l: CodeLineView) => [l.id, ...(l.parts ?? []).map((x) => x.id)];
  const newId = () => Math.max(0, ...[...project.programming.values()].flat().flatMap(idsOf), ...lines.flatMap(idsOf)) + 1;
  /** Line `i` swapped for `to`: the old row shown removed, the new one added (same id). */
  const swap = (i: number, to: Partial<CodeLineView>) => {
    const was = lines[i];
    lines.splice(i + 1, 0, { ...was, ...to, op: "added" });
    lines[i] = { ...was, op: "removed" };
  };
  /** The live line holding AND/OR part `id`, and where the part is. */
  const partAt = (id: number) => {
    const i = lines.findIndex((l) => l.op !== "removed" && l.parts?.some((x) => x.id === id));
    return i < 0 ? null : { i, k: lines[i].parts!.findIndex((x) => x.id === id) };
  };
  const withParts = (head: string, parts: CodePart[]): Partial<CodeLineView> =>
    ({ parts: parts.length ? parts : undefined, head: parts.length ? head : null, text: parts.length ? joinParts(head, parts) : head });
  /** A test as an AND/OR part: its text without "If". */
  const testPart = (id: number, c: Condition): CodePart => ({
    id, kind: 2, condition: c, target: c.type === "device" ? c.target : c.variable.device,
    text: lineText({ op: "add_conditional", device: op.device, event: op.event, parent: 0, before: 0, loop: false, condition: c }).replace(/^If /, ""),
  });

  switch (op.op) {
    case "remove_code":
      for (const k of group(must(op.id))) lines[k].op = "removed";
      break;
    case "set_code_enabled": {
      const i = must(op.id);
      if (roleOfLine(lines[i]) === "comment") throw "Comments can't be disabled (Composer doesn't offer it either).";
      lines.splice(i + 1, 0, { ...lines[i], enabled: op.enabled, op: "added" });
      lines[i] = { ...lines[i], op: "removed" };
      break;
    }
    case "edit_code": {
      const spec = op.line;
      const p = partAt(op.id);
      if (p) {
        // An AND/OR part: an AND or OR flips, a test changes; both keep their id.
        const was = lines[p.i], parts = [...was.parts!], part = parts[p.k];
        if (part.kind === 6) {
          if (spec.op !== "operator") throw "An AND or OR can only be flipped.";
          parts[p.k] = { ...part, operator: spec.operator, text: spec.operator.toUpperCase() };
        } else {
          if (spec.op !== "add_conditional" || spec.loop) throw "A test in an If's AND/OR stays a test.";
          parts[p.k] = testPart(part.id, spec.condition);
        }
        swap(p.i, withParts(was.head ?? was.text, parts));
        break;
      }
      const i = must(op.id);
      const was = lines[i], role = roleOfLine(was);
      if (role === "else") throw "An Else has nothing to change.";
      if (spec.op === "operator") throw "Only an AND or OR can be flipped.";
      const block = role === "if" || role === "while";
      if (block !== (spec.op === "add_conditional")) throw "An If or While stays an If or While, and a line stays a line.";
      if (spec.op === "add_conditional" && spec.loop !== (role === "while")) throw "An If stays an If and a While a While.";
      // Changed in place: the same id, what's inside it and its AND/OR parts stay.
      if (spec.op === "add_code") {
        swap(i, { target: spec.target, text: spec.display.replace(/\bNAME\b/g, item(spec.target).name), display: spec.display, command: spec.command,
          params: (spec.params ?? []).map((p) => ({ name: p.name, type: p.type ?? "STRING", value: p.value })) });
      } else {
        const full = { ...spec, device: op.device, event: op.event, parent: 0, before: 0 } as Extract<Op, { op: "add_conditional" | "add_control" | "add_variable_command" }>;
        if (spec.op !== "add_conditional" && (spec.op === "add_control" && spec.control.type === "comment") !== (role === "comment")) throw "A comment stays a comment.";
        swap(i, { ...withParts(lineText(full), was.parts ?? []),
          condition: spec.op === "add_conditional" ? spec.condition : null, control: spec.op === "add_control" ? spec.control : null });
      }
      break;
    }
    case "add_condition_part": {
      const i = must(op.id);
      if (roleOfLine(lines[i]) !== "if") throw "AND/OR parts go on an If.";
      const was = lines[i], parts = [...(was.parts ?? [])];
      let k = parts.length;
      if (op.before) {
        k = parts.findIndex((x) => x.id === op.before);
        if (k < 0 || parts[k].kind !== 6) throw `Part #${op.before} isn't an AND or OR of this If.`;
      }
      const id = newId();
      parts.splice(k, 0, { id, kind: 6, operator: op.operator, text: op.operator.toUpperCase(), target: 100000 }, testPart(id + 1, op.condition));
      swap(i, withParts(was.head ?? was.text, parts));
      break;
    }
    case "remove_condition_part": {
      const p = partAt(op.id);
      if (!p) throw `No AND/OR part #${op.id} here; reload the programming.`;
      const was = lines[p.i], parts = [...was.parts!];
      const start = parts[p.k].kind === 6 ? p.k : p.k - 1;
      parts.splice(Math.max(0, start), 2);
      swap(p.i, withParts(was.head ?? was.text, parts));
      break;
    }
    case "copy_code": {
      // Copies of each picked line's rows (an If's Else too), renumbered, at the slot.
      const src = (base.get(`${op.from_device}:${op.from_event}`) ?? []).filter((l) => (l as Marked).op !== "removed");
      const rowsOf = (i: number) => {
        const d = src[i].depth;
        const end = (k: number) => { let j = k + 1; while (j < src.length && src[j].depth > d) j++; return j; };
        let j = end(i);
        if (roleOfLine(src[i]) === "if" && j < src.length && src[j].depth === d && roleOfLine(src[j]) === "else") j = end(j);
        return src.slice(i, j);
      };
      let next = newId();
      for (const id of op.ids) {
        const i = src.findIndex((l) => l.id === id);
        if (i < 0) throw `That event has no programming line #${id}; copy it again`;
        if (roleOfLine(src[i]) === "else") throw "Copy the If it belongs to.";
        const rows = rowsOf(i);
        const [idx, depth] = placeAt(op.parent, op.before, rows[0].kind ?? 1);
        const shift = depth - rows[0].depth;
        // Each line, then its AND/OR parts, take new ids in turn, as Director hands them out.
        lines.splice(idx, 0, ...rows.map((l) => ({ ...l, id: next++, parts: l.parts?.map((x) => ({ ...x, id: next++ })), depth: l.depth + shift, op: "added" as const })));
      }
      break;
    }
    case "move_code": {
      const i = must(op.id);
      if (roleOfLine(lines[i]) === "else") throw "An Else moves with its If; move the If instead.";
      const rows = group(i);
      const moving = rows.map((k) => ({ ...lines[k] }));
      const ids = moving.map((l) => l.id);
      if (ids.includes(op.parent) || (op.before && ids.includes(op.before))) throw "A line can't be moved inside itself.";
      for (const k of rows) lines[k].op = "removed";
      const [idx, depth] = placeAt(op.parent, op.before, moving[0].kind ?? 1);
      const shift = depth - moving[0].depth;
      lines.splice(idx, 0, ...moving.map((l) => ({ ...l, depth: l.depth + shift, op: "added" as const })));
      break;
    }
    default: {
      const kind = op.op === "add_else" ? 4 : op.op === "add_conditional" ? (op.loop ? 3 : 2) : op.op === "add_control" && op.control.type === "comment" ? 5 : 1;
      const [idx, depth] = placeAt(op.parent ?? 0, op.before ?? 0, kind);
      const base = { id: newId(), depth, enabled: true, op: "added" as const, kind };
      let line: Marked;
      if (op.op === "add_code") {
        const target = item(op.target);
        line = { ...base, target: op.target, text: op.display.replace(/\bNAME\b/g, target.name), role: "command", display: op.display, command: op.command,
          params: (op.params ?? []).map((p) => ({ name: p.name, type: p.type ?? "STRING", value: p.value })) };
      } else if (op.op === "add_else") {
        line = { ...base, target: 100000, text: "Else", role: "else", display: "Else", command: null, params: [] };
      } else {
        const role = op.op === "add_conditional" ? (op.loop ? "while" : "if") : op.op === "add_variable_command" ? "variable"
          : op.control.type === "delay" ? "delay" : op.control.type;
        const target = op.op === "add_conditional" ? (op.condition.type === "device" ? op.condition.target : op.condition.variable.device)
          : op.op === "add_variable_command" ? op.variable.device : 100000;
        line = { ...base, target, text: lineText(op), role, command: null, params: [],
          condition: op.op === "add_conditional" ? op.condition : null, control: op.op === "add_control" ? op.control : null };
      }
      lines.splice(idx, 0, line);
    }
  }
  return { owner: op.device, event: op.event, lines };
}

// ---- driver documentation and Lua output ------------------------------------------------------

const DOC_PICTURE = `data:image/svg+xml;utf8,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="360" height="120"><rect width="360" height="120" rx="10" fill="#1f2937"/><rect x="24" y="30" width="120" height="60" rx="6" fill="#374151"/><text x="84" y="65" fill="#e5e7eb" font-family="sans-serif" font-size="13" text-anchor="middle">TV</text><path d="M150 60h60" stroke="#60a5fa" stroke-width="3"/><rect x="216" y="30" width="120" height="60" rx="6" fill="#374151"/><text x="276" y="65" fill="#e5e7eb" font-family="sans-serif" font-size="13" text-anchor="middle">Controller</text></svg>')}`;

function driverDocs(id: number): DriverDocs {
  let it = item(id);
  if (it.kind === "proxy" && it.parent != null) it = item(it.parent);
  const base = { device: it.id, name: it.name, driver: it.driver ?? "" };
  if (it.id === 20) return { ...base, documentation: { path: "www/documentation.html", format: "html", from_rtf: false, images: { "www/images/wiring.svg": DOC_PICTURE },
    content: `<h1>Sony BRAVIA IP</h1><p>Controls Sony BRAVIA TVs over the network (IP Control must be on in the TV's settings).</p>
<h2>Setup</h2><ol><li>On the TV: Settings → Network → Home Network → IP Control → Authentication: <b>Normal and Pre-Shared Key</b>.</li><li>Enter the same key in <b>PIN Code</b>.</li><li>Set <b>IP Address</b>, or identify the TV by SDDP.</li></ol>
<img src="images/wiring.svg" alt="Wiring"><h2>Properties</h2><table><tr><th>Property</th><th>What it does</th></tr><tr><td>Power On Delay (ms)</td><td>Time the TV needs after power on before it takes commands.</td></tr><tr><td>Debug Mode</td><td>Print shows the driver's messages in the Lua tab.</td></tr></table>
<p>More at <a href="https://pro-bravia.sony.net/develop/integrate/ip-control/">Sony's IP control guide</a>.</p><script>alert("not run")</script>` } };
  if (it.id === 22) return { ...base,
    registry: { id: "denon_avr_x3800h", name: "Denon AVR-X3800H", owner: "openc4drivers", tag: "v1.4.0", repo_url: "https://github.com/openc4drivers/denon-avr", issues_url: "https://github.com/openc4drivers/denon-avr/issues", releases_url: "https://github.com/openc4drivers/denon-avr/releases" },
    documentation: { path: "README.md", format: "markdown", from_rtf: false, content: "# Denon AVR (Open C4 Drivers)\n\nIP control for 2020 and later Denon receivers.\n\n## Setup\n\n1. Give the receiver a fixed address.\n2. Identify it, or type the address in **IP Address**.\n\n## Known issues\n\n- Zone 3 volume isn't reported back yet.\n\nFound a problem? Open an issue on GitHub." } };
  if (it.id === 64) return { ...base, documentation: { path: "www/documentation.pdf", format: "pdf", from_rtf: false, content: "", pdf: DOC_PDF } };
  return { ...base, documentation: null, hint: `${it.driver} has no documentation in it.` };
}

// A one-page PDF, as a driver's documentation.pdf.
const DOC_PDF = "JVBERi0xLjQKMSAwIG9iago8PCAvVHlwZSAvQ2F0YWxvZyAvUGFnZXMgMiAwIFIgPj4KZW5kb2JqCjIgMCBvYmoKPDwgL1R5cGUgL1BhZ2VzIC9LaWRzIFszIDAgUl0gL0NvdW50IDEgPj4KZW5kb2JqCjMgMCBvYmoKPDwgL1R5cGUgL1BhZ2UgL1BhcmVudCAyIDAgUiAvTWVkaWFCb3ggWzAgMCA2MTIgNzkyXSAvUmVzb3VyY2VzIDw8IC9Gb250IDw8IC9GMSA1IDAgUiA+PiA+PiAvQ29udGVudHMgNCAwIFIgPj4KZW5kb2JqCjQgMCBvYmoKPDwgL0xlbmd0aCAxODAgPj4Kc3RyZWFtCkJUIC9GMSAxOCBUZiA1MCA3NDAgVGQgKERJUkVDVFYgR2VuaWUgSVApIFRqIDAgLTMwIFRkIC9GMSAxMSBUZiAoU2V0IHRoZSByZWNlaXZlcidzIElQIEFkZHJlc3MsIHRoZW4gSWRlbnRpZnkuKSBUaiAwIC0xNiBUZCAoVHVybiBvbiBFeHRlcm5hbCBEZXZpY2UgQ29udHJvbCBvbiB0aGUgcmVjZWl2ZXIuKSBUaiBFVAplbmRzdHJlYW0KZW5kb2JqCjUgMCBvYmoKPDwgL1R5cGUgL0ZvbnQgL1N1YnR5cGUgL1R5cGUxIC9CYXNlRm9udCAvSGVsdmV0aWNhID4+CmVuZG9iagp4cmVmCjAgNgowMDAwMDAwMDAwIDY1NTM1IGYgCjAwMDAwMDAwMDkgMDAwMDAgbiAKMDAwMDAwMDA1OCAwMDAwMCBuIAowMDAwMDAwMTE1IDAwMDAwIG4gCjAwMDAwMDAyNDEgMDAwMDAgbiAKMDAwMDAwMDQ3MiAwMDAwMCBuIAp0cmFpbGVyCjw8IC9TaXplIDYgL1Jvb3QgMSAwIFIgPj4Kc3RhcnR4cmVmCjU0MgolJUVPRgo=";

const luaLines = new Map<number, LuaLine[]>();
let luaSeq = 0;
function luaPush(device: number, text: string) {
  const l = luaLines.get(device) ?? [];
  l.push({ seq: ++luaSeq, time: Math.floor(Date.now() / 1000), text, new: true });
  luaLines.set(device, l.slice(-500));
}
luaPush(20, "Sony BRAVIA IP 2024.11.02 initialised");
luaPush(20, "--> POST http://192.168.1.41/sony/system getPowerStatus");
luaPush(20, "<-- 200 {\"result\":[{\"status\":\"active\"}],\"id\":3}");

function luaOutput(device: number, after?: number) {
  // The Sony prints now and then while its Debug Mode is on, as a real driver polling would.
  const dbg = project.items.get(20)?.properties["Debug Mode"];
  if (device === 20 && dbg && dbg !== "Off" && Math.random() < 0.35) luaPush(20, `--> POST http://192.168.1.41/sony/audio getVolumeInformation (${new Date().toLocaleTimeString()})`);
  const all = luaLines.get(device) ?? [];
  const lines = after == null ? all : all.filter((l) => l.seq > after);
  return { iddevice: device, waited_seconds: 0, new_lines: 0, last_seq: luaSeq, lines,
    ...(all.length ? {} : { hint: "Nothing printed since openComposer connected. Most drivers only print with their Debug Mode on." }) };
}

/** What `print(...)` calls in typed Lua would print (string literals only). */
function runMockLua(device: number, code: string) {
  const prints = [...code.matchAll(/print\s*\(\s*(["'])(.*?)\1/g)].map((m) => m[2]);
  for (const p of prints.length ? prints : ["(ran)"]) luaPush(device, p);
}

// ---- device control (send_command / device_state) ---------------------------------------------

/** The device whose variables a command changes: a proxy's parent, otherwise itself. */
const owner = (id: number) => (item(id).kind === "proxy" ? item(id).parent ?? id : id);

function setVar(device: number, name: string, value: string) {
  let v = project.variables.find((x) => x.device === device && x.name === name);
  if (v) v.value = value;
  else {
    const id = 1000 + project.variables.filter((x) => x.device === device).length;
    v = { device, id, name, var_type: 1, readonly: true, hidden: false, description: "", value };
    project.variables.push(v);
  }
  pushVariable(device, v.id, value);
}

// Director pushes variable changes; so does the fixture, as `event-feed` entries a moment
// later, once per burst.
let pushedVars: FeedEntry[] = [];
function pushVariable(device: number, variable: number, value: string) {
  if (!pushedVars.length) {
    setTimeout(() => {
      const events = pushedVars;
      pushedVars = [];
      emit("event-feed", { director: config.active_director ?? "", events, lagged: false });
    }, 50);
  }
  pushedVars.push({ seq: 0, at: new Date().toISOString(), type: "variable", device, variable, value, summary: `variable ${variable} = ${value}` });
}
const getVar = (device: number, name: string) => project.variables.find((x) => x.device === device && x.name === name)?.value;

// ---- remote showcase: a colour bulb, a cable box and an HDMI matrix ----------------------------
// For the device control panel's remotes (pages/design/DeviceControl.tsx). Shaped after the
// real ones: the Hue bulb's commands, capabilities and variables are a Philips Hue light_v2's;
// the cable box's proxy declares nothing, so it gets Control4's standard satellite commands.

const CAPS = new Map<number, Record<string, string>>();
{
  const prm = (name: string, prop_type: string, extra: Record<string, unknown> = {}) =>
    ({ name, prop_type, default: null, readonly: false, items: [] as string[], minimum: null, maximum: null, ...extra });
  const cmd = (name: string, ...params: ReturnType<typeof prm>[]) => ({ name, description: `${name.toLowerCase().replace(/_/g, " ")} on NAME`, params });
  const add = (id: number, name: string, kind: "device" | "proxy", parent: number, driver: string, dev?: Partial<NonNullable<ReturnType<typeof project.catalog.get>>>) => {
    project.items.set(id, { id, name, kind, parent, children: [], driver, properties: {} });
    project.items.get(parent)?.children.push(id);
    if (dev) {
      project.catalog.set(id, { manufacturer: "Control4", model: "", driver_name: driver, version: "1", control_method: "", search_type: "", proxies: [],
        connections: [], events: {}, properties: [], actions: [], ...dev });
    }
  };
  const vars = (device: number, values: Record<string, string>) =>
    Object.entries(values).forEach(([name, value], i) => project.variables.push({ device, id: 1000 + i, name, var_type: 1, readonly: true, hidden: false, description: "", value }));

  if (project.items.has(10) && !project.items.has(60)) {
    add(60, "Living Hue Lamp", "device", 10, "philips_hue_bulb.c4z", { manufacturer: "Philips", model: "Hue White and Color Ambiance", driver_name: "Hue Bulb",
      control_method: "IP", proxies: ["light_v2"], commands: [cmd("IDENTIFY"), cmd("SET_EFFECT", prm("EFFECT", "LIST", { items: ["None", "Colorloop", "Candle", "Fireplace"] }))] });
    add(61, "Living Hue Lamp", "proxy", 60, "light_v2.c4i", { model: "Light", driver_name: "Light V2", commands: [
      cmd("ON"), cmd("OFF"), cmd("TOGGLE"), cmd("SET_LEVEL", prm("LEVEL", "RANGED_INTEGER", { minimum: "0", maximum: "100" })),
      cmd("RAMP_TO_LEVEL", prm("LEVEL", "RANGED_INTEGER", { minimum: "0", maximum: "100" }), prm("TIME", "RANGED_INTEGER", { minimum: "0", maximum: "60000", default: "1000" })),
      cmd("SET_COLOR_TARGET", prm("LIGHT_COLOR_TARGET_X", "FLOAT"), prm("LIGHT_COLOR_TARGET_Y", "FLOAT"), prm("LIGHT_COLOR_TARGET_MODE", "INTEGER", { default: "0" }),
        prm("LIGHT_COLOR_TARGET_RATE", "INTEGER", { default: "0" })),
      cmd("SET_BRIGHTNESS_TARGET", prm("LIGHT_BRIGHTNESS_TARGET", "RANGED_INTEGER", { minimum: "0", maximum: "100" }), prm("LIGHT_BRIGHTNESS_TARGET_RATE", "INTEGER", { default: "0" })),
    ] });
    const hue = { supports_color: "True", supports_color_correlated_temperature: "True", color_correlated_temperature_min: "2000",
      color_correlated_temperature_max: "6500", dimmer: "True", set_level: "True", on_off: "True" };
    CAPS.set(60, hue);
    CAPS.set(61, hue);
    vars(60, { "Brightness Percent": "72", LIGHT_STATE: "1", "Current Color Hue": "34", "Current Color Saturation": "52", "Current CCT": "3190",
      "Current Color Chromaticity": "0.424006,0.399217,1" });

    add(64, "Living Cable Box", "device", 10, "directv_genie.c4z", { manufacturer: "DIRECTV", model: "Genie HR54", driver_name: "DIRECTV Genie IP",
      control_method: "IP", proxies: ["satellite"], connections: [{ id: 2000, name: "HDMI OUT", consumer: false, classes: ["HDMI"] }],
      commands: [cmd("REBOOT"), cmd("SET_FORMAT", prm("FORMAT", "LIST", { items: ["Native", "1080p", "4K"] }))] });
    add(65, "Living Cable Box", "proxy", 64, "satellite.c4i");
    vars(64, { POWER_STATE: "On", CURRENT_CHANNEL: "206" });

    // A thermostat whose proxy lists no commands: its controls come from its <capabilities>, as a
    // real ThermostatV2's do (heat/cool setpoints, HVAC and fan modes, humidity).
    add(66, "Living Thermostat", "device", 10, "total_connect_comfort.c4z", { manufacturer: "Honeywell", model: "T6 Pro",
      driver_name: "Total Connect Comfort", control_method: "IP", proxies: ["thermostatV2"] });
    add(67, "Living Thermostat", "proxy", 66, "thermostatV2.c4i", { model: "Thermostat", driver_name: "Thermostat V2" });
    const tstat = { can_heat: "true", can_cool: "true", can_do_auto: "false", has_single_setpoint: "false", has_humidity: "true",
      hvac_modes: "Off,Heat,Cool", fan_modes: "Auto,On,Circulate", hvac_states: "Off,Heating,Cooling", fan_states: "Off,On",
      setpoint_heat_min_f: "40", setpoint_heat_max_f: "90", setpoint_heat_resolution_f: "1",
      setpoint_cool_min_f: "40", setpoint_cool_max_f: "90", setpoint_cool_resolution_f: "1" };
    CAPS.set(66, tstat);
    CAPS.set(67, tstat);
    vars(67, { TEMPERATURE_F: "71", HEAT_SETPOINT_F: "68", COOL_SETPOINT_F: "74", HVAC_MODE: "Cool", HVAC_STATE: "Cooling",
      FAN_MODE: "Auto", FAN_STATE: "On", HUMIDITY: "44", SCALE: "FAHRENHEIT" });

    // A driver the user is writing (the Drivers page's test bench runs on it).
    add(480, "Front Door Chime", "device", 10, "front_door_chime.c4z", { manufacturer: "Example", model: "Door chime", driver_name: "Front Door Chime",
      control_method: "IP", proxies: [], commands: [cmd("CHIME", prm("TUNE", "LIST", { items: ["Westminster", "Ding dong", "Classic"] })), cmd("SET_VOLUME", prm("VOLUME", "NUMBER", { default: "60", minimum: "0", maximum: "100" }))],
      properties: [{ name: "Driver Version", prop_type: "STRING", default: "20261224", readonly: true }, { name: "Chime Address", prop_type: "STRING", default: "192.168.1.60" },
        { name: "Default Tune", prop_type: "LIST", default: "Westminster", items: ["Westminster", "Ding dong", "Classic"] }, { name: "Debug Mode", prop_type: "LIST", default: "On", items: ["Off", "On"] }] });
    vars(480, { LAST_TUNE: "Westminster", VOLUME: "60" });

    add(62, "Theater Matrix", "device", 12, "atlona_omni_matrix.c4z", { manufacturer: "Atlona", model: "AT-UHD-PRO3-44M", driver_name: "Atlona 4x4 Matrix",
      control_method: "IP", proxies: ["avswitch"], commands: [cmd("ON"), cmd("OFF"), cmd("RECALL_PRESET", prm("PRESET", "LIST", { items: ["Movie night", "Game day", "All to 1"] }))] });
    add(63, "Theater Matrix", "proxy", 62, "avswitch.c4i", { model: "AV Switch", driver_name: "AV Switch", connections: [
      ...["Cable", "Streamer", "PlayStation", "Kaleidescape"].map((n, i) => ({ id: 3000 + i, name: `HDMI IN ${i + 1} (${n})`, consumer: true, classes: ["HDMI"] })),
      ...["Projector", "Bar TV", "Patio TV", "Gym TV"].map((n, i) => ({ id: 2000 + i, name: `HDMI OUT ${i + 1} (${n})`, consumer: false, classes: ["HDMI"] })),
    ] });
    project.bindings.push({ provider_device: 64, provider_binding: 2000, consumer_device: 63, consumer_binding: 3000, consumer_name: "HDMI IN 1 (Cable)", classes: ["HDMI"] });
    // A video-only switch: no commands of its own, so its capabilities say it routes.
    const matrix = { can_switch: "True", has_discrete_input_select: "True", video_consumer_count: "4", video_provider_count: "4", audio_consumer_count: "0", audio_provider_count: "0" };
    CAPS.set(62, matrix);
    CAPS.set(63, matrix);
    vars(62, { POWER_STATE: "On", OUTPUT_1_SOURCE: "4", OUTPUT_2_SOURCE: "1", OUTPUT_3_SOURCE: "1", OUTPUT_4_SOURCE: "3" });

    // A six-input, four-zone amplifier on Control4's amplifier proxy, shaped after Control4's own
    // amp: the proxy declares no commands, so its capabilities say what it takes, and it reports
    // AUDIO_OUTPUT_nn_INPUT (an input's binding id, 4294967295 for none) and OUTPUT_nn_* levels
    // 0-100. The driver declares an input gain of its own.
    add(74, "Whole House Audio", "device", 11, "example_amp_6x4.c4z", { manufacturer: "Example", model: "6x4 amplifier", driver_name: "Six-Input Amplifier",
      control_method: "IP", proxies: ["amplifier"],
      commands: [cmd("SET_INPUT_GAIN", prm("INPUT", "INTEGER"), prm("LEVEL", "RANGED_INTEGER", { minimum: "-12", maximum: "12" }))] });
    add(75, "Whole House Audio", "proxy", 74, "amplifier.c4i", { model: "Amplifier", driver_name: "Amplifier", connections: [
      { id: 5001, name: "AVSwitch", consumer: true, classes: ["AVSWITCH"] },
      ...Array.from({ length: 6 }, (_, i) => ({ id: 3000 + i, name: `Audio Input ${i + 1}`, consumer: true, classes: ["STEREO"] })),
      ...Array.from({ length: 4 }, (_, i) => ({ id: 4000 + i, name: `Audio Output ${i + 1}`, consumer: false, classes: ["SPEAKER"] })),
      ...Array.from({ length: 4 }, (_, i) => ({ id: 7000 + i, name: `Room Selection ${i + 1}`, consumer: false, classes: ["AUDIO_SELECTION", "AUDIO_VOLUME"] })),
    ] });
    const amp = { can_switch: "True", has_discrete_input_select: "True", has_discrete_volume_control: "True", has_up_down_volume_control: "True",
      has_discrete_bass_control: "True", has_up_down_bass_control: "True", has_discrete_treble_control: "True", has_up_down_treble_control: "True",
      has_discrete_balance_control: "True", has_discrete_mute_control: "True", has_toggle_mute_control: "True", has_discrete_loudness_control: "True",
      has_toggle_loudness_control: "False", audio_consumer_count: "6", audio_provider_count: "4", video_consumer_count: "0", video_provider_count: "0" };
    CAPS.set(74, amp);
    CAPS.set(75, amp);
    project.bindings.push(
      { provider_device: 24, provider_binding: 4100, consumer_device: 75, consumer_binding: 3000, consumer_name: "Audio Input 1", classes: ["STEREO"] },
      { provider_device: 64, provider_binding: 4100, consumer_device: 75, consumer_binding: 3001, consumer_name: "Audio Input 2", classes: ["STEREO"] },
      { provider_device: 42, provider_binding: 4002, consumer_device: 75, consumer_binding: 3002, consumer_name: "Audio Input 3", classes: ["STEREO"] },
      ...[11, 13, 12].map((room, i) => ({ provider_device: 75, provider_binding: 7000 + i, consumer_device: room, consumer_binding: 2, consumer_name: "Audio End-Point 1", classes: ["AUDIO_SELECTION"] })),
    );
    const zone = (n: number, input: string, volume: number, bass: number, treble: number, balance: number, mute: boolean, loudness: boolean) => {
      const z = String(n).padStart(2, "0");
      return { [`AUDIO_OUTPUT_${z}_INPUT`]: input, [`OUTPUT_${z}_VOLUME_LEVEL`]: String(volume), [`OUTPUT_${z}_BASS_LEVEL`]: String(bass),
        [`OUTPUT_${z}_TREBLE_LEVEL`]: String(treble), [`OUTPUT_${z}_BALANCE_LEVEL`]: String(balance), [`OUTPUT_${z}_MUTE`]: mute ? "1" : "0",
        [`OUTPUT_${z}_LOUDNESS`]: loudness ? "1" : "0" };
    };
    vars(74, { ...zone(1, "3000", 38, 56, 50, 50, false, true), ...zone(2, "3003", 22, 50, 46, 50, false, false), ...zone(3, "4294967295", 30, 50, 50, 50, true, false),
      ...zone(4, "3000", 45, 44, 55, 40, false, false), INPUT_1_GAIN: "0", INPUT_2_GAIN: "3", INPUT_3_GAIN: "-2", INPUT_4_GAIN: "0", INPUT_5_GAIN: "0", INPUT_6_GAIN: "-4",
      FIRMWARE_VERSION: "1.4.2", AMP_TEMPERATURE_C: "38", SIGNAL_SENSE: "Inputs 1, 4" });

    // The living-room TV's proxy as a real tv.c4i is: its commands by template only (no names),
    // what the TV does in its capabilities, and Navigator's remote in TRANSPORTS_* variables
    // (a Samsung's, read from a real controller). Bass, treble and info are declared, not had.
    const tv = project.catalog.get(21);
    if (tv) {
      tv.commands = ["Turn on the NAME", "Turn off the NAME", "Push the Menu on the NAME", "Push the Up on the NAME", "Push the Down on the NAME",
        "Push the Left on the NAME", "Push the Right on the NAME", "Push the enter on the NAME", "Push the Cancel on the NAME", "Push the Info on the NAME",
        "Push the Recall on the NAME", ...Array.from({ length: 10 }, (_, i) => `Enter '${i}' on the NAME`), "Push the Dash on the NAME",
        "Pulse the volume up on the NAME", "Pulse the volume down on the NAME", "Pulse the channel up on the NAME", "Pulse the channel down on the NAME",
        "Turn mute on the NAME", "Turn mute off the NAME", "Turn mute toggle the NAME", "Set volume to INTEGER on the NAME", "Set input to INTEGER on the NAME",
        "Set channel to INTEGER on the NAME", "Pulse the input on the NAME", "Pulse the bass up on the NAME", "Pulse the treble up on the NAME",
        "Push the TvVideo on the NAME"].map((description) => ({ name: "", description, params: [] }));
      const samsung = { has_audio: "true", has_channel_up_down: "True", has_discrete_channel_select: "True", has_discrete_input_select: "True",
        has_discrete_mute_control: "True", has_discrete_volume_control: "True", has_toad_input_select: "True", has_toggle_mute_control: "True",
        has_up_down_volume_control: "True" };
      CAPS.set(20, samsung);
      CAPS.set(21, samsung);
      vars(21, { TRANSPORTS_SUPPORTED: "PLAY,PAUSE,STOP,SCAN_FWD,SCAN_REV,SKIP_FWD,SKIP_REV,PG_UP,PG_DOWN,PRG_BTNS,KEYPAD,CH_UP_DN,DPAD",
        TRANSPORTS_BUTTONS: "HOME,BACK,MENU,EXIT,CC", POWER_STATE: "1", CURRENT_VOLUME_LEVEL: "24", CURRENT_MUTE: "0", CURRENT_INPUT: "2000" });
    }

    // The Living Room as Director has it: its video end-point bound to the TV, its audio
    // end-points to the receiver, and the room's own variables (what's on, its volume).
    project.catalog.set(10, { manufacturer: "", model: "", driver_name: "", version: "3", control_method: "", search_type: "", proxies: [],
      connections: [{ id: 1, name: "Video End-Point", consumer: true, classes: ["VIDEO_SELECTION"] },
        { id: 2, name: "Audio End-Point 1", consumer: true, classes: ["AUDIO_SELECTION"] },
        { id: 3, name: "Video's Audio End-Point 1", consumer: true, classes: ["AUDIO_SELECTION"] }],
      events: {}, properties: [], actions: [], commands: [] });
    project.bindings.push(
      { provider_device: 21, provider_binding: 7000, consumer_device: 10, consumer_binding: 1, consumer_name: "Video End-Point", classes: ["VIDEO_SELECTION"] },
      { provider_device: 23, provider_binding: 7001, consumer_device: 10, consumer_binding: 2, consumer_name: "Audio End-Point 1", classes: ["AUDIO_SELECTION"] },
      { provider_device: 23, provider_binding: 7001, consumer_device: 10, consumer_binding: 3, consumer_name: "Video's Audio End-Point 1", classes: ["AUDIO_SELECTION"] },
    );
    vars(10, { CURRENT_SELECTED_DEVICE: "25", CURRENT_AUDIO_DEVICE: "0", CURRENT_VIDEO_DEVICE: "25", POWER_STATE: "1", CURRENT_VOLUME: "32",
      HAS_DISCRETE_VOLUME: "1", HAS_DISCRETE_MUTE: "1", IS_MUTED: "0", LAST_DEVICE_GROUP: "watch" });
    // The SR-260's own variables (1000-1007, in this order on a remote).
    if (project.items.has(26)) {
      vars(26, { BATTERY_LEVEL: "84", DISPLAY_BACKLIGHT_LEVEL: "60", KEY_BACKLIGHT_LEVEL: "40", WAKE_ON_MOTION: "2", AWAKE_TIME: "10",
        RECHARGE_STATION_ENABLE: "1", CHECKING_INTERVAL_TIME: "30", LIGHT_SENSOR_ENABLED: "1" });
    }
  }

  // A streaming player with apps on its App inputs, a cable box with channels, and a second
  // player on the Theater matrix (lib/mockSources.ts), for source content and artwork.
  if (project.items.has(10) && !project.items.has(SRC.player)) {
    const f = sourceFixture();
    const defs = new Map(f.catalog);
    for (const i of f.items) add(i.id, i.name, i.kind as "device" | "proxy", i.parent!, i.driver!, defs.get(i.id));
    project.bindings.push(...f.bindings);
    vars(SRC.playerProxy, { POWER_STATE: "1", CURRENT_APP: "" });
  }

  // A Blu-ray player in the bedroom with nothing plugged into its HDMI out (the media grid's gap).
  if (project.items.has(13) && !project.items.has(176)) {
    add(176, "Bedroom Blu-ray", "device", 13, "sony_bluray.c4z", { manufacturer: "Sony", model: "UBP-X700", driver_name: "Sony Blu-ray (IR)",
      control_method: "IR", proxies: ["dvd"], connections: [{ id: 2000, name: "HDMI OUT", consumer: false, classes: ["HDMI"] }] });
    add(177, "Bedroom Blu-ray", "proxy", 176, "dvd.c4i", { model: "Disc Player", driver_name: "DVD" });
  }

  // A DVR camera, shaped after a Luma DVR Stream's: snapshot and MJPEG, no H.264.
  if (project.items.has(10) && !project.items.has(70)) {
    add(70, "Driveway Camera", "device", 10, "luma_dvr_stream.c4z", { manufacturer: "SnapAV", model: "Luma DVR Stream", driver_name: "Luma DVR Stream",
      control_method: "IP", proxies: ["camera"], properties: [
        { name: "Camera Number", prop_type: "RANGED_INTEGER", default: "1", minimum: "1", maximum: "16" },
        { name: "Debug Level", prop_type: "LIST", default: "2 - Warning", items: ["0 - Alert", "1 - Error", "2 - Warning", "3 - Info", "4 - Debug"] },
      ] });
    project.items.get(70)!.properties = { "Camera Number": "2", "Debug Level": "2 - Warning" };
    add(71, "Driveway Camera", "proxy", 70, "camera.c4i", { model: "Camera", driver_name: "Camera" });
    const cam = { modes: "SNAPSHOT, MJPEG", has_pan: "False", has_tilt: "False", has_zoom: "False", number_presets: "0", address_readonly: "False",
      default_http_port: "80", default_rtsp_port: "554", default_authentication_required: "True", default_authentication_type: "BASIC", default_username: "admin" };
    CAPS.set(70, cam);
  }
}

/** The amplifier's commands, as Control4's amp answers them (levels 0-100, none = 4294967295). */
function ampCommand(d: number, cmd: string, p: (n: string) => string): boolean {
  if (getVar(d, "AUDIO_OUTPUT_01_INPUT") == null) return false;
  if (cmd === "SET_INPUT_GAIN") {
    setVar(d, `INPUT_${(Number(p("INPUT")) % 1000) + 1}_GAIN`, String(Math.max(-12, Math.min(12, Math.round(Number(p("LEVEL")))))));
    return true;
  }
  const z = String((Number(p("OUTPUT")) % 1000) + 1).padStart(2, "0");
  const clamp = (n: number) => String(Math.max(0, Math.min(100, Math.round(n))));
  const level = (k: string) => `OUTPUT_${z}_${k}`;
  const flag = (k: string, on: boolean | null) => setVar(d, level(k), (on ?? getVar(d, level(k)) !== "1") ? "1" : "0");
  const LEVELS: Record<string, string> = { SET_VOLUME_LEVEL: "VOLUME_LEVEL", SET_BASS_LEVEL: "BASS_LEVEL", SET_TREBLE_LEVEL: "TREBLE_LEVEL", SET_BALANCE: "BALANCE_LEVEL" };
  const STEPS: Record<string, [string, number]> = { PULSE_VOL_UP: ["VOLUME_LEVEL", 2], PULSE_VOL_DOWN: ["VOLUME_LEVEL", -2], PULSE_BASS_UP: ["BASS_LEVEL", 4],
    PULSE_BASS_DOWN: ["BASS_LEVEL", -4], PULSE_TREBLE_UP: ["TREBLE_LEVEL", 4], PULSE_TREBLE_DOWN: ["TREBLE_LEVEL", -4] };
  if (cmd === "SET_INPUT") setVar(d, `AUDIO_OUTPUT_${z}_INPUT`, p("INPUT"));
  else if (cmd === "DISCONNECT_OUTPUT") setVar(d, `AUDIO_OUTPUT_${z}_INPUT`, "4294967295");
  else if (LEVELS[cmd]) setVar(d, level(LEVELS[cmd]), clamp(Number(p("LEVEL"))));
  else if (STEPS[cmd]) setVar(d, level(STEPS[cmd][0]), clamp(Number(getVar(d, level(STEPS[cmd][0])) ?? 0) + STEPS[cmd][1]));
  else if (/^(MUTE|LOUDNESS)_(ON|OFF|TOGGLE)$/.test(cmd)) {
    const [k, how] = cmd.split("_");
    flag(k, how === "TOGGLE" ? null : how === "ON");
  } else return false;
  return true;
}

/** The showcase devices' commands; false when the command is someone else's. */
function showcaseCommand(d: number, cmd: string, p: (n: string) => string): boolean {
  if (ampCommand(d, cmd, p)) return true;
  if (cmd === "SET_INPUT" && p("OUTPUT")) {
    setVar(d, `OUTPUT_${(Number(p("OUTPUT")) % 1000) + 1}_SOURCE`, String((Number(p("INPUT")) % 1000) + 1));
    return true;
  }
  if (getVar(d, "Brightness Percent") == null) return false;
  const level = (n: number) => { setVar(d, "Brightness Percent", String(Math.max(0, Math.min(100, Math.round(n))))); setVar(d, "LIGHT_STATE", n > 0 ? "1" : "0"); };
  const now = Number(getVar(d, "Brightness Percent"));
  if (cmd === "ON") level(now > 0 ? now : 100);
  else if (cmd === "OFF") level(0);
  else if (cmd === "TOGGLE") level(getVar(d, "LIGHT_STATE") === "1" ? 0 : now > 0 ? now : 100);
  else if (cmd === "SET_LEVEL" || cmd === "RAMP_TO_LEVEL") level(Number(p("LEVEL")));
  else if (cmd === "SET_BRIGHTNESS_TARGET") level(Number(p("LIGHT_BRIGHTNESS_TARGET")));
  else if (cmd === "SET_COLOR_TARGET") {
    const x = Number(p("LIGHT_COLOR_TARGET_X")), y = Number(p("LIGHT_COLOR_TARGET_Y")), mode = p("LIGHT_COLOR_TARGET_MODE") === "1" ? 1 : 0;
    const { h, s } = rgbToHsv(xyToRgb(x, y));
    setVar(d, "Current Color Chromaticity", `${x.toFixed(6)},${y.toFixed(6)},${mode}`);
    setVar(d, "Current Color Hue", String(Math.round(h)));
    setVar(d, "Current Color Saturation", String(Math.round(s * 100)));
    if (mode === 1) setVar(d, "Current CCT", String(xyToKelvin(x, y)));
  } else return false;
  return true;
}

/** What a command does to the fixture's state, roughly as the real devices would. */
/** Each room's last Watch and Listen source (`room:video`), for SELECT_LAST_WATCH/LISTEN. */
const lastSource = new Map<string, string>();

/** What an SR remote's settings commands change (seen on the Virtual Director). */
const REMOTE_SETTING: Record<string, [string, string]> = {
  SET_BACKLIGHT_LEVEL: ["DISPLAY_BACKLIGHT_LEVEL", "LEVEL"], SET_LIST_TIMEOUT: ["AWAKE_TIME", "TIMEOUT"],
  SET_WAKE_ON_MOTION: ["WAKE_ON_MOTION", "level"], SET_CHECK_IN_INTERVAL_TIMEOUT: ["CHECKING_INTERVAL_TIME", "TIMEOUT"],
};

function command(target: number, cmd: string, params: CommandParam[]): string[] {
  const d = owner(target);
  if (REMOTE_SETTING[cmd] && getVar(target, REMOTE_SETTING[cmd][0]) != null) {
    setVar(target, REMOTE_SETTING[cmd][0], params.find((x) => x.name === REMOTE_SETTING[cmd][1])?.value ?? "");
    return [];
  }
  const p = (n: string) => params.find((x) => x.name === n)?.value ?? "";
  if (showcaseCommand(d, cmd, p)) return [];
  if (timerCommand(item(target).driver, cmd, p("id"))) return [];
  if (item(target).kind === "room") {
    // Director's room: what it's watching or listening to, room off, its volume.
    const id = p("deviceid");
    if (cmd === "SELECT_VIDEO_DEVICE" || cmd === "SELECT_AUDIO_DEVICE") {
      const video = cmd === "SELECT_VIDEO_DEVICE";
      lastSource.set(`${target}:${video}`, id);
      setVar(target, "CURRENT_SELECTED_DEVICE", id);
      setVar(target, "CURRENT_VIDEO_DEVICE", video ? id : "0");
      setVar(target, "CURRENT_AUDIO_DEVICE", video ? "0" : id);
      setVar(target, "POWER_STATE", "1");
      setVar(target, "LAST_DEVICE_GROUP", video ? "watch" : "listen");
    } else if (cmd === "ROOM_OFF") {
      for (const n of ["CURRENT_SELECTED_DEVICE", "CURRENT_VIDEO_DEVICE", "CURRENT_AUDIO_DEVICE", "POWER_STATE"]) setVar(target, n, "0");
    } else if (cmd === "SET_VOLUME_LEVEL") setVar(target, "CURRENT_VOLUME", p("LEVEL"));
    else if (cmd === "PULSE_VOL_UP" || cmd === "PULSE_VOL_DOWN") {
      setVar(target, "CURRENT_VOLUME", String(Math.max(0, Math.min(100, Number(getVar(target, "CURRENT_VOLUME") ?? 0) + (cmd === "PULSE_VOL_UP" ? 1 : -1)))));
    } else if (cmd === "MUTE_ON" || cmd === "MUTE_OFF" || cmd === "MUTE_TOGGLE") {
      setVar(target, "IS_MUTED", cmd === "MUTE_ON" ? "1" : cmd === "MUTE_OFF" ? "0" : getVar(target, "IS_MUTED") === "1" ? "0" : "1");
    } else if (cmd === "SELECT_LAST_WATCH" || cmd === "SELECT_LAST_LISTEN") {
      // The room's last Watch or Listen source; the Apple TV when it has none yet.
      const video = cmd === "SELECT_LAST_WATCH";
      return command(target, video ? "SELECT_VIDEO_DEVICE" : "SELECT_AUDIO_DEVICE", [{ name: "deviceid", type: "INTEGER", value: lastSource.get(`${target}:${video}`) ?? "25" }]);
    } else if (!/^(PROGRAM_[A-D]|CUSTOM_[1-3]|CONTROL4)$/.test(cmd)) {
      // Anything else the room passes on to the source it has selected; the colour keys,
      // Custom 1-3 and CONTROL4 only fire the room's events.
      const to = Number(getVar(target, "CURRENT_SELECTED_DEVICE") ?? 0);
      if (to && project.items.has(to)) return command(to, cmd, [...params, { name: "ROOM_ID", type: "INTEGER", value: String(target) }]);
    }
    return [];
  }
  const clamp = (n: number) => String(Math.max(0, Math.min(100, Math.round(n))));
  const light = getVar(d, "LIGHT_LEVEL") != null;
  switch (cmd) {
    case "ON":
      if (light) { setVar(d, "LIGHT_LEVEL", getVar(d, "LIGHT_LEVEL") === "0" ? "100" : getVar(d, "LIGHT_LEVEL")!); setVar(d, "LIGHT_STATE", "1"); }
      else setVar(d, "POWER_STATE", "On");
      break;
    case "OFF":
      if (light) { setVar(d, "LIGHT_LEVEL", "0"); setVar(d, "LIGHT_STATE", "0"); }
      else setVar(d, "POWER_STATE", "Off");
      break;
    case "TOGGLE":
      return command(target, getVar(d, "LIGHT_STATE") === "1" ? "OFF" : "ON", params);
    case "SET_LEVEL":
    case "RAMP_TO_LEVEL":
      setVar(d, "LIGHT_LEVEL", clamp(Number(p("LEVEL"))));
      setVar(d, "LIGHT_STATE", Number(p("LEVEL")) > 0 ? "1" : "0");
      break;
    case "SET_VOLUME_LEVEL": setVar(d, "VOLUME_LEVEL", clamp(Number(p("LEVEL")))); break;
    case "PULSE_VOL_UP": setVar(d, "VOLUME_LEVEL", clamp(Number(getVar(d, "VOLUME_LEVEL") ?? 0) + 1)); break;
    case "PULSE_VOL_DOWN": setVar(d, "VOLUME_LEVEL", clamp(Number(getVar(d, "VOLUME_LEVEL") ?? 0) - 1)); break;
    case "MUTE_ON": setVar(d, "MUTE_STATE", "1"); break;
    case "MUTE_OFF": setVar(d, "MUTE_STATE", "0"); break;
    case "MUTE_TOGGLE": setVar(d, "MUTE_STATE", getVar(d, "MUTE_STATE") === "1" ? "0" : "1"); break;
    case "SET_INPUT": setVar(d, "CURRENT_INPUT", p("INPUT")); break;
    case "PLAY": setVar(d, "PLAY_STATE", "Playing"); break;
    case "PAUSE": setVar(d, "PLAY_STATE", "Paused"); break;
    case "STOP": setVar(d, "PLAY_STATE", "Stopped"); break;
    case "SET_SETPOINT_HEAT": setVar(d, "HEAT_SETPOINT_F", p("FAHRENHEIT")); break;
    case "SET_SETPOINT_COOL": setVar(d, "COOL_SETPOINT_F", p("FAHRENHEIT")); break;
    case "SET_MODE_HVAC":
      setVar(d, "HVAC_MODE", p("MODE"));
      setVar(d, "HVAC_STATE", /heat/i.test(p("MODE")) ? "Heating" : /cool/i.test(p("MODE")) ? "Cooling" : "Off");
      break;
    case "SET_MODE_FAN": setVar(d, "FAN_MODE", p("MODE")); break;
  }
  return [];
}

/** GetVariablesByDevice the way the backend hands it over: Director's XML as JSON, one
 *  `<variable deviceid variableid name …>value</variable>` per variable. */
function deviceVariables(id: number) {
  const vars = project.variables.filter((v) => v.device === id).map((v) => ({
    "@deviceid": String(v.device), "@variableid": String(v.id), "@name": v.name, "@type": String(v.var_type),
    "@readonly": v.readonly ? "1" : "0", "@hidden": v.hidden ? "1" : "0", "@description": v.description, "#text": v.value,
  }));
  return { "@name": "GetVariablesByDevice", ...(vars.length ? { variable: vars.length === 1 ? vars[0] : vars } : {}) };
}

/** A driver icon as an SVG data URL: a tile with the maker's initials. Only some .c4z files
 *  "have" one, so the generic icons get seen too. */
function mockIcon(file: string): string | null {
  if (!/\.c4z$/i.test(file) || /ecobee|epson/i.test(file)) return null;
  const doc = DRIVERS.find((d) => d.filename === file);
  const label = (doc?.manufacturer ?? file).replace(/[^A-Za-z]/g, "").slice(0, 2).toUpperCase() || "?";
  let h = 0;
  for (const c of file) h = (h * 31 + c.charCodeAt(0)) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">`
    + `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${h},62%,52%)"/><stop offset="1" stop-color="hsl(${(h + 40) % 360},62%,38%)"/></linearGradient></defs>`
    + `<rect width="32" height="32" rx="7" fill="url(#g)"/><text x="16" y="21" font-family="-apple-system,Segoe UI,sans-serif" font-size="13" font-weight="700" text-anchor="middle" fill="white">${label}</text></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

function outcome(a: Approval): Outcome {
  const msg: Record<Approval["status"], string> = {
    applied: "Approved and applied.",
    denied: a.note ? `The user declined this change: ${a.note}` : "The user declined this change. Ask what they want instead.",
    expired: "No one approved this within 15 minutes; nothing was changed.",
    failed: `Approved, but Director refused: ${a.error ?? ""}`,
    pending: "Still in progress.", applying: "Still in progress.",
  };
  return {
    status: a.status, message: msg[a.status], approval_id: a.id, changes: a.descriptions,
    created_item_ids: a.applied.flatMap((x) => x.created), restore_point: a.restore_point,
    verification: a.verification && { predicted_changes_seen: a.verification.matched, predicted_but_missing: a.verification.missing,
      other_changes_director_made: a.verification.side_effects.changes.length },
  };
}

/** What the app reads out of a driver file for the card; the preview makes it up from the name. */
function mockDriverFile(filename: string, source: string): DriverFile {
  const users = [...project.items.values()].filter((i) => i.driver === filename).length;
  const agent = exampleAgents.find((f) => f.filename === filename);
  if (agent) return {
    filename, source, name: agent.name, manufacturer: agent.manufacturer, model: agent.model, version: agent.version,
    control_method: agent.control_method, kb: agent.size / 1024, installed: installed.has(filename),
    installed_version: installed.has(filename) ? agent.version : null, in_use: users,
  };
  return {
    filename, source, name: filename.replace(/\.c4[zi]$/, "").replace(/_/g, " "), manufacturer: "Sony", model: null,
    version: 3, control_method: "ip", kb: 27, installed: true, installed_version: 1, in_use: users,
  };
}

/** The garage receiver's swap (IR .c4i to IP .c4z), as the app's planner maps it. */
function mockSwapPlan(old: number, next: number, overrides: SwapOverride[]): SwapPlan {
  const c = (owner: number, id: number, name: string, classes: string[], consumer = true, conn_type = 5): SwapConn => ({ owner, id, name, consumer, conn_type, classes });
  const row = (from: SwapConn, label: string, to: SwapConn | null, confidence: SwapMapping["confidence"], reason: string, candidates: SwapConn[] = []): SwapMapping =>
    ({ from, links: [{ device: 1, binding: 1, label, class: from.classes[0] }], to, confidence, reason, candidates: candidates.length ? candidates : to ? [to] : [], already: false });
  const hdmi = [c(next + 1, 1000, "BD", ["HDMI"]), c(next + 1, 1004, "VIDEO", ["COMPOSITE", "HDMI"]), c(next + 1, 1005, "SA-CD/CD", ["HDMI"])];
  let rows = [
    row(c(old, 1, "IR Sensor", ["IR_OUT"], true, 1), "Control4 EA-1 › IR OUT 2", c(next, 1, "IR Sensor", ["IR_OUT"], true, 1), "same", "same id and name"),
    row(c(old + 1, 1000, "BD", ["HDMI"]), "PS3 › Output", hdmi[0], "same", "same id and name", hdmi),
    row(c(old + 1, 1004, "CD", ["HDMI"]), "XBOX 360 › Output", hdmi[2], "name", "same name (id 1005 on the new driver)", hdmi),
    row(c(old + 1, 2000, "TV Out", ["HDMI"], false), "Roku TV › HDMI 3", c(next + 1, 2000, "Main Zone Video Out", ["HDMI"], false), "same", "same id, and the only one of its kind"),
    row(c(old + 1, 3006, "TV", ["DIGITAL_OPTICAL"], true, 6), "Roku TV › Digital Audio Out", c(next + 1, 3006, "TV", ["DIGITAL_OPTICAL"], true, 6), "same", "same id and name"),
    row(c(old + 1, 3007, "AM", ["RF_AM"], true, 6), "AM Radio › AM Radio", c(next + 2, 3007, "AM Antenna", ["RF_AM"], true, 6), "same", "same id and name"),
    row(c(old + 1, 3003, "SAT/CATV", ["STEREO"], true, 6), "Cable box › Audio Out", null, null, "more than one could fit; pick one", [c(next + 1, 3003, "SAT/CATV", ["STEREO"], true, 6), c(next + 1, 3005, "VIDEO", ["STEREO"], true, 6)]),
  ];
  rows = rows.map((r) => {
    const o = overrides.find((x) => x.from_owner === r.from.owner && x.from_id === r.from.id);
    if (!o) return r;
    const to = o.to_owner == null ? null : r.candidates.find((k) => k.owner === o.to_owner && k.id === o.to_id) ?? null;
    return { ...r, to, confidence: to ? "chosen" : null, reason: to ? "chosen" : "left on the old device (chosen)" };
  });
  return {
    old, new: next, old_name: item(old).name, new_name: item(next).name, mappings: rows,
    properties: [], renames: [[old + 1, `${item(old).name} (old)`], [next + 1, item(old).name]],
    code: [{ event: `${old}:1`, line: "When STR-DN840 turns on: Set Front Garage Lights to 40%", on_old: true }],
    notes: ["1 programming line(s) name the old device; the swap doesn't move them yet, so redo them on the new one",
            "Rooms' Watch and Listen lists are rebuilt from the connections; check them after"],
    changes: rows.filter((r) => r.to).length * 2 + 2,
  };
}

/** The release a mock OS update is installing, if one was started. */
let osUpdating: string | null = null;

/** The devices the mock Update Manager agent updates: the controller, a touch screen and a remote. */
function mockOsDevices() {
  const busy = osUpdating;
  const row = (id: number, name: string, room: string, kind: "controller" | "touch_screen" | "remote", model: string, address: string, version: string, percent: number) => ({
    id, name, room, kind, model, address, version, online: true, controller: kind === "controller",
    state: busy ? (percent >= 100 ? "Complete" : percent > 40 ? "Updating" : "Downloading") : "Idle",
    percent: busy ? percent : null, step: busy && percent < 100 ? { state: percent > 40 ? "upgrading" : "downloading", package: "navigator" } : null,
  });
  return [
    row(30, "Controller", "Equipment Closet", "controller", "ea1", "192.168.1.20", "3.3.3.660628-res", 35),
    row(52, "Kitchen touch screen", "Kitchen", "touch_screen", "ts-t4-tabletop8", "192.168.1.60", "3.3.3.660628-res", 62),
    row(61, "Living room remote", "Living", "remote", "sr260", "", "3.3.3.660628-res", 100),
  ];
}

/** Mirrors `Op::not_captured`: ops openComposer models but can't send until Composer's calls are seen. */
const NOT_CAPTURED: Partial<Record<Op["op"], string>> = {
  set_favorites: "a way to store one room's favorites (Composer only adds or resets them for every room)",
};

function checkDriverAgent(op: Extract<Op, { op: "add_driver_agent" }>, webApi: boolean) {
  if (!webApi) throw "DriverWorks agents require the controller web API.";
  if ([...project.items.values()].some((i) => i.driver?.toLowerCase() === op.driver.toLowerCase())) throw "The project already has that agent.";
  const known = exampleAgents.some((a) => a.filename === op.driver);
  const available = op.from_library
    ? !installed.has(op.driver) && library.some((f) => f.has_agent_proxy && f.filename === op.driver)
    : installed.has(op.driver);
  if (!known || !available) throw "Refresh the agent list.";
}

function propose(ops: Op[], reason: string | null, source: string, label?: string, undoOf?: string, review = false): Promise<Outcome> {
  if (!ops.length) throw "no changes were given";
  const uncaptured = ops.map((o) => NOT_CAPTURED[o.op]).find(Boolean);
  if (uncaptured) throw `openComposer can't send this yet: ${uncaptured} hasn't been captured from Composer, so nothing was sent. Make this change in Composer for now.`;
  const d = config.directors.find((x) => x.id === config.active_director);
  if (!d) throw "no Director is set up: add one in Directors";
  if (d.mode === "read_only") throw `${d.name} is read-only in openComposer; switch it to “approve each write” in Directors to allow changes`;
  ops = ops.flatMap((op): Op[] => {
    if (op.op !== "add_driver_agent") return [op];
    checkDriverAgent(op, d.web_api);
    if (!op.from_library) return [op];
    if (d.mode === "approve") review = true;
    return [{ op: "install_driver", filename: op.driver, source: "the driver library" }, op];
  });
  const changes = predict(ops);
  const summary = { added: 0, removed: 0, changed: 0 };
  for (const c of changes) summary[c.kind.endsWith("_added") ? "added" : c.kind.endsWith("_removed") ? "removed" : "changed"]++;
  const a: Approval = {
    id: `ap-${Date.now().toString(36)}-${approvals.length}`, created: now(), decided: null, director_id: d.id, director_name: d.name, project: project.name,
    source, reason, ops, descriptions: label ? [label] : ops.map(describe), diff: { changes, summary }, status: "pending",
    note: null, error: null, applied: [], restore_point: null, verification: null, undo: null, undo_of: undoOf ?? null,
    drivers: ops.flatMap((o) => o.op === "install_driver" || o.op === "update_driver" ? [mockDriverFile(o.filename, o.source)] : []),
  };
  approvals.unshift(a);
  // The user's own UI actions apply straight away (as a trusted "auto" Director does); only an
  // agent's change, or a reviewed batch (undo, driver swap, scene import), waits for its card.
  const auto = d.mode === "bypass" || ((d.mode === "auto" || source === "You (openComposer)") && !review);
  if (auto) {
    const done = new Promise<Outcome>((resolve) => waiting.set(a.id, resolve));
    void decide(a.id, true, null);
    return done;
  }
  emit("approval", a);
  emit("attention", { kind: "approval", id: a.id, title: a.descriptions[0] ?? null });
  return new Promise((resolve) => waiting.set(a.id, resolve));
}

async function decide(id: string, approve: boolean, note: string | null): Promise<boolean> {
  const a = approvals.find((x) => x.id === id);
  if (!a || a.status !== "pending") return false;
  const resolve = waiting.get(id);
  waiting.delete(id);
  a.decided = now();
  a.note = note;
  const finish = () => {
    emit("approval", a);
    resolve?.(outcome(a));
    agentFollowUp(a);
  };
  if (!approve) {
    a.status = "denied";
    finish();
    return true;
  }
  a.status = "applying";
  emit("approval", a);
  void (async () => {
    // The controller round-trip, not the restore write: the change shows as soon as this lands.
    await sleep(120);
    // The preview only knows how to take a rename back; the app plans every kind of change.
    const back = a.ops.flatMap((op): Op[] => (op.op === "rename_item" ? [{ op: "rename_item", id: op.id, name: item(op.id).name }] : []));
    const left = a.ops.filter((op) => op.op !== "rename_item").map(describe);
    try {
      // Another card may already have installed or added this agent.
      for (const op of a.ops) {
        if (op.op === "add_driver_agent") checkDriverAgent(op, !!config.directors.find((d) => d.id === a.director_id)?.web_api);
      }
      // Device 0 in an identify is the device this same approval just added.
      let made: number | undefined;
      a.applied = a.ops.map((op) => {
        const created = apply(op.op === "add_network_binding" && op.device === 0 && made != null ? { ...op, device: made } : op);
        if (op.op === "add_device") made = created[0];
        return { created, notes: [] };
      });
      a.status = "applied";
      undoOps.set(a.id, back);
      a.undo = a.undo_of ? null : { changes: back.length, not_undone: back.length ? left : [], undone_by: null };
      const added = a.diff.changes.find((c) => c.kind === "item_added");
      a.verification = {
        matched: a.diff.changes.length,
        missing: [],
        // Director adds its own variables to a new device; show that as an unpredicted follow-up.
        side_effects: added && added.kind === "item_added" && added.item.item_kind === "device"
          ? { summary: { added: 1, removed: 0, changed: 0 }, changes: [{ kind: "variable_added", owner: added.item, id: 1000, name: "POWER_STATE", value: "Off" }] }
          : { summary: { added: 0, removed: 0, changed: 0 }, changes: [] },
      };
    } catch (e) {
      a.status = "failed";
      a.error = String(e);
    }
    // Settle the caller and show the applied project right away; the restore point follows, off
    // the critical path, so the edit never waits on a backup being written.
    finish();
    emit("project-changed", { director: a.director_id });
    if (a.status === "applied") {
      void (async () => {
        await sleep(1300);
        const stamp = new Date().toISOString().slice(0, 19).replace("T", " ").replace(/:/g, "");
        const file = `${project.name} ${stamp} before change.c4p`;
        a.restore_point = `${BACKUPS[0].path.replace(/[^/]*$/, "")}${file}`;
        restorePoints.unshift({ ...BACKUPS[0], file, path: a.restore_point, created: new Date().toLocaleString() });
        emit("approval", a);
        emit("backups", backups());
      })();
    }
  })();
  return true;
}

const backups = (): BackupInfo[] => [...restorePoints, ...BACKUPS];

/** Drivers "updated" in this session drop out of the next check. */
const updatedDrivers: string[] = [];

/** What check_driver_updates finds in the fixture project: two .c4z updates (one from each
 *  database) and a .c4i one that can't be done in place. */
function driverUpdateCheck(): DriverUpdateCheck {
  const using = (f: string) => [...project.items.values()].filter((i) => i.driver === f).map((i) => i.id);
  const all: DriverUpdate[] = [
    { filename: "lg_webos_tv.c4z", name: "LG webOS TV", current: 12, latest: 15, source: "control4", from: "online", release: null, notes_url: null, devices: using("lg_webos_tv.c4z"), in_place: true },
    { filename: "ecobee_thermostat.c4z", name: "ecobee Thermostat", current: 210, latest: 214, source: "openc4drivers", from: "registry:ecobee_thermostat@v2.1.4",
      release: "v2.1.4", notes_url: "https://github.com/example/ecobee/releases/tag/v2.1.4", devices: using("ecobee_thermostat.c4z"), in_place: true },
    { filename: "control4_dimmer_gen3.c4i", name: "Control4 C4-DIM-Gen3", current: 101, latest: 104, source: "control4", from: "online", release: null, notes_url: null, devices: using("control4_dimmer_gen3.c4i"), in_place: false },
  ];
  const updates = all.filter((u) => !updatedDrivers.includes(u.filename));
  return { updates, up_to_date: ["sonos_amp.c4z", "denon_avr_x3800h.c4z", ...updatedDrivers], unknown: 9, ambiguous: [], checked: 14,
    sources: { control4: { ok: true }, openc4drivers: { ok: true } } };
}

/** What undoing each applied change proposes. */
const undoOps = new Map<string, Op[]>();

async function undoChange(id: string): Promise<Outcome> {
  const a = approvals.find((x) => x.id === id);
  if (!a || a.status !== "applied") throw "only an applied change can be undone";
  if (a.undo?.undone_by) throw "this change was already undone";
  const ops = undoOps.get(id) ?? [];
  if (!ops.length) throw "nothing in this change can be undone with changes; load its restore point instead";
  const r = await propose(ops, `Undo “${a.descriptions[0] ?? "a change"}”`, "You (openComposer)", undefined, id, true);
  if (r.status === "applied" && a.undo) {
    a.undo.undone_by = r.approval_id;
    emit("approval", a);
  }
  return r;
}

/** A scenes file as `export_scenes` writes one, for the preview. */
const SCENE_FILE: SceneFile = {
  format: "opencomposer.lighting-scenes", version: 1, project: "Lake Cabin",
  scenes: [{ name: "Dinner", lights: [{ name: "Pendants", room: "Kitchen", steps: [{ delay_ms: 0, level: 40, rate_ms: 2000, color: null }] }] }],
};

// ---- the agent ---------------------------------------------------------------------------------

function conv(id: string): ConversationInfo {
  const c = conversations.find((x) => x.id === id);
  if (!c) throw "no such conversation";
  return c;
}

const push = (c: ConversationInfo, e: Entry) => {
  c.entries.push(e);
  emit("agent", c);
};

async function stream(c: ConversationInfo, text: string) {
  const e: Entry = { role: "assistant", text: "", streaming: true };
  c.entries.push(e);
  for (let i = 0; i < text.length && c.busy; i += 4) {
    e.text = text.slice(0, i + 4);
    emit("agent", c);
    await sleep(28);
  }
  e.streaming = false;
  emit("agent", c);
}

/** When a decision lands on a proposal the agent is waiting for, finish its turn. */
function agentFollowUp(a: Approval) {
  if (a.source !== "In-app agent") return;
  for (const c of conversations) {
    const t = [...c.entries].reverse().find((e) => e.role === "tool" && /(propose_changes|add_driver)$/.test(e.name) && e.output == null);
    if (!t || t.role !== "tool") continue;
    t.output = outcome(a);
    emit("agent", c);
    void (async () => {
      await sleep(400);
      await stream(c, a.status === "applied"
        ? `Done. The change is applied and Director confirmed ${a.verification?.matched ?? 0} predicted change(s). A restore point was saved first, in case you want to roll back.`
        : `Understood, I won't make that change.${a.note ? ` You said: “${a.note}”. ` : " "}What would you like instead?`);
      c.busy = false;
      c.cost_usd += 0.0061;
      emit("agent", c);
    })();
    return;
  }
}

/** Run a tool call the way the transcript shows one: the call, a pause, its answer. */
async function tool(c: ConversationInfo, name: string, input: unknown, run: () => unknown) {
  const t: Entry = { role: "tool", id: `t-${Date.now()}-${name}`, name, input, output: null, is_error: false };
  push(c, t);
  await sleep(450);
  try {
    t.output = run();
  } catch (e) {
    t.output = String(e);
    t.is_error = true;
  }
  emit("agent", c);
  return t.output;
}

const TABS = ["properties", "connections", "network", "variables", "events"] as const;

/** The tab a request is about, from its words. */
function tabFor(text: string): (typeof TABS)[number] | undefined {
  if (/connect|wired|wiring|hdmi|\bir\b|input/i.test(text)) return "connections";
  if (/network|\bip\b|identif|address/i.test(text)) return "network";
  if (/program|event|when /i.test(text)) return "events";
  if (/variable/i.test(text)) return "variables";
  if (/propert|setting/i.test(text)) return "properties";
  return undefined;
}

/** The project item a request names, longest name first ("Living Receiver" over "Living"). */
function mentioned(text: string): MItem | undefined {
  const t = text.toLowerCase();
  return [...project.items.values()]
    .filter((i) => i.kind !== "proxy" && i.kind !== "project" && t.includes(i.name.toLowerCase()))
    .sort((a, b) => b.name.length - a.name.length)[0];
}

/** How an item is wired, one line per connection that goes somewhere. */
function wiring(id: number): string[] {
  const it = item(id);
  return [id, ...it.children].flatMap((x) => connectionsOf(x).flatMap((c) =>
    c.connected_to.map((p) => `- **${c.name}** ${c.role === "input" ? "←" : "→"} ${p.device.name} › ${p.connection ?? `#${p.binding}`}`)));
}

/** A turn from the Design ask bar: it knows what you're looking at, can point the window at
 *  something else (ui_show), and proposes changes to "this". */
async function designTurn(c: ConversationInfo, text: string) {
  const ctx = (await tool(c, "ui_context", {}, () => uiContext ?? { note: "the window hasn't reported what it shows" })) as UiContext | null;
  if (!c.busy) return;
  const here = ctx?.item ? project.items.get(ctx.item.id) : undefined;
  const target = mentioned(text);
  const tab = tabFor(text);
  const rename = /\brename (?:this|it)?\s*(?:to|as)\s+[“"']?(.+?)[”"']?\s*$/i.exec(text);

  if (rename && here && here.kind !== "project") {
    const to = rename[1].trim();
    await stream(c, `Renaming **${here.name}** to **${to}**. Approve it below.`);
    const ops: Op[] = [{ op: "rename_item", id: here.id, name: to }];
    push(c, { role: "tool", id: `t-${Date.now()}`, name: "propose_changes", input: { ops, reason: "Rename as asked." }, output: null, is_error: false });
    void propose(ops, "Rename as asked.", "In-app agent").catch((e) => push(c, { role: "error", text: String(e) }));
    return;
  }
  if (target && target.id !== here?.id) {
    const show = { item: target.id, tab, approvals: false };
    await tool(c, "ui_show", show, () => {
      emit("ui-command", show);
      return { ok: true, shown: show };
    });
    const lines = wiring(target.id);
    await stream(c, [
      `I've selected **${target.name}** in ${roomOf(target.id)?.name ?? "the project"}${tab ? ` and opened its *${tab}* tab` : ""}.`,
      "",
      ...(lines.length ? ["It's wired like this:", ...lines] : ["It has no connections yet."]),
    ].join("\n"));
  } else if (here) {
    const d = (await tool(c, "get_item", { id: here.id }, () => itemDetail(here.id))) as ItemDetail;
    const lines = wiring(here.id);
    await stream(c, [
      `**${d.name}** is a ${d.kind}${d.device ? ` (${d.device.manufacturer} ${d.device.model}, driver \`${d.driver}\`)` : ""}${d.room && d.kind !== "room" ? `, in ${d.room}` : ""}.`,
      "",
      ...(d.kind === "room" ? [`It holds ${plural(d.children.length, "item")}: ${d.children.map((x) => x.name).join(", ") || "nothing yet"}.`]
        : lines.length ? ["Connections:", ...lines] : ["Nothing is connected to it yet."]),
      ...(d.network.length ? ["", `On the network at \`${d.network[0].address}\` (${d.network[0].status}).`] : []),
      "",
      "Try *“show me the Theater Receiver's connections”* or *“rename this to …”*.",
    ].join("\n"));
  } else {
    await stream(c, "Nothing is selected, so I looked at the whole project: **Main House** has 4 rooms and 10 devices. Name something, like *“show me the Bedroom TV”*, and I'll bring it up.");
  }
  c.busy = false;
  c.cost_usd += 0.0039;
  emit("agent", c);
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

async function agentTurn(c: ConversationInfo, raw: string) {
  if (c.tools == null) {
    c.tools = 17;
    push(c, { role: "status", text: `Connected to ${c.provider === "claude" ? "Claude" : "Codex"}${c.model ? ` · ${c.model}` : ""} · 17 openComposer tools` });
  }
  await sleep(500);
  const { context, text } = splitContext(raw);
  if (context) return designTurn(c, text);
  const wantsChange = /\b(rename|call it|name it)\b/i.test(text);
  const t: Entry = { role: "tool", id: `t-${Date.now()}`, name: "find_items", input: { query: "Kitchen" }, output: null, is_error: false };
  push(c, t);
  await sleep(600);
  t.output = { matches: [{ id: 30, name: item(30).name, kind: "device", driver: item(30).driver, path: path(30) }] };
  emit("agent", c);
  if (!c.busy) return;
  if (wantsChange) {
    await stream(c, "I found **Kitchen Lights** (#30). Proposing the rename now. You'll see the card below.");
    const ops: Op[] = [{ op: "rename_item", id: 30, name: "Kitchen Pendants" }];
    push(c, { role: "tool", id: `t-${Date.now()}`, name: "propose_changes", input: { ops, reason: "Rename as asked." }, output: null, is_error: false });
    void propose(ops, "Rename as asked.", "In-app agent").catch((e) => push(c, { role: "error", text: String(e) }));
    return;
  }
  await stream(c, [
    `Here's what I found for “${text.slice(0, 40)}”:`, "",
    `- **${item(30).name}** in *Kitchen*: \`${item(30).driver}\`, level **65%**`,
    "- Programmed from the **Kitchen Keypad** (button 1 toggles it) and the **Scheduler** at sunset.", "",
    "Ask me to *rename* it to see an approval card here in the chat.",
  ].join("\n"));
  c.busy = false;
  c.cost_usd += 0.0043;
  emit("agent", c);
}

// ---- the command router ------------------------------------------------------------------------

type Args = Record<string, unknown>;

function ensureSession(): string {
  if (!identity.loaded) throw "no client certificate yet: import a certificate and its key (or a .p12) in Settings";
  const id = config.active_director;
  if (!id) throw "no Director is set up: add one in Directors";
  if (!connected.has(id)) {
    connected.add(id);
    emit("director", { id, connected: true, info: info(id) });
  }
  return id;
}

async function act(name: ActionName, a: Args): Promise<unknown> {
  if (DRIVER_DEV_ACTIONS.has(name)) return driverDevAct(name, a, sleep, (what, summary) => log("You (openComposer)", what, summary));
  if (CAMERA_ACTIONS.has(name)) return camerasAct(name, a, sleep);
  if (PROJECT_ACTIONS.has(name)) return projectAct(name, a, sleep, project.name);
  switch (name) {
    case "controller_action":
      // A restart applies a broker chain change that's waiting for one.
      if ((a.change as { action?: string } | undefined)?.action === "reboot") brokerPending = false;
      return systemAct(name, a, sleep, (what, summary) => log("You (openComposer)", what, summary));
    case "controller_system":
    case "controller_net_test":
    case "log_level":
      return systemAct(name, a, sleep, (what, summary) => log("You (openComposer)", what, summary));
    case "list_controller_files":
    case "read_controller_file":
    case "download_controller_file":
    case "change_controller_file":
      return filesAct(name, a, sleep, (what, summary) => log("You (openComposer)", what, summary));
    case "speed_test_settings":
      config.speed_test = { endpoint: a.endpoint as SpeedTestEndpoint, download_url: String(a.download_url ?? ""), upload_url: String(a.upload_url ?? "") };
      emit("config", config);
      return { speed_test: config.speed_test };
    case "speed_test":
    case "speed_test_history":
      return speedAct(name, a, sleep, config.speed_test?.endpoint ?? "cloudflare", config.directors.find((d) => d.id === config.active_director)?.name ?? null);
    case "wifi_channels":
      return wifiAct(sleep, zigbeeOverview(undefined).meshes.map((m) => ({ server: m.server, name: m.name, channel: m.channel })).filter((z): z is { server: number; name: string; channel: number } => z.channel != null));
    case "lan_terminal_open":
    case "lan_terminal_input":
    case "lan_terminal_resize":
    case "lan_terminal_close":
    case "lan_logins":
    case "forget_lan_login":
    case "forget_host_key":
      return lanAct(name, a, (e) => emit("lan-terminal-output", e), (e) => emit("lan-terminal-exit", e));
    case "project_handover_check":
      await sleep(700);
      return handover(path, [...leftover], (a.checks as string[] | undefined) ?? []);
    case "project_handover_export":
      await sleep(300);
      return { path: a.path, format: a.format ?? "markdown" };
    case "mqtt_watch":
    case "mqtt_snapshot":
    case "mqtt_subscribe":
    case "mqtt_publish":
    case "network_scan":
    case "network_scan_stop":
    case "doctor":
    case "doctor_export":
      return toolsAct(name, a, sleep, (what, summary) => log("You (openComposer)", what, summary),
        (ip) => project.network.filter((n) => n.address_type === 1 && n.address === ip).map((n) => ({ id: n.device, name: item(n.device).name, path: path(n.device) })),
        () => approvals.filter((x) => x.status === "pending").map((x) => `${x.director_name} (from ${x.source}): ${x.descriptions.join("; ")}`));
    case "discover_sddp": {
      await sleep(Math.min(Number(a.seconds ?? 4), 4) * 400);
      return { devices: SDDP.map((s): Announcement => ({ kind: "200 OK", primary_proxy: "", proxies: [], config_url: "", max_age: 1800,
        headers: { Host: s.host, Type: s.device_type }, ...s })) };
    }
    case "detect_sidecar":
      await sleep(250);
      // The fixture backend has no real network: show the "nothing found" shape so the
      // Connect screen's sidecar section can be looked at without a controller.
      return { detected: false, any_reachable: false, sessions: [],
        note: "No Composer remote-support relay found on this computer." };
    case "search_drivers": {
      await sleep(350);
      const text = String(a.text ?? "").toLowerCase();
      const st = a.search_type as string | undefined;
      const hits = DRIVERS.filter((d) => st
        ? d.search_types.some((t) => st.startsWith(t) || t.startsWith(st))
        : !text || text.split(/\s+/).every((w) => `${d.name} ${d.manufacturer} ${d.model} ${d.filename}`.toLowerCase().includes(w)));
      const shown = hits.slice(0, Number(a.rows ?? 20));
      const count = (src: string) => hits.filter((d) => d.source === src).length;
      return { total: hits.length, drivers: shown,
        sources: { control4: { total: count("control4"), shown: shown.filter((d) => d.source === "control4").length },
          openc4drivers: { total: count("openc4drivers"), shown: shown.filter((d) => d.source === "openc4drivers").length } } };
    }
    case "check_driver_updates": {
      await sleep(900);
      return driverUpdateCheck();
    }
    case "browse_drivers":
      await sleep(300);
      return online.browse(a);
    case "download_drivers":
      await sleep(200);
      log("You (openComposer)", "download_drivers", a.all ? "every result" : `${(a.drivers as unknown[] | undefined)?.length ?? 0} drivers`);
      return online.download(a);
    case "driver_downloads":
      return online.status(String(a.action ?? "status"));
    case "update_drivers": {
      await sleep(600);
      const all = driverUpdateCheck().updates;
      const picks = (a.drivers as { filename: string; from: string }[] | undefined)?.length
        ? (a.drivers as { filename: string; from: string }[]) : all.filter((u) => u.in_place).map((u) => ({ filename: u.filename, from: u.from }));
      const skipped = all.filter((u) => !u.in_place && picks.some((p) => p.filename === u.filename))
        .map((u) => ({ filename: u.filename, status: "not_in_place", message: `version ${u.latest} is out, but a .c4i driver can't be updated in place; add the new version and swap it in` }));
      // The batch as the backend lists it: the LG one restarts Director, the ecobee one wants a
      // newer OS than the fixture controller's, so it starts unticked.
      const rows: BatchRow[] = all.filter((u) => u.in_place && picks.some((p) => p.filename === u.filename)).map((u): BatchRow => ({
        filename: u.filename, name: u.name, current: u.current, new_version: String(u.latest), from: u.from,
        source: u.from === "online" ? "Control4's driver database (checksum verified)" : `the open registry (${u.from.slice(9)}, checksum verified)`,
        devices: u.devices.map((id) => ({ id, name: project.items.get(id)?.name ?? `#${id}`, room: null })),
        restart: u.filename.startsWith("lg_"),
        flags: u.filename.startsWith("lg_")
          ? [{ kind: "restart", message: "Director restarts to load it; every device drops off for a minute or so", risky: false }]
          : u.filename.startsWith("ecobee") ? [{ kind: "newer_os", message: "needs OS 3.4.0 or later; this controller runs 3.3.3", risky: true }] : [],
      }));
      if (a.preview) {
        return { status: rows.length ? "preview" : "nothing_to_update", message: `${rows.length} drivers can be updated; nothing was changed.`, controller_os: "3.3.3.665830-res",
          drivers: rows, restart: rows.some((r) => r.restart), risky: rows.filter((r) => r.flags.some((f) => f.risky)).length, skipped };
      }
      const ops: Op[] = picks.filter((p) => !skipped.some((k) => k.filename === p.filename)).map((p) => ({
        op: "update_driver", filename: p.filename, agent: 100004, restart: false,
        source: p.from === "online" ? "Control4's driver database (checksum verified)" : `the open registry (${p.from.slice(9)}, checksum verified)`,
      }));
      if (!ops.length) return { status: "nothing_to_update", message: "Every driver is up to date.", skipped };
      log("You (openComposer)", "update_drivers", picks.map((p) => p.filename).join(", "));
      const o = await propose(ops, (a.reason as string) ?? `Update ${ops.length} driver${ops.length === 1 ? "" : "s"} to the newest version.`, "You (openComposer)");
      if (o.status === "applied") updatedDrivers.push(...picks.map((p) => p.filename));
      const report: BatchReportRow[] = [
        ...rows.map((r) => o.status === "applied"
          ? { filename: r.filename, name: r.name, from_version: r.current, to_version: r.new_version, status: "updated" as const, message: `every device runs version ${r.new_version}`, devices: r.devices.length, devices_updated: r.devices.length }
          : { filename: r.filename, name: r.name, from_version: r.current, to_version: r.new_version, status: "not_sent" as const, message: "The change wasn't approved, so nothing was sent.", devices: r.devices.length, devices_updated: 0 }),
        ...skipped.map((k) => ({ filename: k.filename, status: "skipped" as const, message: k.message, skipped_because: k.status })),
      ];
      return { ...o, skipped, drivers: rows, report };
    }
    case "list_backups":
      return { backups: backups() };
    case "library_drivers":
      return { drivers: library };
    case "import_driver": {
      await sleep(300);
      const path = String(a.path);
      const file = path.split(/[\\/]/).pop() ?? path;
      if (!/\.(c4z|c4i)$/i.test(file)) throw `${file} isn't a driver file (.c4z or .c4i)`;
      const doc = DRIVERS.find((d) => d.filename.toLowerCase() === file.toLowerCase());
      const d: LibraryDriver = exampleAgents.find((x) => x.filename === file.toLowerCase()) ?? {
        filename: file, name: doc?.name ?? file.replace(/\.c4[zi]$/i, "").replace(/[_-]+/g, " "), manufacturer: doc?.manufacturer ?? "",
        model: doc?.model ?? "", version: doc?.version ?? 1, creator: doc?.creator ?? "", control_method: doc?.control_method ?? "",
        search_types: doc?.search_types ?? [], proxies: doc?.proxies ?? [], network_bindings: [6001], size: 96_512,
        path: `~/Library/Application Support/com.openComposer.openComposer/drivers/${file}`, source: "library",
      };
      library = [...library.filter((x) => x.filename.toLowerCase() !== file.toLowerCase()), d];
      log("You (openComposer)", "import_driver", path);
      return d;
    }
  }
  ensureSession();
  switch (name) {
    case "director_info":
      return { id: config.active_director, mode: "approve", info: info(config.active_director!) };
    case "project_overview": {
      const all = [...project.items.values()];
      const count = (k: string) => all.filter((i) => i.kind === k).length;
      return {
        project: project.name,
        counts: { rooms: count("room"), devices: count("device"), agents: count("agent"), connections: project.bindings.length,
          network_bindings: project.network.length, events_with_programming: project.programming.size },
        rooms: all.filter((i) => i.kind === "room").map((r) => ({ id: r.id, name: r.name, location: ancestors(r.id).map((x) => x.name).join(" › "),
          devices: r.children.map(item).filter((d) => d.kind === "device").map((d) => ({ id: d.id, name: d.name, driver: d.driver })) })),
        agents: all.filter((i) => i.kind === "agent").map((x) => ({ id: x.id, name: x.name, driver: x.driver })),
      };
    }
    case "refresh_project":
      await sleep(400);
      emit("project-changed", { director: config.active_director ?? "" });
      return { project: project.name, items: project.items.size };
    case "project_tree":
      await sleep(150);
      return { tree: tree(1), project: project.name };
    case "find_items": {
      const q = String(a.query ?? "").toLowerCase();
      return { matches: [...project.items.values()]
        .filter((i) => (!a.kind || i.kind === a.kind) && (i.name.toLowerCase().includes(q) || !!i.driver?.toLowerCase().includes(q)))
        .map((i) => ({ id: i.id, name: i.name, kind: i.kind, driver: i.driver, path: path(i.id) })) };
    }
    case "camera": {
      const id = Number(a.id);
      const dev = item(id).kind === "proxy" ? item(id).parent ?? id : id;
      if (!item(dev).children.some((c) => item(c).driver === "camera.c4i") && item(id).driver !== "camera.c4i") throw `item ${id} isn't a camera`;
      await sleep(150);
      const caps = CAPS.get(dev) ?? {};
      const cp = cameraProps;
      const modes = (caps.modes ?? "").split(",").map((m) => m.trim().toUpperCase()).filter(Boolean);
      return {
        proxy: dev + 1, device: dev,
        settings: { address: cp.address, http_port: Number(cp.http_port), https_port: Number(cp.https_port), rtsp_port: Number(cp.rtsp_port),
          use_https: cp.use_https === "True", publicly_accessible: cp.publicly_accessible === "True", snapshot_refresh_rate: Number(cp.snapshot_refresh_rate),
          authentication_required: cp.authentication_required === "True", authentication_type: cp.authentication_type, username: cp.username,
          has_password: !!cp.password, aspect_ratio: cp.aspect_ratio, aspect_ratios: ["16x9", "4x3"], dynamic_snapshot_urls: false, dynamic_stream_urls: false },
        capabilities: { video: modes.some((m) => m.includes("H264")), modes, address_readonly: false, http_port_readonly: false, show_test_url: true,
          pan: false, tilt: false, zoom: false, home: false, presets: 0,
          defaults: { http_port: 80, rtsp_port: 554, authentication_required: true, authentication_type: "BASIC", username: "admin", password: "admin" } },
      };
    }
    case "camera_url": {
      await sleep(200);
      const stream = String(a.stream);
      const [w, h] = [Number(a.width ?? (stream === "snapshot" ? 640 : 320)), Number(a.height ?? (stream === "snapshot" ? 480 : 240))];
      const fps = stream === "snapshot" ? null : Number(a.fps ?? (stream === "mjpeg" ? 5 : 15));
      const path = stream === "snapshot" ? "wps-cgi/jpg/image.cgi" : stream === "mjpeg" ? "wps-cgi/mjpg/video.cgi" : "h264";
      const query = `${path}?camera=2&username=viewer&password=fixture-pass`;
      const cp = cameraProps;
      const url = stream === "video" ? `rtsp://${cp.address}:${cp.rtsp_port}/${query}`
        : cp.use_https === "True" ? `https://${cp.address}:${cp.https_port}/${query}` : `http://${cp.address}:${cp.http_port}/${query}`;
      return { stream, width: w, height: h, fps, url, shown: url.replace("fixture-pass", "••••") };
    }
    case "set_camera": {
      const id = Number(a.id);
      const proxy = item(id).driver === "camera.c4i" ? id : item(id).children.find((c) => item(c).driver === "camera.c4i");
      if (proxy == null) throw `item ${id} isn't a camera`;
      const ops: Op[] = (a.changes as { setting: CameraSetting; value: string }[])
        .filter((c) => cameraProps[c.setting] !== c.value)
        .map((c) => ({ op: "set_camera_setting" as const, camera: proxy, setting: c.setting, value: c.value, before: c.setting === "password" ? null : cameraProps[c.setting] }));
      if (!ops.length) return { status: "unchanged", message: "The camera already has those settings." };
      return propose(ops, (a.reason as string | undefined) ?? null, "You (openComposer)");
    }
    case "camera_snapshot": {
      await sleep(700);
      const [w, h] = [Number(a.width ?? 640), Number(a.height ?? 360)];
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`
        + `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#6b7f99"/><stop offset=".55" stop-color="#3d4a5c"/><stop offset="1" stop-color="#2a2f36"/></linearGradient></defs>`
        + `<rect width="100%" height="100%" fill="url(#g)"/><path d="M0 ${h * .72} L${w * .45} ${h * .58} L${w} ${h * .7} L${w} ${h} L0 ${h}Z" fill="#23272d"/>`
        + `<rect x="${w * .58}" y="${h * .38}" width="${w * .22}" height="${h * .22}" fill="#1b1e22"/><text x="12" y="22" fill="#fff" font-family="monospace" font-size="14">CAM 2  ${new Date().toLocaleString()}</text></svg>`;
      return { image: `data:image/svg+xml;base64,${btoa(svg)}`, width: w, height: h, bytes: svg.length, shown: "http://192.168.1.107:80/wps-cgi/jpg/image.cgi?camera=2&username=viewer&password=••••" };
    }
    case "project_report": {
      await sleep(350);
      const lighting = [...project.items.values()].find((i) => /adv_lighting/.test(i.driver ?? ""));
      const view = lighting ? agentView(lighting.id, lighting.driver, lighting.name, agentCtx) : null;
      const r = mockReport(a.kind as ReportKind, {
        project, roomOf, connections: connectionRows(null),
        events: ((await act("get_programming", {})) as { events: ReportCtx["events"] }).events,
        scenes: (view as unknown as { data?: { scenes?: ReportCtx["scenes"] } } | null)?.data?.scenes ?? [],
        zigbee: zigbeeOverview(),
        schedules: peopleSchedules().map((e) => ({ id: e.id, name: e.spec.name, when: `${repeatText(e.spec)}, ${timeText(e.spec)}${e.spec.enabled ? "" : " (switched off for now)"}` })),
        branding: { dealer: config.reports?.dealer || null, contact: config.reports?.contact || null, logo: config.reports?.logo ?? null },
      });
      if (a.format === "json") return { report: r };
      if (a.format === "csv") {
        const t = r.sections.flatMap((x) => x.blocks).find((b) => b.type === "table" && b.id === a.table);
        if (!t || t.type !== "table") throw `the ${r.title.toLowerCase()} has no table ${String(a.table)}`;
        return { table: t.id, title: t.title, rows: t.rows.length, path: a.path ?? null };
      }
      return { kind: r.kind, title: r.title, path: a.path ?? null };
    }
    case "get_item":
      await sleep(120);
      return itemDetail(Number(a.id));
    case "list_connections": {
      const cls = (a.class as string | undefined)?.toUpperCase();
      return { connections: connectionRows((a.device as number | undefined) ?? null, cls, !!a.unconnected_only) };
    }
    case "get_variables": {
      const owner = (d: number) => (d === 100001 ? "Variables" : project.items.get(d)?.name ?? `#${d}`);
      return { variables: project.variables
        .filter((x) => (a.device == null || a.device === x.device) && (a.hidden || !x.hidden))
        .map((x) => ({ device: x.device, id: x.id, name: x.name, owner: owner(x.device), type: x.var_type,
          type_name: ({ 1: "String", 2: "Number", 3: "Float", 4: "Boolean" } as Record<number, string>)[x.var_type] ?? "Other",
          readonly: x.readonly, hidden: x.hidden, value: x.value, programmable: [1, 2, 3, 4].includes(x.var_type) })) };
    }
    case "get_programming":
      return { events: [...project.programming.entries()]
        .map(([k, lines]) => [k.split(":").map(Number), lines] as [number[], CodeLineView[]])
        .filter(([[d]]) => (a.device == null || a.device === d) && project.items.has(d))
        .map(([[d, e], lines]) => ({ device: short(d), event: e, event_name: project.catalog.get(d)?.events[e] ?? null, lines })) };
    case "network_status": {
      const found = SDDP.filter((s) => s.device_type.startsWith("c4:") && !s.device_type.startsWith("c4:control4"))
        .map((s) => ({ uuid: s.host, address: s.address, address_type: 1, device_type: s.device_type }));
      // Identified by the discovered id or, like the backend, by IP address.
      const bound = new Set(project.network.flatMap((n) => [n.uuid, n.address]).filter(Boolean));
      return {
        identified: project.network.map((n) => ({ device: { id: n.device, name: item(n.device).name, path: path(n.device) },
          address_type: n.address_type, address: n.address, uuid: n.uuid, search_type: n.search_type, status: n.status })),
        discovered: found,
        discovered_not_in_project: found.filter((f) => !bound.has(f.uuid) && !bound.has(f.address) && !f.device_type.startsWith("c4:director")),
        diagnostics_ignored: diagnosticsIgnored,
      };
    }
    case "zwave":
      await sleep(400);
      return {
        agent: 100123,
        controllers: [{ device: 5, name: "Main Controller", status: "secureS2", detail: "noDetail", enabled: true, home_id: "c0ffee01", roles: ["suc", "realPrimary"], nodes: 1, s2: true }],
        error: null, can_change_mesh: true, why_not: null,
        nodes: [{ device: 22, name: item(22).name, room: roomOf(22)?.name ?? null, binding: 6002, node: "zw:c0ffee01:02", label: "0x02", status: "online" }],
        waiting_for: null,
        recent: [{ command: "DeviceStatusMsg", result: "success", operation: "", actor: "daemon", node: "zw:c0ffee01:02", says: "Device 0x02 is ready." }],
        note: "Z-Wave matches what Composer sends but is untested: no controller with Z-Wave has answered it yet.",
      };
    case "zwave_control": {
      const o = await propose([{ op: "zwave_control", agent: 100123, action: a.action as ZwaveAction }], (a.reason as string) ?? null, "You (openComposer)");
      return { ...o, answers: [] };
    }
    case "diagnostics_ignore": {
      const ids = a.devices as number[];
      const next = a.ignore ? [...new Set([...diagnosticsIgnored, ...ids])] : diagnosticsIgnored.filter((d) => !ids.includes(d));
      return propose([{ op: "set_diagnostics_ignored", devices: next }], null, "You (openComposer)");
    }
    case "reset_zigbee_counters":
      return propose([{ op: "reset_zigbee_counters", server: Number(a.server ?? 5) }], null, "You (openComposer)");
    case "takeover_health": {
      await sleep(500);
      const d = config.directors.find((x) => x.id === config.active_director);
      const check: TakeoverCheck = !brokerTrusted
        ? { id: "broker_trust", state: "problem", title: "MQTT doesn't trust openComposer yet", fix: "trust_broker",
            detail: "The controller's MQTT broker only accepts certificates from the authorities in its own chain, and openComposer's isn't there, so the MQTT viewer can't connect. Fix adds it (the original is backed up); it takes effect when the controller next restarts." }
        : brokerPending
        ? { id: "broker_trust", state: "restart", title: "Restart needed for MQTT to trust openComposer", fix: "restart_controller",
            detail: "openComposer's certificate authority is in the broker's chain, but the broker reads its chain only when it starts, and it started before the change. Restarting the controller applies it; everything on the controller stops for a few minutes." }
        : { id: "broker_trust", state: "ok", title: "MQTT trusts openComposer", fix: null,
            detail: "openComposer's certificate authority is in the broker's chain, so the MQTT viewer can connect with openComposer's certificate." };
      return { director: d?.name ?? "", host: d?.host ?? "", checks: [check] } satisfies TakeoverHealth;
    }
    case "trust_broker": {
      const o = await propose([{ op: "broker_trust", trust: true }], null, "You (openComposer)");
      if (o.status === "applied") { brokerTrusted = true; brokerPending = true; }
      return { ...o, notes: o.status === "applied" ? ["added openComposer's certificate authority to /etc/mosquitto/certs/ca-chain.pem", "it takes effect when the controller next restarts"] : [] };
    }
    case "zigbee":
      await sleep(500);
      return ZIGBEE[String(a.query)] ?? "";
    case "zigbee_overview":
      await sleep(700);
      return zigbeeOverview(a.server == null ? undefined : Number(a.server));
    case "backup_project": {
      await sleep(900);
      const used = [...new Set([...project.items.values()].flatMap((i) => (i.driver?.endsWith(".c4z") ? [i.driver] : [])))];
      // One community driver the controller won't hand over, as happens with encrypted ones.
      const missing = used.filter((f) => f.startsWith("ecobee"));
      const b = { ...BACKUPS[1], file: `${project.name} ${new Date().toISOString().slice(0, 10)} backup.c4p`, created: new Date().toLocaleString(),
        drivers: used.length - missing.length };
      BACKUPS.unshift(b);
      emit("backups", backups());
      log("You (openComposer)", "backup_project", "");
      return { ...b, drivers_missing: missing, note: null, extras_notes: ["no announcements folder on the controller"] };
    }
    case "log_sources": {
      const sources: LogSource[] = [
        { device: 5, name: config.directors.find((x) => x.id === config.active_director)?.name ?? "Controller", room: null, address: "", uuid: "c4:control4_ea1-mock", online: true, controller: true },
        { device: 41, name: "Kitchen Touch Screen", room: "Kitchen", address: "192.168.1.61", uuid: "c4:uidevice_ts_t4_inwall8-000fff1a2b3c", online: true, controller: false },
        { device: 42, name: "Bedroom Touch Screen", room: "Bedroom", address: "", uuid: "c4:uidevice_ts_t4_tabletop8-000fff4d5e6f", online: false, controller: false },
      ];
      return { sources };
    }
    case "media_channels": {
      await sleep(300);
      const device = Number(a.device);
      if (!MOCK_TUNERS.has(device)) throw `“${item(device).name}” keeps no channel list: its driver declares no broadcast search type (tuners do)`;
      const others = [...MOCK_TUNERS.keys()].filter((t) => t !== device)
        .map((t) => ({ device: t, name: item(t).name, room: roomOf(t)?.name ?? null, search_type: "FM", kind: "audio" as const }));
      return { device, name: item(device).name, search_type: "FM", default_kind: "audio", channels: sortedChannels(device), others };
    }
    case "download_logs": {
      await sleep(1500);
      const name = `snapshot-${project.name.replace(/\W+/g, "_")}-${new Date().toISOString().slice(0, 10)}.zip`;
      log("You (openComposer)", "download_logs", "");
      const device = a.device == null ? null : a.device === 41 ? "Kitchen Touch Screen" : `#${a.device}`;
      return { path: (a.path as string | undefined) ?? `/Users/you/Library/Application Support/openComposer/logs/${name}`, name, kb: 4392, files: 190, device };
    }
    case "compare_projects": {
      await sleep(700);
      const base = showcaseApproval().diff;
      const changes = base.changes.filter((c) => a.runtime || !(c.kind === "network_changed" && c.field === "status"));
      return { from: describeSource(String(a.from)), to: describeSource(String(a.to)), diff: { ...base, changes } };
    }
    case "director_read":
      return { [`${a.method}Response`]: { note: "mock Director: reads return this placeholder" } };
    case "plan_from_proposal": {
      await sleep(a.agent ? 2400 : 900);
      const path = String(a.path ?? "");
      if (!path.toLowerCase().endsWith(".pdf")) throw `${path} isn't a PDF. Save the proposal as a PDF and try again.`;
      return mockProposalPlan(path.split(/[\\/]/).pop() ?? path);
    }
    case "match_plan": {
      await sleep(600);
      return summarize(a.plan as ProposalPlan);
    }
    case "export_plan":
      return { path: String(a.path) };
    case "load_plan": {
      const plan = a.plan as ProposalPlan;
      const steps: Outcome[] = [];
      if (a.mode === "new" && [...project.items.values()].some((i) => i.kind === "room")) {
        if (String(a.confirm ?? "").trim() !== project.name) throw `loading as a new project clears “${project.name}” first; pass confirm with the project's name to go ahead`;
        const cleared = await propose([{ op: "clear_project" }], `Step 1 of the plan from ${plan.source}: clear “${project.name}”. It was backed up first.`, "You (openComposer)", undefined, undefined, true);
        steps.push(cleared);
        if (cleared.status !== "applied") return { status: cleared.status, message: "The project wasn't cleared, so nothing was added.", steps, not_wired: [] } satisfies LoadPlanOutcome;
      }
      const floor = [...project.items.values()].find((i) => i.kind === "floor")?.id;
      if (floor == null) throw "this project has no floor to put rooms on";
      // Ids as the mock hands them out, in order, so devices can name rooms added in the same card.
      const ops: Op[] = [];
      const rooms = new Map<string, number>();
      let id = nextId;
      for (const r of plan.rooms) {
        if (!r.items.some((i) => !i.skip && i.driver)) continue;
        const have = [...project.items.values()].find((i) => i.kind === "room" && i.name.toLowerCase() === r.name.toLowerCase());
        if (have) rooms.set(r.name, have.id);
        else { ops.push({ op: "add_room", floor, name: r.name }); rooms.set(r.name, id++); }
        for (const i of r.items.filter((x) => !x.skip && x.driver)) {
          for (let u = 1; u <= Math.max(1, i.quantity); u++) {
            ops.push({ op: "add_device", room: rooms.get(r.name)!, name: i.quantity > 1 ? `${i.name} ${u}` : i.name, driver: i.driver!.filename });
            id++;
          }
        }
      }
      const built = await propose(ops, `Load the plan from ${plan.source}.`, "You (openComposer)", undefined, undefined, true);
      steps.push(built);
      const ticked = plan.connections.filter((c) => c.accepted);
      return { status: built.status, message: built.status === "applied" ? "Loaded." : "The rooms and devices weren't added.", steps,
        not_wired: built.status === "applied" ? ticked.map((c) => `${c.label}: the preview has no ports to wire`) : [] } satisfies LoadPlanOutcome;
    }
    case "plan_driver_swap":
      return mockSwapPlan(Number(a.old), Number(a.new), (a.overrides as SwapOverride[]) ?? []);
    case "apply_driver_swap": {
      const plan = mockSwapPlan(Number(a.old), Number(a.new), (a.overrides as SwapOverride[]) ?? []);
      const ops: Op[] = plan.renames.map(([id, name]) => ({ op: "rename_item", id, name }));
      return propose(ops, `Swap “${plan.old_name}” onto “${plan.new_name}”`, "You (openComposer)", undefined, undefined, true);
    }
    case "plan_repoint_programming": {
      await sleep(200);
      if (a.to == null) return { from: Number(a.from), from_name: item(Number(a.from)).name, candidates: repointCandidates(project, Number(a.from)) };
      return { ...repointPlan(project, Number(a.from), Number(a.to)), edits: undefined };
    }
    case "repoint_programming": {
      const plan = repointPlan(project, Number(a.from), Number(a.to));
      if (!plan.edits.length) throw `none of the lines on “${plan.from_name}” can move to “${plan.to_name}”`;
      const why = `Re-point ${plan.edits.length} programming line${plan.edits.length === 1 ? "" : "s"} from “${plan.from_name}” to “${plan.to_name}”${plan.skipped ? `; ${plan.skipped} stay as they are` : ""}`;
      return propose(repointOps(plan), why, "You (openComposer)", undefined, undefined, true);
    }
    case "propose_changes": {
      log("You (openComposer)", "propose_changes", `${(a.ops as Op[]).length} ops`);
      return propose(a.ops as Op[], (a.reason as string) ?? null, "You (openComposer)");
    }
    case "driver_status": {
      const d = config.directors.find((x) => x.id === config.active_director)!;
      if (!d.web_api) throw `the web API is switched off for ${d.name} (Directors → web API); driver files need it`;
      await sleep(250);
      const f = String(a.filename);
      return { filename: f, installed: installed.has(f), info: installed.has(f) ? { name: f, version: DRIVERS.find((x) => x.filename === f)?.version ?? 1, size: 48_213 } : null };
    }
    case "install_driver": {
      const from = String(a.from);
      const source = from.startsWith("path:") ? `file ${from.slice(5)}` : from.startsWith("director:") ? `Director ${from.slice(9)}` : `backup ${from.slice(7)}`;
      log("You (openComposer)", "install_driver", `${a.filename} from ${from}`);
      return propose([{ op: "install_driver", filename: String(a.filename), source }], (a.reason as string) ?? null, "You (openComposer)");
    }
    case "controller_drivers": {
      const d = config.directors.find((x) => x.id === config.active_director)!;
      if (!d.web_api) throw `the web API is switched off for ${d.name} (Directors → web API); the controller's driver list needs it`;
      await sleep(300);
      return { drivers: controllerDrivers() };
    }
    case "add_driver":
      log("You (openComposer)", "add_driver", `${a.filename} → #${a.room}`);
      return propose(addDriverOps(a), (a.reason as string) ?? null, "You (openComposer)");
    case "driver_icons": {
      await sleep(200);
      const wanted = (a.filenames as string[] | undefined) ?? [...new Set([...project.items.values()].flatMap((i) => (i.driver ? [i.driver] : [])))];
      return { icons: Object.fromEntries(wanted.flatMap((f) => { const i = mockIcon(f); return i ? [[f, i]] : []; })) };
    }
    case "driver_docs":
      await sleep(250);
      return driverDocs(Number(a.device));
    case "event_feed": {
      await sleep(80);
      const dir = config.active_director ?? "";
      return feedAct(project, dir, a, (events) => emit("event-feed", { director: dir, events, lagged: false }));
    }
    case "lua_output":
      await sleep(60);
      return luaOutput(Number(a.iddevice), a.after == null ? undefined : Number(a.after));
    case "driver_tabs": {
      await sleep(150);
      const id = Number(a.device);
      // The Sony driver "declares" two tabs; the second points nowhere, to show the error state.
      if (id === 20) return { tabs: [{ name: "Remote Buttons", url: tabPage("Remote Buttons", item(20).name) }, { name: "Setup", url: "http://127.0.0.1:9/ui/mock/missing.html" }] };
      if (id === 22) return { tabs: [{ name: "Settings", url: tabPage("Settings", item(22).name) }] };
      return { tabs: [] };
    }
    case "room_navigator":
      await sleep(120);
      return navigatorOf(Number(a.id));
    case "list_source_content": {
      await sleep(220);
      if (a.room == null && a.device == null) throw "pass a room, a device, or both";
      if (a.room != null && item(Number(a.room)).kind !== "room") throw `#${a.room} isn't a room`;
      return mockSourceContent(sourceCtx(), a.room == null ? null : Number(a.room), a.device == null ? null : Number(a.device));
    }
    case "source_artwork":
      await sleep(80);
      return mockArtwork(a.art as string | undefined, a.item == null ? undefined : Number(a.item));
    case "play_source_content": {
      const d = config.directors.find((x) => x.id === config.active_director)!;
      if (d.mode === "read_only") throw `${d.name} is read-only in openComposer; switch it to “approve each write” in Directors to control devices`;
      const steps = mockPlaySteps(sourceCtx(), Number(a.room), Number(a.source), a.content as string | undefined);
      await sleep(160);
      for (const st of steps) {
        command(st.device, st.command, st.params);
        log("You (openComposer)", "play_source_content", `${st.command} → #${st.device}`);
      }
      return { status: "sent", room: a.room, source: a.source, content: a.content ?? null, sent: steps.map((st) => ({ ...st, reply: [] })) };
    }
    case "media_grid": {
      await sleep(300);
      const g = mockMediaGrid({
        project, rows: connectionRows(null), tree: tree(1), detail: itemDetail, roomOf,
        floorOf: (id) => ancestors(id).map((x) => x.name).join(" › "),
        hidden: (room, menu, source) => menuOverrides.get(`${room}:${menu === "watch" ? "OrderedWatchList" : "OrderedListenList"}:${source}`) === true,
      });
      return g;
    }
    case "room_live_menus": {
      await sleep(200);
      // What the controller would hand a navigator: each menu's shown devices, plus Weather.
      const nav = navigatorOf(Number(a.id));
      const kinds: Record<string, string> = { OrderedWatchList: "watch", OrderedListenList: "listen", OrderedLightList: "lights", OrderedComfortList: "comfort", OrderedSecurityList: "security", OrderedCameraList: "cameras", OrderedContactRelayList: "contactrelay", OrderedBlindList: "blinds" };
      // Like the controller, Watch and Listen only list sources with a path to the room.
      const reach = roomSources(itemDetail(nav.room), connectionRows(null), tree(1));
      const ok = (list: string, id: number) => list === "OrderedWatchList" ? reach.watch.some((x) => x.id === id) : list === "OrderedListenList" ? reach.listen.some((x) => x.id === id) : true;
      const menus = nav.menus.filter((m) => kinds[m.list]).map((m) => ({
        kind: kinds[m.list], list: m.list,
        sources: [...m.entries.filter((e) => !e.hidden && ok(m.list, e.id)).map((e) => ({ id: e.id, name: null, kind: null })),
          ...(m.list === "OrderedComfortList" ? [{ id: 4294966306, name: null, kind: "SPECIAL_COMFORT_WEATHER" }] : [])],
      })).filter((m) => m.sources.length);
      return { room: nav.room, menus };
    }
    case "copy_room_navigator": {
      await sleep(120);
      const from = navigatorOf(Number(a.room));
      const lists = (a.lists as string[] | undefined) ?? [];
      const rooms = [...new Set((a.rooms as number[]).flatMap((id) => item(id).kind === "room" ? [id] : subtree(id).filter((x) => item(x).kind === "room")))]
        .filter((r) => r !== from.room);
      if (!rooms.length) throw "give at least one other room to copy to";
      const ops: Op[] = [];
      for (const r of rooms) {
        const to = navigatorOf(r);
        for (const m of from.menus.filter((x) => !lists.length || lists.includes(x.list))) {
          const dst = to.menus.find((x) => x.list === m.list)?.entries ?? [];
          for (const d of dst) {
            const src = m.entries.find((x) => x.id === d.id);
            if (src && src.hidden !== d.hidden) ops.push({ op: "set_room_visibility", room: r, list: m.list, device: d.id, hidden: src.hidden });
          }
          const rank = (id: number) => { const i = m.entries.findIndex((x) => x.id === id); return i < 0 ? Infinity : i; };
          const next = [...dst].sort((x, y) => rank(x.id) - rank(y.id)).map((x) => x.id);
          if (a.order && next.some((id, i) => id !== dst[i].id)) ops.push({ op: "set_room_menu_order", room: r, list: m.list, devices: next });
        }
      }
      if (!ops.length) return { status: "unchanged", message: `Those rooms' menus already match “${from.name}”.`, skipped: [] };
      return { ...(await propose(ops, `Copy “${from.name}”'s navigator menus to ${rooms.length} room${rooms.length === 1 ? "" : "s"}`, "You (openComposer)")), skipped: [] };
    }
    case "refresh_navigators":
      return propose([{ op: "refresh_navigators" }], null, "You (openComposer)");
    case "favorites": {
      await sleep(140);
      // As the controller lists them: per room, a device, a menu or wake up.
      const raw = [
        { id: "5b1c0e7a-1f0e-4b7e-9a51-0d2f6c1a7e01", path: "/v1/rooms/10/items/21", menu: "watch", locationId: 10, username: "primaryuser" },
        { id: "5b1c0e7a-1f0e-4b7e-9a51-0d2f6c1a7e02", path: "/v1/rooms/10/items/25", menu: "watch", locationId: 10, username: "primaryuser" },
        { id: "5b1c0e7a-1f0e-4b7e-9a51-0d2f6c1a7e03", path: "/v1/rooms/10/listen", menu: "listen", locationId: 10, username: "primaryuser" },
        { id: "5b1c0e7a-1f0e-4b7e-9a51-0d2f6c1a7e04", path: "/v1/rooms/11/items/31", locationId: 11, username: "guest" },
        { id: "5b1c0e7a-1f0e-4b7e-9a51-0d2f6c1a7e05", path: "/v1/rooms/13/wakeup", locationId: 13, username: "primaryuser" },
      ];
      const words: Record<string, string> = { wakeup: "Wake up", goodnight: "Good night", scenes: "Lighting scene" };
      const favorites = raw.filter((f) => a.room == null || f.locationId === Number(a.room)).map((f) => {
        const m = /\/items\/(\d+)$/.exec(f.path), pin = m ? Number(m[1]) : null, last = f.path.split("/").pop()!;
        const name = pin != null ? item(pin).name : words[last] ?? last.charAt(0).toUpperCase() + last.slice(1);
        return { id: f.id, room: f.locationId, path: f.path, ...(f.menu ? { menu: f.menu } : {}), name, room_name: item(f.locationId).name, item: pin };
      });
      return { favorites, users: [...new Set(raw.map((f) => f.username))].sort() };
    }
    case "update_favorites": {
      const experiences = (a.experiences as string[] | undefined) ?? [];
      return propose([{ op: "ui_favorites", agent: 7, change: { action: "add_experiences", experiences } }], null, "You (openComposer)");
    }
    case "reset_favorites":
      return propose([{ op: "ui_favorites", agent: 7, change: { action: "reset" } }], null, "You (openComposer)");
    case "clear_user_favorites":
      return propose([{ op: "identity_user", agent: 6, change: { action: "clear_favorites", username: String(a.username) } }], null, "You (openComposer)");
    case "service_status": {
      await sleep(150);
      const page = "https://status.snapone.com";
      if (!config.service_status) return { enabled: false, page };
      // `?outage`: Snap One reports trouble with the services drivers and updates use.
      const out = flags.has("outage");
      const components = out ? [
        { name: "OTA Update Server", group: "Clare Health", status: "degraded_performance", status_text: "degraded performance" },
        { name: "Service: Control4 Drivers", group: null, status: "partial_outage", status_text: "partial outage" },
      ] : [];
      const incidents = out ? [{ name: "Slow driver downloads", status: "investigating", impact: "minor", url: page, since: new Date(Date.now() - 40 * 60_000).toISOString(), until: null, components: ["Service: Control4 Drivers"] }] : [];
      const lean: Record<string, string[]> = {
        drivers: ["Service: Control4 Drivers"],
        updates: ["OTA Update Server", "Service: Control4 Updates", "Service: Control4 Drivers"],
        remote: ["Remote Access Services", "Service: Control4 Access Anywhere"],
        account: ["Service: Control4 APIs", "Website: customer.control4.com", "Website: dealer.control4.com", "Website: my.control4.com"],
      };
      const names = a.area ? lean[String(a.area)] ?? [] : [];
      const notes = [
        ...components.filter((c) => names.includes(c.name)).map((c) => `Snap One reports ${c.name}: ${c.status_text}`),
        ...incidents.filter((i) => i.components.some((c) => names.includes(c))).map((i) => `Snap One reports an incident: ${i.name} (${i.status})`),
      ];
      return {
        enabled: true, available: true, page,
        summary: { indicator: out ? "minor" : "none", description: out ? "Partially Degraded Service" : "All Systems Operational",
          updated_at: new Date(Date.now() - 5 * 60_000).toISOString(), url: page, components, incidents, maintenances: [] },
        ...(a.area ? { notes } : {}),
      };
    }
    case "os_updates": {
      await sleep(300);
      const devices = mockOsDevices().map(({ id, name, model, address, version, online, state }) => ({ id, name, model, address, version, online, state }));
      const behind = (r: string) => devices.filter((d) => d.version !== r).map((d) => d.name);
      const available = ["3.4.3.741643-res", "3.4.2.709259-res", "3.3.3.660628-res"].map((release) => ({ release, catalog: "release", updates: behind(release) }));
      return {
        controller: { version: "3.3.3.660628-res" }, devices, available, catalog_errors: [],
        target: { release: available[0].release, catalog: "release", updates: devices.filter((d) => d.version !== available[0].release).map((d) => ({ device: d.name, from: d.version, packages: { packages: d.model.startsWith("ts-") ? 41 : 212, bytes: d.model.startsWith("ts-") ? 96_000_000 : 310_000_000 } })) },
      };
    }
    case "os_update_status": {
      await sleep(a.ask === false ? 60 : 400);
      return {
        agent: 100116, answered: true, state: osUpdating ? "updating" : "idle", windows: false, restriction: null, devices: mockOsDevices(),
        update_info: osUpdating ? [{ model: "ea1", packages: 212, bytes: 310_000_000, target_version: osUpdating, count: 1 }, { model: "ts-t4-tabletop8", packages: 41, bytes: 96_000_000, target_version: osUpdating, count: 1 }] : [],
        retrieved: {}, downloaded: { done: osUpdating ? 120 : 0, total: osUpdating ? 253 : 0 }, updated: { done: osUpdating ? 18 : 0, total: osUpdating ? 253 : 0 },
        messages: osUpdating ? ["Downloading packages"] : [], restarting: false, finished: false,
        firmware_note: "Touch screen and remote firmware comes with the system update: the controller updates every device that isn't on the release.",
        note: null,
      };
    }
    case "os_update_check":
      await sleep(500);
      return { release: String(a.release), answered: false, note: "The Update Manager agent didn't answer within 120 s. This check matches what Composer sends but hasn't been seen answering on a controller yet." };
    case "start_os_update": {
      const release = String(a.release);
      const changes = mockOsDevices().filter((d) => d.version !== release).map((d) => `${d.name} (${d.version.replace(/-res$/, "")})`);
      const o = await propose([{ op: "start_os_update", agent: 100116, release, catalog: "https://services.control4.com/Updates2x/v2_0/Updates.asmx", changes }], null, "You (openComposer)");
      if (o.status === "applied") osUpdating = release;
      return { ...o, started: o.status === "applied", messages: [], note: o.status === "applied" ? "Updating. Devices restart when done." : undefined };
    }
    case "cancel_os_update": {
      const o = await propose([{ op: "cancel_os_update", agent: 100116 }], null, "You (openComposer)");
      if (o.status === "applied") osUpdating = null;
      return o;
    }
    case "room_remote_info": {
      await sleep(120);
      const room = Number(a.room);
      const model = (d: string | null) => (/sr-?250/i.test(d ?? "") ? "sr250" : /sr-?260/i.test(d ?? "") ? "sr260" : /halo/i.test(d ?? "") ? "halo" : /neeo/i.test(d ?? "") && !/hub/i.test(d ?? "") ? "neeo" : null);
      const remotes = [...project.items.values()].filter((i) => i.parent === room && model(i.driver)).map((i) => ({
        id: i.id, name: i.name, driver: i.driver, model: model(i.driver), settings: { button_behavior: "ShowDeviceList", discrete_volume_bar: true },
      }));
      // The room's own Custom Buttons menus, then every room's in places it doesn't use.
      const cb = [...project.items.values()].find((i) => i.driver?.toLowerCase().startsWith("control4_agent_custombuttons"));
      const menus = cb ? customButtonMenus(cb.id, agentCtx.ref) : [];
      const own = menus.filter((m) => m.room === room).map((m) => m.place);
      const screens = menus.filter((m) => m.room === room || (m.room == null && !own.includes(m.place))).sort((x, y) => x.place - y.place)
        .map((m) => ({ id: m.place, room: m.room ?? 0, name: m.name, buttons: m.events.map((e) => ({ id: e.id, name: e.name })) }));
      return { room, remotes, custom_buttons: { agent: cb ? { id: cb.id, name: cb.name } : null, screens } };
    }
    case "custom_buttons": {
      await sleep(120);
      const cb = [...project.items.values()].find((i) => i.driver?.toLowerCase().startsWith("control4_agent_custombuttons"));
      const limits = { menus: 4, buttons: 6, name: 30 };
      if (!cb) return { agent: null, menus: [], readable: false, limits };
      return { agent: { id: cb.id, name: cb.name }, menus: customButtonMenus(cb.id, agentCtx.ref), readable: true, limits };
    }
    case "room_wallpaper": {
      await sleep(260);
      const id = Number(a.id), current = roomWallpapers.get(id) ?? null;
      return { room: id, wallpaper: current ? wallpaperImage(current) : null, path: current?.replace(/^\/media/, "") ?? null, current };
    }
    case "wallpapers": {
      await sleep(180);
      const item = (folder: string) => (name: string) => { const path = `/media/wallpaper/onscreen/${folder}/${name}`; return { name, path, label: wallpaperLabel(path) }; };
      return { stock: STOCK_WALLPAPERS.map(([n]) => n).sort().map(item("default")), custom: [...customWallpapers.keys()].map(item("custom")) };
    }
    case "wallpaper_image":
      await sleep(60);
      return { path: a.path, image: wallpaperImage(String(a.path)) };
    case "set_room_wallpaper":
      return propose([{ op: "set_room_wallpaper", room: Number(a.room), agent: 6, wallpaper: (a.wallpaper as string | null) ?? null, before: roomWallpapers.get(Number(a.room)) ?? null }], null, "You (openComposer)");
    case "apply_lighting_defaults": {
      const ops = lightingOps();
      if (!ops.length) return { status: "unchanged", message: "Everything already matches the lighting defaults.", changes: [], notes: [] };
      return { ...(await propose(ops, "Lighting defaults", "You (openComposer)")), notes: [] };
    }
    case "set_project_settings": {
      const { ops, saved, kept } = projectChanges(a);
      const out = ops.length ? await propose(ops, (a.reason as string | null) ?? null, "You (openComposer)")
        : { status: "unchanged", message: saved ? "Saved on this computer; nothing to change on Director." : "Nothing changed.", changes: [] };
      return { ...out, saved, kept };
    }
    case "add_wallpaper": {
      const name = String(a.name);
      if (!/^[\w .-]+\.(jpe?g|png)$/i.test(name) || name.startsWith(".")) throw `“${name}” isn't a wallpaper: give a .jpg or .png name`;
      customWallpapers.set(name, String(a.data).startsWith("data:") ? String(a.data) : `data:image/jpeg;base64,${a.data}`);
      const ops: Op[] = [{ op: "add_wallpaper", name }];
      if (a.room != null) ops.push({ op: "set_room_wallpaper", room: Number(a.room), agent: 6, wallpaper: `/media/wallpaper/onscreen/custom/${name}`, before: roomWallpapers.get(Number(a.room)) ?? null });
      return propose(ops, null, "You (openComposer)");
    }
    case "remove_wallpaper": {
      const path = `/media/wallpaper/onscreen/custom/${a.name}`;
      const ops: Op[] = [...roomWallpapers].filter(([, w]) => w === path).map(([room]) => ({ op: "set_room_wallpaper" as const, room, agent: 6, wallpaper: null, before: path }));
      return propose([...ops, { op: "remove_wallpaper", name: String(a.name) }], null, "You (openComposer)");
    }
    case "agent_view": {
      await sleep(180);
      const it = item(Number(a.id));
      return agentView(it.id, it.driver, it.name, agentCtx);
    }
    case "agent_catalog": {
      const d = config.directors.find((x) => x.id === config.active_director);
      const catalog = agentCatalog((driver) => [...project.items.values()].find((i) => i.kind === "agent" && i.driver === driver)?.id ?? null, installed, library);
      return d?.web_api ? catalog : { agents: catalog.agents, driver_agents: [], driver_error: "DriverWorks agents require the controller web API." };
    }
    case "scene_from_room": {
      await sleep(250);
      // Mock lights report LIGHT_LEVEL when the project has it, else a level from their id.
      const read = (id: number) => {
        const v = project.variables.find((x) => x.device === id && x.name === "LIGHT_LEVEL");
        return v ? Number(v.value) : (id * 37) % 101;
      };
      const r = sceneCapture(Number(a.scene), (a.lights as number[] | undefined) ?? [], !!a.skip_off, a.rate_ms as number | undefined, read, agentCtx);
      if (a.preview) return { scene: r.scene, lights: r.lights, changing: r.changing };
      if (!r.ops.length) return { status: "unchanged", message: "The scene matches the room already.", lights: r.lights };
      return propose(r.ops, `Set ${r.changing} ${r.changing === 1 ? "light" : "lights"} in “${r.scene.name}” to how the room is now`, "You (openComposer)");
    }
    case "rename_many": {
      await sleep(60);
      const rows = mockRenames(a.items as number[] | undefined, a.room as number | undefined, a.rule as RenameRule);
      const changing = rows.filter((r) => !r.skipped);
      if (a.preview) return { renames: rows, changing: changing.length };
      if (!changing.length) return { status: "unchanged", message: "None of the names would change.", renames: rows };
      return propose(changing.map((r) => ({ op: "rename_item", id: r.id, name: r.new })), `Rename ${changing.length} ${changing.length === 1 ? "item" : "items"}`, "You (openComposer)");
    }
    case "copy_settings": {
      await sleep(120);
      const r = mockCopySettings(Number(a.from), (a.to as number[] | undefined) ?? [], (a.groups as SettingGroup[] | undefined) ?? []);
      if (a.preview || !(a.to as number[] | undefined)?.length) return r.preview;
      if (!r.ops.length) return { status: "unchanged", message: "Every target matches already.", targets: r.preview.targets };
      return propose(r.ops, `Copy ${item(Number(a.from)).name}'s settings to ${r.preview.changing} ${r.preview.changing === 1 ? "device" : "devices"}`, "You (openComposer)");
    }
    case "device_state":
      await sleep(90);
      return { device: Number(a.device), variables: deviceVariables(Number(a.device)) };
    case "send_command": {
      const d = config.directors.find((x) => x.id === config.active_director)!;
      if (d.mode === "read_only") throw `${d.name} is read-only in openComposer; switch it to “approve each write” in Directors to control devices`;
      const id = Number(a.device);
      item(id);
      const params = (a.params as CommandParam[] | undefined) ?? [];
      if (String(a.command).toUpperCase() === "LUA_COMMANDS") {
        // Lua asks on an Approve Director even from the app's own console; Auto and Bypass run it.
        const code = params.find((p) => p.name.toUpperCase() === "COMMANDS")?.value ?? "";
        const r = await propose([{ op: "send_command", device: id, command: "LUA_COMMANDS", params }], "Run Lua in the driver", "You (openComposer)", `Run Lua in “${item(id).name}”: ${code}`, undefined, d.mode === "approve");
        if (r.status !== "applied") return r;
        runMockLua(id, code);
        log("You (openComposer)", "send_command", `LUA_COMMANDS → #${id}`);
        return { status: "sent", reply: [], approval_id: r.approval_id, note: "The project wasn't re-read. If this Lua changed it (C4:Set… and the like), call refresh_project." };
      }
      await sleep(160);
      if (a.mute_seconds && a.command === "MUTE_ON") {
        command(id, "MUTE_ON", params);
        await sleep(Number(a.mute_seconds) * 1000);
        command(id, "MUTE_OFF", params);
        return { status: "sent", restored: true, reply: [] };
      }
      const reply = command(id, String(a.command), params);
      log("You (openComposer)", "send_command", `${a.command} → #${id}`);
      return { status: "sent", reply };
    }
    case "run_programming": {
      // The backend's runner (run_programming.rs): commands and delays in order, If/While/variables refused.
      const d = config.directors.find((x) => x.id === config.active_director)!;
      if (d.mode === "read_only") throw `${d.name} is read-only in openComposer; switch it to “approve each write” in Directors to control devices`;
      const code = project.programming.get(`${Number(a.device)}:${Number(a.event)}`) ?? [];
      if (!code.length) throw `Nothing is programmed under event ${a.event} of ${item(Number(a.device)).name}.`;
      const picked = a.line != null ? code.filter((l) => l.id === Number(a.line)) : code;
      const steps: { text: string; status: "sent" | "waited" }[] = [];
      let skipBelow: number | null = null;
      for (const l of picked) {
        if (skipBelow != null && l.depth > skipBelow) continue;
        skipBelow = null;
        if (!l.enabled) { skipBelow = l.depth; continue; }
        if (l.role === "comment") continue;
        if (l.role === "stop") break;
        if (l.role === "delay") { await sleep(Math.min(1500, l.control?.type === "delay" ? l.control.ms : 0)); steps.push({ text: l.text, status: "waited" }); continue; }
        if (l.role !== "command") throw `Nothing was sent: it tests something (“${l.text}”), and openComposer runs only scripts without If or While; run its lines one at a time instead.`;
        await sleep(120);
        command(l.target ?? 0, l.command ?? "", l.params ?? []);
        steps.push({ text: l.text, status: "sent" });
      }
      log("You (openComposer)", "run_programming", `#${a.device} event ${a.event}${a.line != null ? ` line ${a.line}` : ""}`);
      return { status: "applied", message: "Approved and applied.", approval_id: `run-${Date.now()}`, changes: [], created_item_ids: [], restore_point: null, verification: null,
        steps, planned: steps.length, note: "Run by openComposer one command at a time, as Director has no call that runs a script." };
    }
    case "undo_change":
      log("You (openComposer)", "undo_change", String(a.approval_id));
      return undoChange(String(a.approval_id));
    case "export_scenes":
      await sleep(200);
      return { file: SCENE_FILE, path: (a.path as string | undefined) ?? null, scenes: SCENE_FILE.scenes.length };
    case "import_scenes": {
      log("You (openComposer)", "import_scenes", String(a.path ?? ""));
      const agent = [...project.items.values()].find((i) => i.driver?.includes("adv_lighting"));
      if (!agent) throw "this project has no Advanced Lighting agent";
      const ops: Op[] = SCENE_FILE.scenes.map((s) => ({ op: "add_lighting_scene", agent: agent.id, name: s.name }));
      const r = await propose(ops, `Import ${SCENE_FILE.scenes.length} lighting scene from ${SCENE_FILE.project}`, "You (openComposer)", undefined, undefined, true);
      return { ...r, added: SCENE_FILE.scenes.map((s) => s.name), updated: [], unmatched: ["“Kitchen / Pendants” in “Dinner”: no light of that name here"] };
    }
    case "clear_project":
      log("You (openComposer)", "clear_project", "");
      return propose([{ op: "clear_project" }], null, "You (openComposer)", undefined, undefined, true);
    case "plan_migration": {
      await sleep(900);
      const plan = mockMigrationPlan(a as unknown as MigrationArgs, config.directors, config.active_director, backups().map((b) => b.file));
      return { plan, models_from: { old: "“Main House EA-5” in the project", new: plan.controller ? "the new controller" : null }, summary: "" };
    }
    case "apply_migration": {
      const args = a as unknown as MigrationArgs;
      const plan = mockMigrationPlan(args, config.directors, config.active_director, backups().map((b) => b.file));
      if (plan.refused) throw plan.refused;
      if (plan.confirm_name && args.confirm?.trim() !== plan.confirm_name) {
        throw `${plan.confirm_name} already has a project (${plan.target.devices} devices). Type its name, “${plan.confirm_name}”, as confirm to replace it; it's backed up first.`;
      }
      log("You (openComposer)", "apply_migration", `${args.source} -> ${args.target}`);
      const outcome: MigrationOutcome = { steps: migrationSteps(plan), target_backup: null, lost_connections: [], lost_items: [], finished: false };
      const step = (i: number, status: MigrationStep["status"], detail = "") => {
        outcome.steps[i] = { ...outcome.steps[i], status, detail };
        emit("migration", { director: args.target, outcome });
      };
      for (let i = 0; i < outcome.steps.length; i++) {
        step(i, "running");
        await sleep(i === 2 ? 1800 : 700);
        const k = outcome.steps[i].kind;
        if (k === "backup") outcome.target_backup = `Lake Cabin ${new Date().toISOString().slice(0, 10)} backup.c4p`;
        if (k === "load") outcome.lost_connections = ["Main House EA-5 › 5002 → UIDevice › 5001"];
        step(i, "done", k === "backup" ? outcome.target_backup ?? "" : k === "load" ? "1 connection didn't survive the load; listed below" : "");
      }
      outcome.finished = true;
      emit("migration", { director: args.target, outcome });
      const report = mockMigrationReport(plan, outcome, { dealer: config.reports?.dealer || null, contact: config.reports?.contact || null, logo: config.reports?.logo ?? null });
      return { outcome, plan, report, summary: "", undo: { backup: outcome.target_backup, director: args.target } };
    }
    case "load_backup": {
      log("You (openComposer)", "load_backup", String(a.backup));
      const x = backups().find((b) => b.file === a.backup)?.extras;
      const o = await propose([{ op: "load_project", label: String(a.backup) }], (a.reason as string) ?? null, "You (openComposer)");
      const left = x ? [x.media_database && "the media database (mm.db)", x.identity_database && "the identity database (identity.db)",
        x.images && `${x.images} images`, x.announcements && `${x.announcements} announcement files`].filter((v): v is string => !!v) : [];
      return left.length ? { ...o, not_restored: left, not_restored_note: "openComposer doesn't put these back on a controller yet; they stay in the backup file." } : o;
    }
  }
  throw `unknown action ${name}`;
}

/** What the controller's web API would list: every installed file that isn't a proxy or the
 *  room driver, described from the database fixture or the device using it. */
function controllerDrivers(): ControllerDriver[] {
  const users = new Map<string, MItem>();
  for (const it of project.items.values()) if (it.driver && !users.has(it.driver)) users.set(it.driver, it);
  return [...installed].flatMap((f): ControllerDriver[] => {
    const user = users.get(f);
    if (user && (user.kind === "proxy" || user.kind === "room")) return [];
    const doc = DRIVERS.find((d) => d.filename === f);
    const cat = user ? project.catalog.get(user.id) : undefined;
    const agent = exampleAgents.find((a) => a.filename === f);
    const isAgent = user?.kind === "agent" || !!agent;
    return [{
      filename: f, name: agent?.name ?? doc?.name ?? cat?.driver_name ?? f, manufacturer: agent?.manufacturer ?? doc?.manufacturer ?? cat?.manufacturer ?? "",
      model: agent?.model ?? doc?.model ?? cat?.model ?? "", version: agent?.version ?? doc?.version ?? cat?.version ?? null,
      searchTypes: doc?.search_types ?? (cat?.search_type ? [cat.search_type] : []), proxies: agent?.proxies ?? doc?.proxies ?? cat?.proxies ?? [],
      primaryProxy: agent?.proxies[0] ?? doc?.primary_proxy ?? cat?.proxies[0] ?? "",
      isAgent, isProxy: false, isCombo: !!agent, md5sum: agent ? "0123456789abcdef0123456789abcdef" : "",
      created: "2026-03-02T10:14:00Z", modified: "2026-09-30T14:03:44Z", certified: doc?.certified ?? true,
      category: isAgent ? "agent" : "device",
    }];
  });
}

/** `add_driver` as the backend builds it: install the file first when the controller lacks
 *  it (from the library, else downloaded from the database fixture and kept in the library),
 *  add the device, then identify it as "device 0" — the one just added. */
function addDriverOps(a: Args): Op[] {
  const file = String(a.filename);
  const ops: Op[] = [];
  let lib = library.find((x) => x.filename.toLowerCase() === file.toLowerCase());
  if (!installed.has(file)) {
    let source = lib?.source === "composer" ? "Composer's driver folder" : "the driver library";
    if (!lib) {
      const doc = DRIVERS.find((d) => d.filename.toLowerCase() === file.toLowerCase());
      if (!doc) {
        throw `${file} isn't in Control4's driver database. It isn't on this controller, in the driver library or on another `
          + "connected Director either; import the file into the library first.";
      }
      lib = {
        filename: doc.filename, name: doc.name, manufacturer: doc.manufacturer, model: doc.model, version: doc.version, creator: doc.creator,
        control_method: doc.control_method, search_types: doc.search_types, proxies: doc.proxies, network_bindings: [6001], size: 152_064,
        path: `~/Library/Application Support/com.openComposer.openComposer/drivers/${doc.filename}`, source: "library",
      };
      library = [...library, lib];
      source = "Control4's driver database (checksum verified)";
    }
    ops.push({ op: "install_driver", filename: file, source });
  }
  const name = String(a.name ?? "").trim() || lib?.name || DRIVERS.find((d) => d.filename === file)?.name || file;
  ops.push({ op: "add_device", room: Number(a.room), name, driver: file });
  const id = a.identify as { address: string; search_type: string; address_type?: number; binding?: number } | undefined;
  if (id) {
    ops.push({ op: "add_network_binding", device: 0, binding: id.binding ?? lib?.network_bindings[0] ?? 6001,
      address_type: id.address_type ?? 1, address: id.address, search_type: id.search_type });
  }
  return ops;
}

function describeSource(s: string) {
  if (s.startsWith("backup:")) return `backup ${s.slice(7)}`;
  return `live ${config.directors.find((d) => d.id === (s.split(":")[1] || config.active_director))?.name ?? "Director"}`;
}

async function handle(cmd: string, a: Args): Promise<unknown> {
  switch (cmd) {
    case "app_status":
      return { version: appVersion, config, identity, mcp: mcpStatus(), connected: [...connected],
        stdio_command: "/Applications/openComposer.app/Contents/MacOS/openComposer" };
    case "import_identity_pem":
    case "import_identity_p12": {
      await sleep(300);
      const file = String(a.cert ?? a.path).split(/[\\/]/).pop();
      identity = { loaded: true, unlocked: true, label: `${file} (Example Integration)`, fingerprint: "a4:9e:20:7c:1b:f3:58:d2:6a:0e", error: null };
      return null;
    }
    case "add_director": {
      const d = { id: `d-${Date.now().toString(36)}`, name: String(a.name || a.host), host: String(a.host), fingerprint: null,
        mode: (a.mode as AccessMode) ?? "approve", web_api: true, web_api_addr: null, web_api_fingerprint: null };
      config.directors.push(d);
      config.active_director ??= d.id;
      emit("config", config);
      return d;
    }
    case "update_director": {
      const d = config.directors.find((x) => x.id === a.id);
      if (d) {
        if (a.name != null) d.name = String(a.name);
        if (a.host != null) { d.host = String(a.host); d.fingerprint = null; }
        if (a.mode != null) d.mode = a.mode as AccessMode;
        if (a.webApi != null) d.web_api = !!a.webApi;
        if (a.webApiAddr != null) { d.web_api_addr = String(a.webApiAddr).trim() || null; d.web_api_fingerprint = null; }
        if (a.proxy != null) {
          const p = String(a.proxy).trim();
          if (p && !/^socks5h?:\/\/[^/]+$/.test(p)) throw `"${p}" isn't a SOCKS5 proxy: only socks5:// (and socks5h://) proxies are supported`;
          d.proxy = p || null;
        }
        if (a.address != null) d.address = String(a.address).trim() || null;
        if (a.mac != null) d.mac = String(a.mac).trim() || null;
      }
      emit("config", config);
      return null;
    }
    case "remove_director":
      config.directors = config.directors.filter((d) => d.id !== a.id);
      if (config.active_director === a.id) config.active_director = config.directors[0]?.id ?? null;
      connected.delete(String(a.id));
      emit("config", config);
      return null;
    case "set_active_director":
      config.active_director = String(a.id);
      emit("config", config);
      return null;
    case "forget_fingerprint": {
      const d = config.directors.find((x) => x.id === a.id);
      if (d) d.fingerprint = null;
      connected.delete(String(a.id));
      emit("director", { id: String(a.id), connected: false });
      emit("config", config);
      return null;
    }
    case "connect_director": {
      await sleep(600);
      const id = String(a.id);
      if (!identity.loaded) throw "no client certificate yet: import a certificate and its key (or a .p12) in Settings";
      const d = config.directors.find((x) => x.id === id);
      if (!d) throw `no Director called “${id}”`;
      if (d.host.endsWith(".local") && d.mode === "read_only") throw `could not reach ${d.host}:5021 (connection timed out)`;
      d.fingerprint ??= "5f:1c:9a:e2:44:0b:8d:37";
      connected.add(id);
      emit("director", { id, connected: true, info: info(id) });
      return { id, mode: d.mode, info: info(id) };
    }
    case "finish_setup":
      config.setup_done = !!a.done;
      emit("config", config);
      return null;
    case "disconnect_director":
      connected.delete(String(a.id));
      emit("director", { id: String(a.id), connected: false });
      return null;
    case "import_identity_files": {
      const paths = (a.paths as string[]) ?? [];
      if (paths.some((p) => /\.(p12|pfx)$/i.test(p)) && !a.password) throw "NEEDS_PASSWORD: that .p12 is password-protected; enter its password";
      // Composer's own AppData export is sealed with a Windows-stored password, so no typed
      // password opens it — the UI should steer to the SSH takeover.
      const stock = paths.find((p) => /\.(p12|pfx)$/i.test(p) && /appdata|control4[\\/]+composer/i.test(p));
      if (stock && a.password) throw `could not open ${stock}: MAC tag mismatch`;
      if (!paths.some((p) => /\.(pem|crt|cer|p12|pfx)$/i.test(p))) throw `no certificate in ${paths.join(", ")}; choose a certificate (.pem with its .key) or a .p12`;
      await sleep(300);
      identity = { loaded: true, unlocked: true, label: `${paths[0].split(/[\\/]/).pop()} (Example Integration)`, fingerprint: "a4:9e:20:7c:1b:f3:58:d2:6a:0e", error: null };
      return null;
    }
    case "discover_certs":
      // One found certificate, so the Certificate step's "found on this computer" row renders.
      // Only usable pem+key pairs are discovered; the locked composer.p12 is never offered.
      return [{ path: "C:\\Users\\you\\AppData\\Roaming\\Control4\\Composer\\composer.pem",
        label: "composer.pem", source: "Composer (AppData)" }];
    case "discover_controllers":
      await sleep(1500);
      return SDDP.filter((s) => s.device_type.startsWith("c4:control4_")).concat([
        { host: "c4-core3-000fff445566", address: "192.168.1.11", device_type: "c4:control4_core3:C4-CORE3", manufacturer: "Control4", model: "CORE3", driver: "" },
      ]).map((s) => ({
        kind: "200 OK", primary_proxy: "", proxies: [], config_url: "", max_age: 1800, headers: {}, ...s,
        // The CORE3 plays a secondary controller: no Director of its own.
        director: s.address === "192.168.1.11" ? "disabled" : "connected",
      }));
    case "action":
      return act(String(a.name) as ActionName, (a.args as Args | null) ?? {});
    case "bug_report": {
      const text = [
        "openComposer 0.3.13", "macOS 15.2 (aarch64)", "", "## Controllers",
        "- <controller-1> at <controller-2>: connected, approve, OS 3.3.3.660628 (active)", "", "## Recent activity",
        ...activity.slice(-30).map((x) => `${x.at.slice(0, 19).replace("T", " ")} ${x.ok ? "ok  " : "FAIL"} ${x.source} ${x.tool} (${x.ms} ms): ${x.summary}`),
        ...(a.includeLog ? ["", "## App log", "2026-12-25T15:06:01Z  INFO opencomposer: openComposer starting version=\"0.3.13\"",
          "2026-12-25T15:06:02Z  INFO opencomposer::state: connected to <controller-1> at <ip-1>:5021",
          "2026-12-25T15:06:09Z  WARN c4::broker: web API token refused by <ip-1>: 401"] : []),
      ].join("\n");
      return { text, version: "0.3.13", os: "macOS 15.2 (aarch64)", controller: "OS 3.3.3.660628", removed: [["addresses", 1], ["controller names", 2]] };
    }
    case "save_bug_report":
      return "/Users/you/Downloads/openComposer-diagnostics.txt";
    // No crash waiting at launch here: it would sit over every screenshot.
    case "crash_reports":
      return [];
    case "crash_dismiss":
      if (a.never) mockCrashAsks = false;
      return null;
    case "crash_asks":
      return mockCrashAsks;
    case "set_crash_asks":
      mockCrashAsks = !!a.ask;
      return null;
    case "record_ui_crash": {
      const at = new Date().toISOString();
      const text = ["openComposer 0.4.0", "macOS 15.2 (aarch64)", "", "## Crash", "openComposer's window hit an error it couldn't recover from.",
        `Message: ${a.message}`, "", "## Stack", String(a.stack ?? ""), "", "## App log (last lines)", "(sample log from the browser fixture)"].join("\n");
      return { id: `crash-${Date.now()}`, at, source: "ui", message: String(a.message), location: null, thread: null,
        version: "0.4.0", os: "macOS 15.2 (aarch64)", count: 1, text, offered: false };
    }
    case "export_identity":
      return "/Users/you/opencomposer-server/secrets";
    case "controller_log_start":
      return logStart(String(a.file), (e) => emit("controller-log", e));
    case "controller_log_stop":
      logStop(Number(a.id));
      return null;
    case "terminal_open": {
      const mode = config.directors.find((d) => d.id === config.active_director)?.mode ?? "approve";
      const opened = terminalOpen(mode, a.confirmed === true, (e) => emit("terminal-output", e));
      log("You (openComposer)", "terminal", `opened a root shell on ${opened.director} (${opened.host})`);
      return opened;
    }
    case "terminal_input":
      terminalInput(Number(a.id), String(a.data), (e) => emit("terminal-output", e), (e) => emit("terminal-exit", e));
      return null;
    case "terminal_resize":
      return null;
    case "terminal_close":
      terminalClose(Number(a.id), (e) => emit("terminal-exit", e));
      return null;
    case "set_ui_context":
      uiContext = a.context as UiContext;
      return null;
    case "approvals":
      return approvals;
    case "decide_approval":
      return decide(String(a.id), !!a.approve, (a.note as string | null) ?? null);
    case "activity":
      return activity;
    case "update_mcp":
      if (a.port != null) config.mcp.port = Number(a.port);
      if (a.lan != null) config.mcp.lan = !!a.lan;
      if (a.newToken) config.mcp.token = [...crypto.getRandomValues(new Uint8Array(24))].map((b) => b.toString(16).padStart(2, "0")).join("");
      emit("config", config);
      emit("mcp", mcpStatus());
      return mcpStatus();
    case "update_agent":
      if (a.provider) config.agent.provider = a.provider as Provider;
      if (a.claudePath != null) config.agent.claude_path = String(a.claudePath) || null;
      if (a.codexPath != null) config.agent.codex_path = String(a.codexPath) || null;
      if (a.model != null) config.agent.model = String(a.model) || null;
      emit("config", config);
      return null;
    case "mcp_auth_pending":
      return authPending;
    case "mcp_auth_decide": {
      const i = authPending.findIndex((x) => x.id === a.id);
      if (i < 0) return false;
      const [req] = authPending.splice(i, 1);
      if (a.approve) grants = [...grants, { id: `g-${Date.now().toString(36)}`, client_name: req.client_name, created: now(), last_used: null }];
      emit("mcp-auth-decided", { id: req.id, approve: !!a.approve });
      emit("config", config);
      return true;
    }
    case "mcp_grants":
      return grants;
    case "mcp_revoke":
      grants = grants.filter((g) => g.id !== a.id);
      emit("config", config);
      return null;
    case "agent_providers":
      await sleep(250);
      return [
        { provider: "claude", installed: true, path: config.agent.claude_path ?? "/Users/you/.local/bin/claude", version: "2.1.40 (Claude Code)" },
        { provider: "codex", installed: !!config.agent.codex_path, path: config.agent.codex_path, version: config.agent.codex_path ? "codex-cli 0.48.0" : null },
      ];
    case "agent_list":
      return [...conversations].sort((x, y) => y.created.localeCompare(x.created));
    case "agent_new": {
      const c: ConversationInfo = { id: `c-${Date.now().toString(36)}`, provider: (a.provider as Provider) ?? config.agent.provider,
        title: "New conversation", created: now(), busy: false, entries: [], cost_usd: 0,
        model: (a.model as string) || null, effort: (a.effort as Effort) || null, tools: null };
      conversations.unshift(c);
      return c;
    }
    case "agent_configure": {
      const c = conv(String(a.id));
      if (c.busy) throw "wait for the current reply to finish (or stop it) before switching";
      c.model = (a.model as string) || null;
      c.effort = (a.effort as Effort) || null;
      // The real CLI restarts with --resume and reports itself again on the next message.
      if (c.tools != null) c.tools = null;
      emit("agent", c);
      return c;
    }
    case "agent_send": {
      const c = conv(String(a.id));
      if (c.busy) throw "still working on the previous message";
      if (c.title === "New conversation") c.title = String(a.text).slice(0, 60);
      const files = (a.attachments as string[] | undefined) ?? [];
      // The backend copies attachments next to the conversation and tells the agent where.
      const text = files.length
        ? `${a.text}\n\nAttached files (read them with your Read tool):\n${files.map((f) => `- attachments/${c.id}/${f.split(/[\\/]/).pop()}`).join("\n")}`
        : String(a.text);
      c.busy = true;
      push(c, { role: "user", text, at: now() });
      void agentTurn(c, text);
      return null;
    }
    case "agent_stop": {
      const c = conv(String(a.id));
      c.busy = false;
      const last = c.entries[c.entries.length - 1];
      if (last?.role === "assistant") last.streaming = false;
      push(c, { role: "status", text: "Stopped." });
      return null;
    }
    case "agent_delete": {
      const i = conversations.findIndex((x) => x.id === a.id);
      if (i >= 0) conversations.splice(i, 1);
      return null;
    }
    case "update_status":
      return update;
    case "check_for_update": {
      Object.assign(update, { checking: true, error: null });
      emit("update", update);
      await sleep(900);
      const finds = updateChecks++ > 0 || flags.has("update");
      const next = changelogSections().find((r) => r.version.toLowerCase() === "unreleased");
      Object.assign(update, {
        checking: false, checked_at: new Date().toISOString(),
        available: finds ? { version: "0.3.12", notes: next?.notes ?? null, date: new Date().toISOString() } : null,
      });
      // Downloads in the background, as the app does with automatic checks on.
      const version = update.available?.version;
      const fetching = update.download?.version === version && update.download?.state !== "failed";
      if (version && config.updates.auto_check && config.updates.skipped !== version && !fetching) {
        update.download = { state: "downloading", version, downloaded: 0, total: 31_000_000 };
        void (async () => {
          for (let downloaded = 0; downloaded < 31_000_000; downloaded += 1_300_000) {
            if (update.download?.version !== version || update.download.state !== "downloading") return;
            update.download = { ...update.download, downloaded };
            emit("update-progress", { version, downloaded, total: 31_000_000 });
            await sleep(150);
          }
          if (update.download?.version !== version) return;
          update.download = { state: "ready", version };
          emit("update", update);
        })();
      }
      emit("update", update);
      return update;
    }
    case "skip_update":
      config.updates.skipped = (a.version as string | null) ?? null;
      if (update.download && update.download.version === config.updates.skipped) {
        update.download = null;
        emit("update", update);
      }
      emit("config", config);
      return null;
    case "whats_new":
      return whatsNewShown ? null : {
        from: "0.3.10", to: "0.3.11",
        releases: changelogSections().filter((r) => r.version === "0.3.11" || r.version === "0.3.10"),
      };
    case "dismiss_whats_new":
      whatsNewShown = true;
      return null;
    case "open_url":
      window.open(String(a.url), "_blank", "noopener,noreferrer");
      return null;
    case "install_update": {
      if (!update.available) throw "No update to install: check for updates first.";
      update.installing = true;
      emit("update", update);
      const total = 31_000_000;
      if (update.download?.state !== "ready") {
        for (let downloaded = 0; downloaded < total; downloaded += 2_600_000) {
          emit("update-progress", { downloaded, total });
          await sleep(120);
        }
      }
      emit("update-progress", { downloaded: total, total });
      update.installing = false;
      emit("update", update);
      throw "The fixture backend can't restart; the real app would now open the new version.";
    }
    case "set_auto_update":
      config.updates.auto_check = !!a.enabled;
      if (!a.enabled && update.download?.state === "downloading") {
        update.download = null;
        emit("update", update);
      }
      emit("config", config);
      return null;
    case "set_install_on_quit":
      config.updates.install_on_quit = !!a.enabled;
      emit("config", config);
      return null;
    case "set_service_status":
      config.service_status = !!a.enabled;
      emit("config", config);
      return null;
    case "set_report_branding":
      config.reports = {
        dealer: String(a.dealer ?? "").trim(), contact: String(a.contact ?? "").trim(),
        // No file to read in the browser: a plain mark stands in for the chosen image.
        logo: a.clearLogo ? null : a.logoPath ? `data:image/svg+xml;utf8,${encodeURIComponent(LOGO)}` : config.reports?.logo ?? null,
      };
      emit("config", config);
      return null;
    case "set_driver_auto_update":
      config.driver_updates = { ...(config.driver_updates ?? { every_hours: 24 }), auto: !!a.enabled,
        every_hours: (a.everyHours as number | null) ?? config.driver_updates?.every_hours ?? 24 };
      emit("config", config);
      return null;
    case "get_logs":
      return [
        "2026-12-02T20:00:00.000Z  INFO openComposer: openComposer starting version=0.3.1",
        "2026-12-02T20:00:02.100Z  INFO mcp: server listening port=7710",
        "2026-12-02T20:01:10.400Z  INFO takeover: stage host=192.168.10.230 stage=connect status=running",
        "2026-12-02T20:01:14.900Z  INFO takeover: stage host=192.168.10.230 stage=connect status=ok",
        "(this is sample log text from the browser fixture)",
      ].join("\n");
    case "open_logs_dir":
      return null;
    case "set_appearance":
      config.appearance = normalizeAppearance(a.appearance as Parameters<typeof normalizeAppearance>[0]);
      emit("config", config);
      return null;
    case "takeover_status":
      return takeoverCa
        ? { has_ca: true, ca_label: takeoverCa.label, ca_cn: takeoverCa.cn }
        : { has_ca: false, ca_label: null, ca_cn: null };
    case "adopt_gary_ca":
      await sleep(300);
      takeoverCa = { label: `adopted from ${a.folder}`, cn: "ca1-beta2.control4.com" };
      identity = { loaded: true, unlocked: true, label: `issued by ${takeoverCa.cn}`, fingerprint: "b7:3c:91:de:04:2a:11:22", error: null };
      return { ca_cn: takeoverCa.cn, issued_cn: "Composer_openComposer" };
    case "take_over_controller": {
      if (!a.confirm) throw "the takeover changes the controller and reboots it: confirm it first";
      const p = (a.params ?? {}) as Args;
      const ver = String(p.os_version ?? "");
      const modern = /^(4\.[2-9]|[5-9])/.test(ver);
      if (modern && (!p.account_email || !p.account_password))
        throw "this controller (OS 4.2+) needs your Control4 account email and password to re-enable SSH for the takeover";
      const host = String(p.host ?? "");
      const step = (stage: TakeoverStage, status: TakeoverStepStatus, detail = "") => emit("takeover-progress", { host, stage, status, detail });
      step("connect", "running", "connecting over SSH");
      await sleep(600);
      if (modern) {
        step("connect", "running", "SSH is off. Signing in to your Control4 account to turn it on");
        await sleep(700);
        step("connect", "running", "turning SSH on");
        await sleep(500);
      }
      step("connect", "ok", "logged in as root");
      await sleep(200);
      step("trust", "running");
      await sleep(800);
      step("trust", "ok", modern ? "3 patched, 0 already trusted, 0 not present" : "2 patched, 0 already trusted, 0 not present");
      if (modern && p.mqtt) {
        step("mqtt", "running");
        await sleep(400);
        step("mqtt", "ok", "message bus set up");
      } else {
        step("mqtt", "skip");
      }
      brokerTrusted = true;
      brokerPending = !p.reboot;
      if (p.reboot) {
        step("reboot", "running");
        await sleep(400);
        step("reboot", "ok", "rebooting, back in a few minutes");
      } else {
        step("reboot", "skip", "restart needed: the change takes effect when the controller next restarts");
      }
      step("identity", "running");
      await sleep(300);
      step("identity", "ok", "client certificate ready");
      takeoverCa ??= { label: "generated", cn: "openComposer CA" };
      identity = { loaded: true, unlocked: true, label: `issued by ${takeoverCa.cn}`, fingerprint: "b7:3c:91:de:04:2a:11:22", error: null };
      return {
        era: modern ? "Modern" : "Derived",
        patched: ["/opt/control4/etc/ssl/certs/clientca-prod.pem", "/etc/openvpn/clientca-prod.pem", "/etc/mosquitto/certs/ca-chain.pem"].slice(modern ? 0 : 1),
        already_patched: [],
        missing: [],
        rebooted: !!p.reboot,
        restart_needed: !p.reboot,
        issued_cn: "Composer_openComposer",
        ca_label: takeoverCa.label,
        mqtt_patched: modern && !!p.mqtt,
      };
    }
    case "revert_takeover": {
      if (!a.confirm) throw "reverting changes the controller and reboots it: confirm it first";
      const p = (a.params ?? {}) as Args;
      const ver = String(p.os_version ?? "");
      const modern = /^(4\.[2-9]|[5-9])/.test(ver);
      if (modern && (!p.account_email || !p.account_password))
        throw "this controller (OS 4.2+) needs your Control4 account email and password to re-enable SSH for the revert";
      await sleep(1200);
      brokerTrusted = false;
      return {
        era: modern ? "Modern" : "Derived",
        patched: ["/opt/control4/etc/ssl/certs/clientca-prod.pem", "/etc/openvpn/clientca-prod.pem", "/etc/mosquitto/certs/ca-chain.pem"].slice(modern ? 0 : 1),
        already_patched: [],
        missing: [],
        rebooted: !!p.reboot,
        issued_cn: "",
        ca_label: takeoverCa?.label ?? "",
        mqtt_patched: false,
      };
    }
  }
  throw `unknown command ${cmd}`;
}

let mockCrashAsks = true;

export async function invoke<T>(cmd: string, args?: Args): Promise<T> {
  // A local backend's own delay. Under node (the CI perf trace serves these fixtures over HTTP)
  // the network adds a fixed round trip instead, so runs compare.
  if (typeof window !== "undefined") await sleep(40 + Math.random() * 80);
  // Cloned both ways, like a real IPC boundary: nothing the UI does to a result reaches this state.
  return structuredClone(await handle(cmd, structuredClone(args ?? {}))) as T;
}
