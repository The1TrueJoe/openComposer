/** What can be done to one thing on screen (a tree item, a programming line, a backup, a
 *  connection, a driver): one list, read by its right-click menu, by the keys of the list it
 *  sits in, and by the Keyboard Shortcuts sheet, so a key a menu shows is the key that works
 *  there. The app-wide commands are keymap.ts's; these need a target, so the palette and the
 *  menu bar leave them out. What each one does is the page's: it hands a run per id. Pure: no
 *  React, so node checks import it. */

import { formatCombo, matches, type KeyLike } from "./keymap.ts";
import { changes, destroys, type ActionName } from "./actionInfo.ts";

export type MenuContext = "tree-item" | "programming-line" | "backup" | "connection" | "driver";

/** What the page knows about the target. `has` names what applies to this one ("controllable",
 *  "up"); the commands below say which they need. */
export interface ItemCtx {
  writable: boolean;
  /** Why changes are off, when it isn't just a read-only Director. */
  why?: string;
  kind?: string;
  id?: number | string;
  /** Its name, or a name a title quotes (the peer of a connection, the room a driver goes to). */
  label?: string;
  has?: readonly string[];
}

export interface ItemCommand {
  id: string;
  context: MenuContext;
  title: string | ((c: ItemCtx) => string);
  /** A separator falls between sections. */
  section: string;
  /** Nested under this entry. A submenu with one entry left shows it in place. */
  sub?: string;
  keys?: string[];
  /** Extra keys only off the Mac, or only on it. */
  pcKeys?: string[];
  macKeys?: string[];
  /** The backend action it ends in: while the Director is read-only a change is off. */
  action?: ActionName;
  /** Drawn as taking something away. Its action must be one that destroys (itemCommands.check.ts). */
  danger?: true;
  /** Whether it belongs on this target at all; absent, always. */
  shows?: (c: ItemCtx) => boolean;
  /** Whether it can run on it now; absent, yes. */
  enabled?: (c: ItemCtx) => boolean;
}

const has = (what: string) => (c: ItemCtx) => !!c.has?.includes(what);
const kind = (...ks: string[]) => (c: ItemCtx) => !!c.kind && ks.includes(c.kind);
const not = (f: (c: ItemCtx) => boolean) => (c: ItemCtx) => !f(c);
const REMOVE = { keys: ["Delete", "Backspace"] };

export const ITEM_COMMANDS: ItemCommand[] = [
  // ---- the project tree, and the inspector's head for the same item ----
  { id: "tree:control", context: "tree-item", section: "open", sub: "Open", keys: ["Enter"],
    title: (c) => (c.kind === "room" ? "Room controls…" : "Control…"), shows: has("controllable") },
  { id: "tree:remote", context: "tree-item", section: "open", sub: "Open", title: "Remote…", shows: kind("room") },
  { id: "tree:touch", context: "tree-item", section: "open", sub: "Open", title: "Touch screen…", shows: kind("room") },
  { id: "tree:addAgent", context: "tree-item", section: "add", title: "Add agent…", action: "propose_changes", shows: kind("project") },
  { id: "tree:proposal", context: "tree-item", section: "add", title: "Plan from a proposal…", action: "plan_from_proposal", shows: kind("project") },
  { id: "tree:addRoom", context: "tree-item", section: "add", title: "Add room…", action: "propose_changes", shows: kind("floor") },
  { id: "tree:addDevice", context: "tree-item", section: "add", title: "Add device…", action: "add_driver", shows: kind("room") },
  { id: "tree:rename", context: "tree-item", section: "edit", title: "Rename…", keys: ["F2"], action: "propose_changes", shows: not(kind("project")) },
  { id: "tree:renameMany", context: "tree-item", section: "edit", action: "rename_many", shows: kind("room", "device"),
    title: (c) => (c.kind === "room" ? "Rename its devices…" : "Rename many…") },
  { id: "tree:copySettings", context: "tree-item", section: "edit", title: "Copy settings to…", action: "copy_settings", shows: kind("device") },
  { id: "tree:swap", context: "tree-item", section: "edit", title: "Swap driver…", action: "apply_driver_swap", shows: kind("device") },
  { id: "tree:repoint", context: "tree-item", section: "edit", title: "Re-point programming…", action: "repoint_programming", shows: kind("device", "proxy") },
  { id: "tree:move", context: "tree-item", section: "edit", title: "Move to…", action: "propose_changes", shows: has("movable") },
  { id: "tree:copyName", context: "tree-item", section: "copy", sub: "Copy", title: "Name", shows: not(kind("project")) },
  { id: "tree:copyId", context: "tree-item", section: "copy", sub: "Copy", title: (c) => `Id (#${c.id})` },
  { id: "tree:clear", context: "tree-item", section: "danger", title: "Clear project…", action: "clear_project", danger: true, shows: kind("project") },
  { id: "tree:remove", context: "tree-item", section: "danger", title: "Remove…", ...REMOVE, action: "propose_changes", danger: true,
    shows: not(kind("project", "proxy")) },

  // ---- a line of an event's script ----
  { id: "line:edit", context: "programming-line", section: "line", title: "Change…", keys: ["Enter"], action: "propose_changes", shows: has("edit") },
  { id: "line:join", context: "programming-line", section: "line", title: "Add AND/OR", action: "propose_changes", shows: has("join") },
  { id: "line:else", context: "programming-line", section: "line", title: "Add Else", action: "propose_changes", shows: has("else") },
  { id: "line:run", context: "programming-line", section: "line", title: "Run now…", action: "send_command", shows: has("run") },
  { id: "line:toggle", context: "programming-line", section: "line", action: "propose_changes", shows: has("toggle"),
    title: (c) => (c.has?.includes("enabled") ? "Disable" : "Enable") },
  { id: "line:up", context: "programming-line", section: "move", title: "Move up", keys: ["Alt+ArrowUp"], action: "propose_changes", enabled: has("up") },
  { id: "line:down", context: "programming-line", section: "move", title: "Move down", keys: ["Alt+ArrowDown"], action: "propose_changes", enabled: has("down") },
  { id: "line:copy", context: "programming-line", section: "clip", title: "Copy", keys: ["Mod+C"] },
  { id: "line:paste", context: "programming-line", section: "clip", title: "Paste", keys: ["Mod+V"], action: "propose_changes", enabled: has("paste") },
  { id: "line:remove", context: "programming-line", section: "danger", title: "Remove", ...REMOVE, action: "propose_changes", danger: true },

  // ---- a saved backup ----
  { id: "backup:compare", context: "backup", section: "look", title: "Compare with live" },
  { id: "backup:copyName", context: "backup", section: "look", title: "Copy file name" },
  { id: "backup:move", context: "backup", section: "move", title: "Move to a controller…" },
  { id: "backup:load", context: "backup", section: "danger", title: "Load into Director…", action: "load_backup", danger: true },

  // ---- one end of a connection ----
  { id: "conn:goto", context: "connection", section: "look", title: (c) => `Go to ${c.label ?? "the other end"}` },
  // Off while the connection is still being applied.
  { id: "conn:disconnect", context: "connection", section: "danger", title: "Disconnect", action: "propose_changes", danger: true, enabled: has("settled") },

  // ---- a driver in My drivers ----
  { id: "driver:add", context: "driver", section: "add", title: (c) => (c.label ? `Add to ${c.label}` : "Add to the project…"), keys: ["Enter"],
    action: "add_driver" },
  { id: "driver:copyName", context: "driver", section: "look", title: "Copy file name" },
];

