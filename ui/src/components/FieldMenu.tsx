/** The right-click menu of a text field, or of text picked anywhere: Cut, Copy, Paste and Select
 *  all, the Edit commands of lib/keymap with their keys. The webview's own menu is off
 *  (main.tsx), so without this a right-click in a field would do nothing. Menus a page draws
 *  itself (a tree item, a line) stop the event before it gets here. */

import { ClipboardPaste, Copy, Scissors, TextCursorInput } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { COMMAND, shortcutOf, type CommandId } from "../lib/keymap";
import { copy, isMac, NO_PASTE, pasteHere } from "../lib/ui";
import { fieldClick, type FieldClick } from "../lib/field";
import { ContextMenu, type MenuItem } from "./ContextMenu";

/** `first`: the right-click that loaded this code (App listens until then). */
export function FieldMenu({ first }: { first: FieldClick }) {
  const [at, setAt] = useState<FieldClick | null>(first);
  useEffect(() => {
    const on = (e: MouseEvent) => {
      const c = fieldClick(e);
      if (!c) return;
      e.preventDefault();
      setAt(c);
    };
    document.addEventListener("contextmenu", on);
    return () => document.removeEventListener("contextmenu", on);
  }, []);
  if (!at) return null;

  const f = at.field;
  const editable = !!f && !(f as HTMLInputElement).readOnly && !(f as HTMLInputElement).disabled;
  const item = (id: CommandId, icon: React.ReactNode, enabled: boolean, run: () => void): MenuItem => ({
    label: COMMAND.get(id)!.title, icon, shortcut: shortcutOf(id, isMac), disabled: !enabled,
    // Back in the field first: the menu had the focus, and the field keeps its selection.
    onSelect: () => { f?.focus({ preventScroll: true }); run(); },
  });
  const items: MenuItem[] = [
    ...(f ? [item("cut", <Scissors size={14} strokeWidth={1.8} />, editable && !!at.text, () => { void copy(at.text); document.execCommand("delete"); })] : []),
    item("copy", <Copy size={14} strokeWidth={1.8} />, !!at.text, () => void copy(at.text)),
    ...(f ? [
      item("paste", <ClipboardPaste size={14} strokeWidth={1.8} />, editable, () => void pasteHere().catch(() => toast.message(NO_PASTE))),
      { divider: true },
      item("selectAll", <TextCursorInput size={14} strokeWidth={1.8} />, true, () => {
        if (f instanceof HTMLInputElement || f instanceof HTMLTextAreaElement) f.select();
        else document.execCommand("selectAll");
      }),
    ] : []),
  ];
  return <ContextMenu x={at.x} y={at.y} items={items} onClose={() => setAt(null)} />;
}
