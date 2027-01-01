/** The app's commands and their keyboard shortcuts: one list, read by the shortcut listener,
 *  the command palette and the Keyboard Shortcuts sheet, so a key shown anywhere is the key
 *  that works. What each command does is the shell's (App.tsx); this file only names them. */

import type { View } from "./shell";

export type CommandId =
  | "palette" | "find" | "shortcuts" | "ask"
  | "undo" | "redo" | "backup" | "refresh" | "approvals"
  | "settings" | "bug" | "switch"
  | `page:${View}`;

export type CommandGroup = "General" | "Project" | "Pages";

export interface CommandSpec {
  id: CommandId;
  title: string;
  group: CommandGroup;
  /** `Mod` is Cmd on a Mac and Ctrl elsewhere: "Mod+Shift+Z", "F1", "Mod+,". */
  keys: string[];
  /** Extra keys only off the Mac, where they are the habit ("Ctrl+Y" for redo). */
  pcKeys?: string[];
  /** Fires while a text field has focus. Off for undo and redo: a field's own undo comes first. */
  inFields?: boolean;
  /** Other words the palette matches. */
  keywords?: string;
}

const PAGES: [View, string, string][] = [
  ["design", "Design", "project tree rooms devices"],
  ["network", "Network", "zigbee zwave addresses"],
  ["system", "System", "controller terminal files"],
  ["programming", "Programming", "events scripts"],
  ["drivers", "Drivers", "driver projects library"],
  ["agent", "Agent", "assistant chat"],
  ["backups", "Backups", "restore library"],
  ["reports", "Reports", "print export"],
  ["activity", "Activity", "log history"],
  // Past the ninth, a page has no number key; new pages go last so the keys don't move.
  ["cameras", "Cameras", "camera video snapshot stream rtsp mjpeg"],
];

export const COMMANDS: CommandSpec[] = [
  { id: "palette", title: "Command palette", group: "General", keys: ["Mod+K"], inFields: true, keywords: "search run" },
  { id: "find", title: "Find in project", group: "General", keys: ["Mod+F"], inFields: true, keywords: "search rooms devices drivers agents events variables" },
  { id: "ask", title: "Ask the agent", group: "General", keys: ["Mod+J"], inFields: true, keywords: "assistant chat question ai" },
  { id: "shortcuts", title: "Keyboard shortcuts", group: "General", keys: ["F1", "Mod+/"], inFields: true, keywords: "keys help" },
  { id: "settings", title: "Open settings", group: "General", keys: ["Mod+,"], inFields: true, keywords: "preferences options" },
  { id: "bug", title: "Report a bug", group: "General", keys: [], keywords: "issue problem diagnostics" },
  { id: "switch", title: "Switch controller", group: "General", keys: [], keywords: "connect director disconnect" },
  { id: "undo", title: "Undo the last change", group: "Project", keys: ["Mod+Z"] },
  { id: "redo", title: "Redo", group: "Project", keys: ["Mod+Shift+Z"], pcKeys: ["Ctrl+Y"] },
  { id: "backup", title: "Back up the project", group: "Project", keys: ["Mod+S"], inFields: true, keywords: "save c4p" },
  { id: "refresh", title: "Refresh the project", group: "Project", keys: ["Mod+R"], inFields: true, keywords: "reload reread" },
  { id: "approvals", title: "Show approvals", group: "Project", keys: ["Mod+Shift+A"], inFields: true, keywords: "changes pending" },
  ...PAGES.map(([v, label, keywords], i): CommandSpec => ({
    id: `page:${v}`, title: `Go to ${label}`, group: "Pages", keys: i < 9 ? [`Mod+${i + 1}`] : [], inFields: true, keywords,
  })),
];

export const COMMAND = new Map(COMMANDS.map((c) => [c.id, c]));

/** The keys a command answers to on this platform. */
export function keysOf(c: CommandSpec, mac: boolean): string[] {
  return mac ? c.keys : [...c.keys, ...(c.pcKeys ?? [])];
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

/** The command a key event is for, if any. */
export function commandFor(e: KeyLike, mac: boolean, list: CommandSpec[] = COMMANDS): CommandSpec | null {
  return list.find((c) => keysOf(c, mac).some((k) => matches(k, e, mac))) ?? null;
}

const MAC_SIGNS: Record<string, string> = { Ctrl: "⌃", Alt: "⌥", Shift: "⇧", Mod: "⌘" };

/** "⇧⌘Z" on a Mac, "Ctrl+Shift+Z" elsewhere. */
export function formatCombo(combo: string, mac: boolean): string {
  const parts = combo.split("+");
  const key = parts.pop()!;
  const shown = key.length === 1 ? key.toUpperCase() : key;
  if (mac) {
    const order = ["Ctrl", "Alt", "Shift", "Mod"];
    return order.filter((m) => parts.includes(m)).map((m) => MAC_SIGNS[m]).join("") + shown;
  }
  return [...parts.map((m) => (m === "Mod" ? "Ctrl" : m)), shown].join("+");
}
