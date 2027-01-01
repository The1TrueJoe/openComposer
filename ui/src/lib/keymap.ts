/** The app's commands and their keyboard shortcuts: one list, read by the shortcut listener,
 *  the application menus (native on macOS, drawn in the window elsewhere), the command palette
 *  and the Keyboard Shortcuts sheet, so a key shown anywhere is the key that works. What each
 *  command does is the shell's (App.tsx); this file only names them and says where they sit. */

import { TABS, VIEWS, type View } from "./nav.ts";

export type PlaceId = `place:${View}/${string}`;

export type CommandId =
  | "palette" | "find" | "shortcuts" | "ask"
  | "undo" | "redo" | "backup" | "refresh" | "approvals"
  | "settings" | "bug" | "switch" | "setup"
  | "back" | "forward" | "rail" | "fullscreen"
  | "cut" | "copy" | "paste" | "delete" | "selectAll"
  | "logs" | "feature" | "docs"
  | `page:${View}`
  | PlaceId;

export type CommandGroup = "General" | "Edit" | "Project" | "Pages" | "Places" | "Settings";

export interface CommandSpec {
  id: CommandId;
  title: string;
  /** The words in a menu, where the title would repeat the menu's name ("Go to Design" in View). */
  menu?: string;
  group: CommandGroup;
  /** `Mod` is Cmd on a Mac and Ctrl elsewhere: "Mod+Shift+Z", "F1", "Mod+,". */
  keys: string[];
  /** Extra keys only off the Mac, where they are the habit ("Ctrl+Y" for redo). */
  pcKeys?: string[];
  /** Extra keys only on the Mac ("Cmd+[" for back). */
  macKeys?: string[];
  /** Fires while a text field has focus. Off for undo and redo: a field's own undo comes first. */
  inFields?: boolean;
  /** The text field or the system handles the key (copy, paste): it is shown, never listened for. */
  native?: boolean;
  /** Other words the palette matches. */
  keywords?: string;
}

/** Mod+1 … Mod+9 go to the rail's first nine pages. */
const PAGE_KEYS = VIEWS.filter((v) => v.id !== "settings").slice(0, 9).map((v) => v.id);

const page = (v: (typeof VIEWS)[number]): CommandSpec => {
  const i = PAGE_KEYS.indexOf(v.id);
  return {
    id: `page:${v.id}`, title: `Go to ${v.label}`, menu: v.label, group: "Pages",
    keys: i >= 0 ? [`Mod+${i + 1}`] : [], inFields: true, keywords: v.keywords,
  };
};

/** Every tab of every page, so the palette (and the menus) can open it directly. */
const places = (): CommandSpec[] => Object.entries(TABS).flatMap(([view, tabs]) => {
  const v = VIEWS.find((x) => x.id === view)!;
  return tabs!.map((t): CommandSpec => ({
    id: `place:${v.id}/${t.id}`, title: `${v.label} › ${t.label}`, menu: t.label,
    group: v.id === "settings" ? "Settings" : "Places", keys: [],
    keywords: [v.label, t.keywords].filter(Boolean).join(" "),
  }));
});

