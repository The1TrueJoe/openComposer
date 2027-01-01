/** Where things are in the app: the pages in the left rail, the tabs inside them, and where an
 *  old address (a page or tab that moved) goes now. Everything that sends the person somewhere
 *  (the rail, the menus, the palette, Doctor's fixes, an assistant's `ui_show`) goes through
 *  `resolvePlace`, so a moved page never leaves a dead link. */

// Plain data, no React: `keymap.ts` and its checks under node read it. The rail's icons are in
// `components/Rail.tsx`.

export type View =
  | "home" | "design" | "programming" | "drivers" | "system" | "network" | "cameras" | "backups"
  | "agent" | "reports" | "history" | "settings";

export interface ViewSpec {
  id: View;
  label: string;
  /** Words the palette also matches. */
  keywords: string;
  /** The rail's lower group, after a divider: pages used less often. */
  lower?: boolean;
}

/** The rail, top to bottom. Settings is pinned to the rail's foot. */
export const VIEWS: ViewSpec[] = [
  { id: "home", label: "Home", keywords: "start overview attention status" },
  { id: "design", label: "Design", keywords: "project tree rooms devices" },
  { id: "programming", label: "Programming", keywords: "events scripts" },
  { id: "drivers", label: "Drivers", keywords: "driver library updates develop" },
  { id: "system", label: "System", keywords: "controller doctor terminal files os update" },
  { id: "network", label: "Network", keywords: "zigbee zwave addresses scan" },
  { id: "cameras", label: "Cameras", keywords: "camera video snapshot stream rtsp mjpeg" },
  { id: "backups", label: "Backups", keywords: "restore compare c4p" },
  { id: "agent", label: "Agent", keywords: "assistant chat", lower: true },
  { id: "reports", label: "Reports", keywords: "print export pdf", lower: true },
  { id: "history", label: "History", keywords: "activity log changes tool calls", lower: true },
  { id: "settings", label: "Settings", keywords: "preferences options" },
];

export const VIEW = new Map(VIEWS.map((v) => [v.id, v]));

export interface TabSpec {
  id: string;
  label: string;
  /** Words the palette also matches: old names of the place included, so habits still find it. */
  keywords?: string;
}

/** The tabs of each page that has them, as the page lists them. */
export const TABS: Partial<Record<View, TabSpec[]>> = {
  drivers: [
    { id: "mine", label: "My drivers", keywords: "installed controller library on this computer" },
    { id: "search", label: "Search", keywords: "find a driver online database registry add to room" },
    { id: "library", label: "Library", keywords: "browse download bulk manufacturer" },
    { id: "updates", label: "Updates", keywords: "driver updates newer version update all schedule backups settings" },
    { id: "develop", label: "Develop", keywords: "driver projects build source tests bench pull request template" },
  ],
  system: [
    { id: "overview", label: "Overview", keywords: "memory load disks" },
    { id: "processes", label: "Processes", keywords: "cpu memory" },
    { id: "maintenance", label: "Maintenance", keywords: "restart reboot director secondary controllers" },
    { id: "services", label: "Services" },
    { id: "logs", label: "Logs", keywords: "controller log" },
    { id: "network", label: "Network", keywords: "interfaces sockets" },
    { id: "software", label: "Software", keywords: "packages" },
    { id: "kernel", label: "Kernel", keywords: "dmesg" },
    { id: "doctor", label: "Doctor", keywords: "health checks problems" },
    { id: "project", label: "Project check", keywords: "handover audit finish unused empty" },
    { id: "update", label: "System update", keywords: "os update firmware touch screens remotes backups" },
    { id: "files", label: "Files" },
    { id: "terminal", label: "Terminal", keywords: "shell ssh" },
  ],
  network: [
    { id: "project", label: "In the project", keywords: "ip devices addresses" },
    { id: "sddp", label: "SDDP scan", keywords: "discover" },
    { id: "scan", label: "Network scan", keywords: "lan hosts" },
    { id: "speed", label: "Speed test", keywords: "bandwidth internet" },
    { id: "wifi", label: "Wi-Fi", keywords: "channels" },
    { id: "mqtt", label: "MQTT" },
    { id: "zigbee", label: "Zigbee", keywords: "mesh" },
    { id: "zwave", label: "Z-Wave" },
    { id: "terminal", label: "Terminal", keywords: "ssh telnet lan" },
  ],
  programming: [
    { id: "editor", label: "Editor", keywords: "events scripts when then program" },
    { id: "live", label: "Live events", keywords: "feed what the house pushes as it runs" },
  ],
  history: [
    { id: "changes", label: "Changes", keywords: "applied approved declined undone approvals" },
    { id: "calls", label: "Tool calls", keywords: "activity mcp agent log" },
  ],
  settings: [
    { id: "directors", label: "Directors", keywords: "controllers address access read-only certificate fingerprint proxy" },
    { id: "setup", label: "Setup", keywords: "first run find controller certificate" },
    { id: "takeover", label: "Takeover", keywords: "root ssh mqtt ca" },
    { id: "appearance", label: "Appearance", keywords: "theme dark light accent text size" },
    { id: "shortcuts", label: "Shortcuts", keywords: "keyboard keys" },
    { id: "agent", label: "Agent", keywords: "claude codex model provider" },
    { id: "mcp", label: "MCP server", keywords: "token port clients" },
    { id: "updates", label: "App updates", keywords: "openComposer version install on quit" },
    { id: "service-status", label: "Snap One status", keywords: "service status outage" },
    { id: "speed-test", label: "Speed test", keywords: "endpoint cloudflare ovh" },
    { id: "server", label: "Automation server", keywords: "container headless certificate export" },
    { id: "help", label: "Help", keywords: "bug report logs feature crash" },
  ],
};

/** A page and, optionally, one of its tabs. */
export interface Place {
  view: View;
  tab?: string | null;
}

/** Old places and where they are now: [view, tab or "*" for any] → place. */
const MOVED: [string, string, Place][] = [
  ["backups", "drivers", { view: "drivers", tab: "updates" }],
  ["backups", "system", { view: "system", tab: "update" }],
  ["settings", "driver-updates", { view: "drivers", tab: "updates" }],
  ["drivers", "projects", { view: "drivers", tab: "develop" }],
  ["activity", "*", { view: "history", tab: "calls" }],
];

const isView = (v: string): v is View => VIEW.has(v as View);

/** Where `view` (and `tab`) is now, or null for a page that never existed. The tab is the
 *  page's to check (`usePageTab`): one it doesn't have opens it on its first. */
export function resolvePlace(view: string, tab?: string | null): Place | null {
  for (const [v, t, to] of MOVED) {
    if (v === view && (t === "*" || t === tab)) return to;
  }
  if (!isView(view)) return null;
  return { view, tab: tab || null };
}

/** "Drivers › Updates", or "Drivers". */
export function placeLabel(p: Place): string {
  const page = VIEW.get(p.view)?.label ?? p.view;
  const tab = p.tab ? TABS[p.view]?.find((t) => t.id === p.tab)?.label : undefined;
  return tab ? `${page} › ${tab}` : page;
}

export const samePlace = (a: Place, b: Place) => a.view === b.view && (a.tab ?? null) === (b.tab ?? null);
