// What a right-click in a text field (or on picked text) is about, for components/FieldMenu.
// Plain DOM, no React: App's first listener uses it before the menu's code has loaded.

const TEXT = new Set(["text", "search", "url", "tel", "email", "password", "number", ""]);
export type Field = HTMLInputElement | HTMLTextAreaElement | HTMLElement;

/** The text field the event is in, if any. */
export function fieldOf(t: EventTarget | null): Field | null {
  const el = t instanceof Element ? t.closest<HTMLElement>("input, textarea, [contenteditable]") : null;
  if (!el) return null;
  if (el instanceof HTMLInputElement && !TEXT.has(el.type)) return null;
  if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) && !el.isContentEditable) return null;
  return el;
}

/** The text picked in the field, or on the page. */
export function picked(f: Field | null): string {
  if (f instanceof HTMLInputElement || f instanceof HTMLTextAreaElement) {
    // A password's text stays in its field, as in any app.
    if (f instanceof HTMLInputElement && f.type === "password") return "";
    return f.value.slice(f.selectionStart ?? 0, f.selectionEnd ?? 0);
  }
  return window.getSelection()?.toString() ?? "";
}

export interface FieldClick { x: number; y: number; field: Field | null; text: string }

/** The menu's target for a right-click, or null when it isn't one for this menu. */
export function fieldClick(e: MouseEvent): FieldClick | null {
  const field = fieldOf(e.target);
  const text = picked(field);
  return field || text ? { x: e.clientX, y: e.clientY, field, text } : null;
}