export const COMMANDS: CommandSpec[] = [
  { id: "palette", title: "Command palette", group: "General", keys: ["Mod+K"], inFields: true, keywords: "search run" },
  { id: "find", title: "Find in project", menu: "Find…", group: "General", keys: ["Mod+F"], inFields: true, keywords: "search rooms devices drivers agents events variables" },
  { id: "ask", title: "Ask the agent", menu: "Ask the agent…", group: "General", keys: ["Mod+J"], inFields: true, keywords: "assistant chat question ai" },
  { id: "shortcuts", title: "Keyboard shortcuts", group: "General", keys: ["F1", "Mod+/"], inFields: true, keywords: "keys help" },
  { id: "settings", title: "Open settings", menu: "Settings…", group: "General", keys: ["Mod+,"], inFields: true, keywords: "preferences options" },
  { id: "back", title: "Back", group: "General", keys: [], macKeys: ["Mod+["], pcKeys: ["Alt+ArrowLeft"], keywords: "previous page history" },
  { id: "forward", title: "Forward", group: "General", keys: [], macKeys: ["Mod+]"], pcKeys: ["Alt+ArrowRight"], keywords: "next page history" },
  { id: "rail", title: "Show or hide page labels", menu: "Page labels", group: "General", keys: ["Mod+B"], keywords: "sidebar rail collapse expand icons" },
  { id: "fullscreen", title: "Full screen", group: "General", keys: [], keywords: "window maximize" },
  { id: "bug", title: "Report a bug", menu: "Report a bug…", group: "General", keys: [], keywords: "issue problem diagnostics" },
  { id: "feature", title: "Suggest a feature", menu: "Suggest a feature…", group: "General", keys: [], keywords: "idea request" },
  { id: "logs", title: "Open the log folder", group: "General", keys: [], keywords: "logs diagnostics files" },
  { id: "docs", title: "Documentation", group: "General", keys: [], keywords: "help guide manual site" },
  { id: "switch", title: "Switch controller", menu: "Connect to a controller…", group: "General", keys: [], keywords: "connect director disconnect" },
  { id: "setup", title: "Run setup again", menu: "Run setup again…", group: "General", keys: [], keywords: "first run find controller certificate" },
  { id: "undo", title: "Undo the last change", menu: "Undo", group: "Edit", keys: ["Mod+Z"] },
  { id: "redo", title: "Redo", group: "Edit", keys: ["Mod+Shift+Z"], pcKeys: ["Ctrl+Y"] },
  { id: "cut", title: "Cut", group: "Edit", keys: ["Mod+X"], native: true },
  { id: "copy", title: "Copy", group: "Edit", keys: ["Mod+C"], native: true },
  { id: "paste", title: "Paste", group: "Edit", keys: ["Mod+V"], native: true },
  { id: "delete", title: "Delete", group: "Edit", keys: [], macKeys: ["Backspace"], pcKeys: ["Delete"], native: true },
  { id: "selectAll", title: "Select all", group: "Edit", keys: ["Mod+A"], native: true },
  { id: "backup", title: "Back up the project", menu: "Back up now", group: "Project", keys: ["Mod+S"], inFields: true, keywords: "save c4p" },
  { id: "refresh", title: "Refresh the project", menu: "Refresh", group: "Project", keys: ["Mod+R"], inFields: true, keywords: "reload reread" },
  { id: "approvals", title: "Show approvals", menu: "Approvals", group: "Project", keys: ["Mod+Shift+A"], inFields: true, keywords: "changes pending" },
  ...VIEWS.map(page),
  ...places(),
];

export const COMMAND = new Map(COMMANDS.map((c) => [c.id, c]));

/** The keys a command answers to on this platform. */
export function keysOf(c: CommandSpec, mac: boolean): string[] {
  return mac ? [...c.keys, ...(c.macKeys ?? [])] : [...c.keys, ...(c.pcKeys ?? [])];
}

interface Combo { key: string; mod: boolean; ctrl: boolean; shift: boolean; alt: boolean }

function parse(combo: string): Combo {
  const parts = combo.split("+");
  // "Mod++" would be the plus key; nothing here uses it, so the last part is the key.
  const key = parts.pop()!.toLowerCase();
  const has = (m: string) => parts.includes(m);
  return { key, mod: has("Mod"), ctrl: has("Ctrl"), shift: has("Shift"), alt: has("Alt") };
}

export interface KeyLike { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }

/** Whether a key event is this combo, with no extra modifiers held. */
export function matches(combo: string, e: KeyLike, mac: boolean): boolean {
  const c = parse(combo);
  const meta = mac ? c.mod : false;
  const ctrl = mac ? c.ctrl : c.mod || c.ctrl;
  return e.key.toLowerCase() === c.key && e.metaKey === meta && e.ctrlKey === ctrl && e.shiftKey === c.shift && e.altKey === c.alt;
}

/** The command a key event is for, if any. Native ones (copy, paste) are left to the system. */
export function commandFor(e: KeyLike, mac: boolean, list: CommandSpec[] = COMMANDS): CommandSpec | null {
  return list.find((c) => !c.native && keysOf(c, mac).some((k) => matches(k, e, mac))) ?? null;
}

const MAC_SIGNS: Record<string, string> = { Ctrl: "⌃", Alt: "⌥", Shift: "⇧", Mod: "⌘" };
const KEY_SIGNS: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Backspace: "⌫" };

/** "⇧⌘Z" on a Mac, "Ctrl+Shift+Z" elsewhere. */
export function formatCombo(combo: string, mac: boolean): string {
  const parts = combo.split("+");
  const key = parts.pop()!;
  const shown = KEY_SIGNS[key] ?? (key.length === 1 ? key.toUpperCase() : key);
  if (mac) {
    const order = ["Ctrl", "Alt", "Shift", "Mod"];
    return order.filter((m) => parts.includes(m)).map((m) => MAC_SIGNS[m]).join("") + shown;
  }
  return [...parts.map((m) => (m === "Mod" ? "Ctrl" : m)), shown].join("+");
}