export const ITEM_COMMAND = new Map(ITEM_COMMANDS.map((c) => [c.id, c]));

/** The names the Keyboard Shortcuts sheet gives each place. */
export const CONTEXT_LABEL: Record<MenuContext, string> = {
  "tree-item": "Project tree",
  "programming-line": "Programming lines",
  backup: "Backups",
  connection: "Connections",
  driver: "My drivers",
};

export function itemKeys(c: ItemCommand, mac: boolean): string[] {
  return [...(c.keys ?? []), ...((mac ? c.macKeys : c.pcKeys) ?? [])];
}

export const titleOf = (c: ItemCommand, ctx: ItemCtx): string => (typeof c.title === "string" ? c.title : c.title(ctx));

export interface MenuLine {
  id: string;
  title: string;
  shortcut?: string;
  disabled: boolean;
  danger: boolean;
  /** Why it is off, when that is the Director. */
  why?: string;
}

export type MenuRow = { line: MenuLine } | { divider: true } | { sub: string; lines: MenuLine[] };

const READ_ONLY = "This Director is read-only";

function line(c: ItemCommand, ctx: ItemCtx, mac: boolean): MenuLine {
  const locked = !!c.action && changes(c.action) && !ctx.writable;
  const k = itemKeys(c, mac)[0];
  return {
    id: c.id, title: titleOf(c, ctx), shortcut: k ? formatCombo(k, mac) : undefined,
    disabled: locked || (c.enabled ? !c.enabled(ctx) : false), danger: !!c.danger && !!c.action && destroys(c.action),
    why: locked ? ctx.why ?? READ_ONLY : undefined,
  };
}

/** The menu for one target: the commands that belong on it and that the page can run
 *  (`offered`), in the list's order, a separator between sections and submenus folded. */
export function itemMenu(context: MenuContext, ctx: ItemCtx, mac: boolean, offered: (id: string) => boolean): MenuRow[] {
  const shown = ITEM_COMMANDS.filter((c) => c.context === context && offered(c.id) && (!c.shows || c.shows(ctx)));
  const rows: MenuRow[] = [];
  let section: string | null = null;
  const subs = new Map<string, MenuLine[]>();
  for (const c of shown) {
    if (section !== null && c.section !== section) rows.push({ divider: true });
    section = c.section;
    if (!c.sub) { rows.push({ line: line(c, ctx, mac) }); continue; }
    let lines = subs.get(c.sub);
    if (!lines) { subs.set(c.sub, (lines = [])); rows.push({ sub: c.sub, lines }); }
    lines.push(line(c, ctx, mac));
  }
  // One entry doesn't need a submenu: it takes the submenu's place with its own words.
  return rows.map((r) => ("sub" in r && r.lines.length === 1 ? { line: r.lines[0] } : r));
}

/** The command a key is for on this target, if it belongs there and can run now. */
export function itemCommandFor(context: MenuContext, e: KeyLike, mac: boolean, ctx: ItemCtx, offered: (id: string) => boolean): ItemCommand | null {
  const c = ITEM_COMMANDS.find((x) => x.context === context && offered(x.id) && itemKeys(x, mac).some((k) => matches(k, e, mac)));
  if (!c || (c.shows && !c.shows(ctx))) return null;
  const l = line(c, ctx, mac);
  return l.disabled ? null : c;
}
