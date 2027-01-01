/** The right-click menu of a text field, or of text picked anywhere: Cut, Copy, Paste and Select
 *  all, the Edit commands of lib/keymap with their keys. The webview's own menu is off
 *  (main.tsx), so without this a right-click in a field would do nothing. Menus a page draws
 *  itself (a tree item, a line) stop the event before it gets here. */

import { ClipboardPaste, Copy, Scissors, TextCursorInput } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { COMMAND, shortcutOf, type CommandId } from "../lib/keymap";
import { copy, isMac, NO_PASTE, pasteHere } from "../lib/ui";
import { ContextMenu, type MenuItem } from "./ContextMenu";

const TEXT = new Set(["text", "search", "url", "tel", "email", "password", "number", ""]);
type Field = HTMLInputElement | HTMLTextAreaElement | HTMLElement;

function fieldOf(t: EventTarget | null): Field | null {
  const el = t instanceof Element ? t.closest<HTMLElement>("input, textarea, [contenteditable]") : null;
  if (!el) return null;
  if (el instanceof HTMLInputElement && !TEXT.has(el.type)) return null;
  if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) && !el.isContentEditable) return null;
  return el;
}

function picked(f: Field | null): string {
  if (f instanceof HTMLInputElement || f instanceof HTMLTextAreaElement) {
    // A password's text stays in its field, as in any app.
    if (f instanceof HTMLInputElement && f.type === "password") return "";
    return f.value.slice(f.selectionStart ?? 0, f.selectionEnd ?? 0);
  }
  return window.getSelection()?.toString() ?? "";
}

export function FieldMenu() {
  const [at, setAt] = useState<{ x: number; y: number; field: Field | null; text: string } | null>(null);
  useEffect(() => {
    const on = (e: MouseEvent) => {
      const field = fieldOf(e.target);
      const text = picked(field);
      if (!field && !text) return;
      e.preventDefault();
      setAt({ x: e.clientX, y: e.clientY, field, text });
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