/** The first key of a command as the menus write it, or nothing. */
export function shortcutOf(id: CommandId, mac: boolean): string | undefined {
  const c = COMMAND.get(id);
  const k = c && keysOf(c, mac)[0];
  return k ? formatCombo(k, mac) : undefined;
}

/** A key in the form the native menu's accelerators take ("CmdOrCtrl+Shift+Z"), or nothing for
 *  one the menu must not take from text fields (Backspace). */
export function acceleratorOf(id: CommandId, mac: boolean): string | undefined {
  const c = COMMAND.get(id);
  const k = c && !c.native ? keysOf(c, mac)[0] : undefined;
  if (!k) return undefined;
  return k.split("+").map((p) => (p === "Mod" ? "CmdOrCtrl" : p === "ArrowLeft" ? "Left" : p === "ArrowRight" ? "Right" : p)).join("+");
}

// ---- the application menus ------------------------------------------------------------------

/** What the system draws on its own: the Mac's Services, Hide, Quit, and the text field
 *  commands whose native versions work in every field (cut, copy, paste, select all). */
export type NativeRole =
  | "about" | "services" | "hide" | "hide_others" | "show_all" | "quit"
  | "cut" | "copy" | "paste" | "select_all" | "minimize" | "zoom" | "fullscreen" | "close_window";

export type MenuEntry =
  | CommandId
  | "-"
  /** A system item on the Mac; elsewhere the command, if there is one, or nothing. */
  | { native: NativeRole; command?: CommandId }
  /** Filled in by the shell when the menu is drawn: the saved controllers. */
  | { list: "directors" };

export interface MenuSpec {
  id: string;
  title: string;
  items: MenuEntry[];
  /** Only in the Mac's menu bar (the app menu); the window draws it nowhere. */
  macOnly?: boolean;
}

export const MENUS: MenuSpec[] = [
  {
    id: "app", title: "openComposer", macOnly: true, items: [
      { native: "about" }, "-", "settings", "-", { native: "services" }, "-",
      { native: "hide" }, { native: "hide_others" }, { native: "show_all" }, "-", { native: "quit" },
    ],
  },
  { id: "file", title: "File", items: ["switch", "setup", "-", "backup", "-", "settings", { native: "close_window" }] },
  {
    id: "edit", title: "Edit", items: [
      "undo", "redo", "-",
      { native: "cut", command: "cut" }, { native: "copy", command: "copy" }, { native: "paste", command: "paste" },
      "delete", { native: "select_all", command: "selectAll" }, "-", "find", "palette",
    ],
  },
  {
    id: "view", title: "View", items: [
      "back", "forward", "-", "rail", "approvals", "-",
      ...VIEWS.filter((v) => v.id !== "settings").map((v): CommandId => `page:${v.id}`),
      "-", { native: "fullscreen", command: "fullscreen" },
    ],
  },
  {
    id: "project", title: "Project", items: [
      "refresh", "backup", "-", "page:backups", "page:reports", "place:history/changes", "approvals", "-", "find",
    ],
  },
  {
    id: "controller", title: "Controller", items: [
      "place:system/overview", "place:system/doctor", "place:system/update", "place:system/maintenance", "-",
      "place:system/logs", "place:system/files", "place:system/terminal", "-", "switch", "place:settings/directors",
    ],
  },
  {
    id: "tools", title: "Tools", items: [
      "place:drivers/library", "place:drivers/updates", "place:drivers/develop", "-",
      "place:network/scan", "place:network/speed", "place:network/zigbee", "-", "ask", "page:agent", "place:settings/mcp",
    ],
  },
  { id: "window", title: "Window", items: [{ native: "minimize" }, { native: "zoom" }, "-", { list: "directors" }] },
  { id: "help", title: "Help", items: ["shortcuts", "docs", "-", "bug", "feature", "logs"] },
];

/** Where a tab's own name is too short out of its page ("Updates" in Tools). */
const MENU_LABELS: Partial<Record<CommandId, string>> = {
  "place:system/overview": "Controller overview",
  "place:drivers/library": "Driver library",
  "place:drivers/updates": "Driver updates",
  "place:drivers/develop": "Develop a driver",
  "place:history/changes": "Change history",
  "place:settings/directors": "Manage controllers…",
  "place:settings/mcp": "MCP server settings…",
  "page:backups": "Backups and compare",
};

/** A command's words in a menu. */
export function menuLabel(id: CommandId): string {
  const c = COMMAND.get(id);
  return MENU_LABELS[id] ?? c?.menu ?? c?.title ?? id;
}
