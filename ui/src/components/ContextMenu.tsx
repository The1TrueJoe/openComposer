import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ChevronRight } from "lucide-react";

export type MenuItem = {
  label?: string;
  icon?: React.ReactNode;
  onSelect?: () => void;
  danger?: boolean;
  disabled?: boolean;
  /** The key that does the same, as the menu writes it ("F2", "⌥↑"). */
  shortcut?: string;
  /** Why it is off, shown on hover. */
  title?: string;
  /** A submenu: it opens to the side. */
  items?: MenuItem[];
  /** A separator: give it no label. */
  divider?: boolean;
};

const EDGE = 6;

/** A right-click menu, positioned where the click happened and kept on screen. Keys as in any
 *  menu: the first item has focus, arrows and Home/End move, a letter goes to the next item
 *  starting with it, Enter or Space picks, Right opens a submenu and Left closes it, Esc or Tab
 *  closes, and focus goes back where it was. */
export function ContextMenu({ x, y, items, onClose }: { x: number; y: number; items: MenuItem[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const back = document.activeElement as HTMLElement | null;
    return () => back?.focus?.({ preventScroll: true });
  }, []);

  useEffect(() => {
    // Close on a click *outside*: closing on any mousedown would unmount the item before its
    // own click lands, and every entry would silently do nothing. Submenus are inside `ref`.
    const outside = (e: MouseEvent) => { if (!ref.current?.contains(e.target as Node)) onClose(); };
    // Keys in the menu are its own (below); this is for when focus has gone elsewhere.
    const key = (e: KeyboardEvent) => (e.key === "Escape" || e.key === "Tab") && !ref.current?.contains(document.activeElement) && onClose();
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("keydown", key);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("keydown", key);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);

  // In the body: a transformed pane would be what `position: fixed` measures from. Its keys stop
  // here, or they would reach the list it opened from (Enter would act on the row too) and the
  // app's shortcuts.
  return createPortal(
    <div ref={ref} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape" || e.key === "Tab") { e.preventDefault(); onClose(); } }}>
      <List x={x} y={y} items={items} onClose={onClose} />
    </div>,
    document.body,
  );
}

function List({ x, y, items, onClose, from, onBack, focus = true }: {
  x: number; y: number; items: MenuItem[]; onClose: () => void;
  /** Focus its first item: opened from the keyboard or a click, not by the pointer passing over. */
  focus?: boolean;
  /** A submenu: the menu it opened from, to sit beside it. */
  from?: DOMRect;
  /** A submenu: close it and go back to its item. */
  onBack?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  const [open, setOpen] = useState<number | null>(null);
  const [subFocus, setSubFocus] = useState(true);
  const [openRect, setOpenRect] = useState<DOMRect | null>(null);
  const btns = useRef<(HTMLButtonElement | null)[]>([]);

  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    const w = window.innerWidth, h = window.innerHeight;
    // A submenu that would run off the right goes to the left of its menu instead.
    const nx = from && x + r.width > w - EDGE ? Math.max(EDGE, from.left - r.width + 2) : Math.max(EDGE, Math.min(x, w - r.width - EDGE));
    setPos({ x: nx, y: Math.max(EDGE, Math.min(y, h - r.height - EDGE)) });
  }, [x, y, from]);

  useEffect(() => {
    if (focus) ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
  }, [focus]);

  const enabled = () => [...(ref.current?.querySelectorAll<HTMLButtonElement>(":scope > button:not(:disabled)") ?? [])];
  const openSub = (i: number, withFocus = true) => {
    const b = btns.current[i];
    if (!b) return;
    setSubFocus(withFocus);
    setOpenRect(b.getBoundingClientRect());
    setOpen(i);
  };
  const pick = (it: MenuItem, i: number) => {
    if (it.items) return openSub(i);
    it.onSelect?.();
    onClose();
  };

  const onKey = (e: React.KeyboardEvent) => {
    // Keys for an open submenu are its own.
    if (!ref.current?.contains(document.activeElement) || (document.activeElement as HTMLElement).parentElement !== ref.current) return;
    const all = enabled();
    if (!all.length) return;
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
    const i = btns.current.indexOf(all[at]);
    const it = items[i];
    if (to != null) {
      e.preventDefault();
      all[(to + all.length) % all.length].focus();
    } else if (e.key === "ArrowRight" && it?.items) {
      e.preventDefault();
      openSub(i);
    } else if ((e.key === "ArrowLeft" || e.key === "Escape") && onBack) {
      e.preventDefault();
      e.stopPropagation();
      onBack();
    } else if ((e.key === "Enter" || e.key === " ") && it) {
      e.preventDefault();
      pick(it, i);
    } else if (e.key.length === 1 && /\S/.test(e.key) && !e.metaKey && !e.ctrlKey && !e.altKey) {
      // Type-ahead: the next item whose words start with the letter.
      const k = e.key.toLowerCase();
      const next = [...all.slice(at + 1), ...all.slice(0, at + 1)].find((b) => b.textContent?.trim().toLowerCase().startsWith(k));
      next?.focus();
    }
  };

  return (
    <>
      <div ref={ref} className={cx2("ctx", from && "ctx-sub")} style={{ left: pos.x, top: pos.y }} role="menu" onKeyDown={onKey}>
        {items.map((it, i) => it.divider ? <div className="ctx-div" key={i} role="separator" /> : (
          <button key={i} ref={(el) => { btns.current[i] = el; }} role="menuitem" disabled={it.disabled} tabIndex={-1}
                  className={cx2(it.danger && "danger", open === i && "hot")} title={it.title}
                  aria-haspopup={it.items ? "menu" : undefined} aria-expanded={it.items ? open === i : undefined}
                  aria-keyshortcuts={it.shortcut}
                  onPointerEnter={(e) => {
                    e.currentTarget.focus({ preventScroll: true });
                    if (it.items) { if (open !== i) openSub(i, false); } else if (open !== null) setOpen(null);
                  }}
                  onClick={() => pick(it, i)}>
            <span className="ctx-ic">{it.icon}</span>
            <span className="ctx-label">{it.label}</span>
            {it.shortcut && <span className="ctx-key">{it.shortcut}</span>}
            {it.items && <ChevronRight className="ctx-more" size={13} strokeWidth={1.8} />}
          </button>
        ))}
      </div>
      {open !== null && openRect && items[open]?.items && (
        <List key={`${open}:${subFocus}`} x={openRect.right - 2} y={openRect.top - 5} from={ref.current?.getBoundingClientRect()} items={items[open].items!} onClose={onClose} focus={subFocus}
              onBack={() => { const i = open; setOpen(null); btns.current[i]?.focus({ preventScroll: true }); }} />
      )}
    </>
  );
}

const cx2 = (...c: (string | false | undefined | null)[]) => c.filter(Boolean).join(" ");

export function useContextMenu<T>() {
  const [open, setOpen] = useState<{ x: number; y: number; target: T } | null>(null);
  const show = (e: React.MouseEvent, target: T) => {
    e.preventDefault();
    e.stopPropagation();
    setOpen({ x: e.clientX, y: e.clientY, target });
  };
  /** From the keyboard (Shift+F10, the menu key): under the element it is for. */
  const showAt = (el: Element, target: T) => {
    const r = el.getBoundingClientRect();
    setOpen({ x: r.left + 24, y: r.bottom - 2, target });
  };
  return { open, show, showAt, close: () => setOpen(null) };
}

/** Shift+F10 or the keyboard's menu key: the keys that open a right-click menu without a mouse. */
export const opensMenu = (e: React.KeyboardEvent | KeyboardEvent) => e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey);
