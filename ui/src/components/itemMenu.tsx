/** lib/itemCommands' commands as right-click menus and keys for one target. The page says what
 *  each id does (`runs`); an id it leaves out isn't offered there. */

import {
  ArrowDown, ArrowUp, Clipboard, ClipboardPaste, Copy, Eye, FileText, FolderInput, Gamepad2, GitBranch, GitCompareArrows, GitMerge,
  LocateFixed, MoveRight, Pencil, Play, Plus, Power, Repeat2, Smartphone, Tablet, TextCursorInput, Trash2, Unlink, Upload,
} from "lucide-react";
import type { ReactNode } from "react";
import { itemCommandFor, itemMenu, type ItemCtx, type MenuContext } from "../lib/itemCommands";
import { isMac } from "../lib/ui";
import type { MenuItem } from "./ContextMenu";

export type Runs = Partial<Record<string, () => void>>;

const i = (C: typeof Plus) => <C size={14} strokeWidth={1.8} />;
const ICONS: Record<string, ReactNode> = {
  "tree:control": i(Gamepad2), "tree:remote": i(Smartphone), "tree:touch": i(Tablet),
  "tree:addAgent": i(Plus), "tree:proposal": i(FileText), "tree:addRoom": i(Plus), "tree:addDevice": i(Plus),
  "tree:rename": i(Pencil), "tree:renameMany": i(TextCursorInput), "tree:copySettings": i(Copy), "tree:swap": i(Repeat2),
  "tree:repoint": i(GitBranch), "tree:move": i(FolderInput), "tree:clear": i(Trash2), "tree:remove": i(Trash2),
  "line:edit": i(Pencil), "line:join": i(GitMerge), "line:else": i(Plus), "line:run": i(Play), "line:toggle": i(Power),
  "line:up": i(ArrowUp), "line:down": i(ArrowDown), "line:copy": i(Clipboard), "line:paste": i(ClipboardPaste), "line:remove": i(Trash2),
  "backup:compare": i(GitCompareArrows), "backup:copyName": i(Copy), "backup:move": i(MoveRight), "backup:load": i(Upload),
  "conn:goto": i(LocateFixed), "conn:disconnect": i(Unlink),
  "driver:add": i(Plus), "driver:copyName": i(Copy),
};
const SUB_ICONS: Record<string, ReactNode> = { Open: i(Eye), Copy: i(Copy) };

/** The menu for one target. `icons` stand in for the defaults (a page's own drawings). */
export function itemMenuItems(context: MenuContext, ctx: ItemCtx, runs: Runs, icons?: Record<string, ReactNode>): MenuItem[] {
  const offered = (id: string) => !!runs[id];
  const item = (l: { id: string; title: string; shortcut?: string; disabled: boolean; danger: boolean; why?: string }): MenuItem => ({
    label: l.title, icon: icons?.[l.id] ?? ICONS[l.id], shortcut: l.shortcut, disabled: l.disabled, danger: l.danger, title: l.why, onSelect: runs[l.id],
  });
  return itemMenu(context, ctx, isMac, offered).map((r): MenuItem =>
    "divider" in r ? { divider: true } : "sub" in r ? { label: r.sub, icon: SUB_ICONS[r.sub], items: r.lines.map(item) } : item(r.line));
}

/** A key on a list's target: runs its command and says so, or leaves the key alone. */
export function runItemKey(context: MenuContext, e: React.KeyboardEvent, ctx: ItemCtx, runs: Runs): boolean {
  const c = itemCommandFor(context, e, isMac, ctx, (id) => !!runs[id]);
  if (!c) return false;
  e.preventDefault();
  runs[c.id]?.();
  return true;
}
