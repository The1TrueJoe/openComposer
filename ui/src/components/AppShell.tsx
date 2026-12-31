/** The window's frame around the pages: the rail of pages on the left, the top row (the
 *  application menus where the system doesn't draw them, back and forward, the controller
 *  switcher, search, undo, redo and refresh), and the application menus themselves. What each
 *  command does is App.tsx's; the menus and their keys come from `lib/keymap`. */

import type { LucideIcon } from "lucide-react";
import {
  Archive, ArrowLeft, ArrowRight, Boxes, Cctv, ChevronsLeft, ChevronsRight, FileText, History, House, MessagesSquare,
  Network, Puzzle, Redo2, RefreshCw, Search, Server, Settings, Undo2, Workflow,
} from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { MENUS, acceleratorOf, menuLabel, shortcutOf, type CommandId, type MenuEntry, type NativeRole } from "../lib/keymap";
import { VIEWS, type View } from "../lib/nav";
import { cx, isMac } from "../lib/ui";
import { Tip } from "./Dialogs";

// ---- the rail -------------------------------------------------------------------------------

const ICONS: Record<View, LucideIcon> = {
  home: House, design: Boxes, programming: Workflow, drivers: Puzzle, system: Server, network: Network,
  cameras: Cctv, backups: Archive, agent: MessagesSquare, reports: FileText, history: History, settings: Settings,
};

const RAIL_KEY = "oc.rail.compact";

/** Icons only, or icons with their names: remembered across launches. */
export function useRailCompact(): [boolean, () => void] {
  const [compact, setCompact] = useState(() => { try { return localStorage.getItem(RAIL_KEY) === "1"; } catch { return false; } });
  const toggle = useCallback(() => setCompact((c) => {
    try { localStorage.setItem(RAIL_KEY, c ? "0" : "1"); } catch { /* not remembered */ }
    return !c;
  }), []);
  return [compact, toggle];
}

/** The pages, top to bottom, the less used ones after a divider and Settings at the foot. */
export function Rail({ view, onGo, compact, onToggle, badges, onHover }: {
  view: View;
  onGo: (v: View) => void;
  compact: boolean;
  onToggle: () => void;
  /** A count beside a page's icon: what waits there. */
  badges?: Partial<Record<View, number>>;
  /** The pointer or focus is on a page's button: a page can start loading before the click. */
  onHover?: (v: View) => void;
}) {
  const item = (v: (typeof VIEWS)[number]) => {
    const Icon = ICONS[v.id];
    const n = badges?.[v.id];
    const keys = shortcutOf(`page:${v.id}`, isMac);
    const button = (
      <button key={v.id} data-view={v.id} className={cx("side-nav-item", view === v.id && "on")} aria-current={view === v.id ? "page" : undefined}
              aria-label={v.label} onClick={() => onGo(v.id)} onPointerEnter={() => onHover?.(v.id)} onFocus={() => onHover?.(v.id)}>
        <span className="side-nav-icon"><Icon size={18} strokeWidth={1.7} />{!!n && <span className="side-nav-badge">{n > 99 ? "99+" : n}</span>}</span>
        {!compact && <span className="side-nav-label">{v.label}</span>}
      </button>
    );
    return compact ? <Tip key={v.id} text={keys ? `${v.label} (${keys})` : v.label} side="right">{button}</Tip> : button;
  };
  const upper = VIEWS.filter((v) => !v.lower && v.id !== "settings");
  const lower = VIEWS.filter((v) => v.lower);
  return (
    <nav className={cx("side-nav", compact && "compact")} aria-label="Pages">
      {upper.map(item)}
      <div className="side-nav-div" role="separator" />
      {lower.map(item)}
      <span className="grow" />
      {item(VIEWS.find((v) => v.id === "settings")!)}
      <Tip text={compact ? "Show page names" : "Icons only"} side="right">
        <button className="side-nav-fold" aria-label={compact ? "Show page names" : "Icons only"} onClick={onToggle}>
          {compact ? <ChevronsRight size={15} strokeWidth={1.8} /> : <ChevronsLeft size={15} strokeWidth={1.8} />}
        </button>
      </Tip>
    </nav>
  );
}

// ---- the menus ------------------------------------------------------------------------------

/** What a command can do right now, as App.tsx says. */
export interface CommandState { run: () => void; enabled: boolean; hidden?: boolean }

export interface DirectorEntry { id: string; name: string; active: boolean }

/** One menu item, ready to draw here or to hand to the native menu bar. */
export type ResolvedItem =
  | { kind: "command"; id: string; label: string; shortcut?: string; accel?: string; enabled: boolean; checked?: boolean }
  | { kind: "native"; role: NativeRole }
  | { kind: "separator" };

export interface ResolvedMenu { id: string; title: string; items: ResolvedItem[] }

/** Separators only between items: none first, last or twice. */
function tidy(items: ResolvedItem[]): ResolvedItem[] {
  const out: ResolvedItem[] = [];
  for (const it of items) {
    if (it.kind === "separator" && (!out.length || out[out.length - 1].kind === "separator")) continue;
    out.push(it);
  }
  while (out.length && out[out.length - 1].kind === "separator") out.pop();
  return out;
}

/** The menus with each item's words, keys and whether it can run, for the native menu bar
 *  (`native`: the Mac's own items stay the system's) or for the window. */
export function resolveMenus(state: Record<CommandId, CommandState>, directors: DirectorEntry[], native: boolean): ResolvedMenu[] {
  const command = (id: CommandId): ResolvedItem => ({
    kind: "command", id, label: menuLabel(id), shortcut: shortcutOf(id, isMac),
    accel: acceleratorOf(id, isMac), enabled: state[id]?.enabled ?? false,
  });
  const entry = (e: MenuEntry): ResolvedItem[] => {
    if (e === "-") return [{ kind: "separator" }];
    if (typeof e === "string") return [command(e)];
    if ("list" in e) return directors.map((d) => ({ kind: "command", id: `director:${d.id}`, label: d.name, enabled: true, checked: d.active }));
    if (native) return [{ kind: "native", role: e.native }];
    return e.command ? [command(e.command)] : [];
  };
  return MENUS.filter((m) => native || !m.macOnly).map((m) => ({
    id: m.id, title: m.title,
    // On the Mac, Settings lives in the app menu, not File.
    items: tidy(m.items.filter((e) => !(native && m.id === "file" && e === "settings")).flatMap(entry)),
  })).filter((m) => m.items.length);
}

/** The application menus drawn in the window (Windows, Linux and the browser). Clicking keeps
 *  the focus where it was, so Edit › Paste lands in the text field that had it. */
export function MenuBar({ menus, onRun }: { menus: ResolvedMenu[]; onRun: (id: string) => void }) {
  const [open, setOpen] = useState<number | null>(null);
  const [hot, setHot] = useState(-1);
  const bar = useRef<HTMLDivElement>(null);
  const items = open != null ? menus[open].items : [];
  const runnable = (i: number) => items[i]?.kind === "command" && (items[i] as { enabled: boolean }).enabled;

  const close = useCallback(() => { setOpen(null); setHot(-1); }, []);
  useEffect(() => {
    if (open == null) return;
    const outside = (e: MouseEvent) => { if (!bar.current?.contains(e.target as Node)) close(); };
    const key = (e: KeyboardEvent) => {
      const step = (from: number, d: number) => {
        for (let i = 1; i <= items.length; i++) {
          const j = (from + d * i + items.length) % items.length;
          if (runnable(j)) return j;
        }
        return from;
      };
      if (e.key === "Escape") close();
      else if (e.key === "ArrowDown") setHot((h) => step(h, 1));
      else if (e.key === "ArrowUp") setHot((h) => step(h < 0 ? 0 : h, -1));
      else if (e.key === "ArrowRight") { setOpen((o) => ((o ?? 0) + 1) % menus.length); setHot(-1); }
      else if (e.key === "ArrowLeft") { setOpen((o) => ((o ?? 0) - 1 + menus.length) % menus.length); setHot(-1); }
      else if (e.key === "Enter" && runnable(hot)) { const it = items[hot] as { id: string }; close(); onRun(it.id); }
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", close);
    };
  }); // re-bound each render: it reads the open menu's items

  // F10 opens the first menu, as on Windows and Linux desktops.
  useEffect(() => {
    const f10 = (e: KeyboardEvent) => { if (e.key === "F10" && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); setOpen((o) => (o == null ? 0 : null)); setHot(-1); } };
    window.addEventListener("keydown", f10);
    return () => window.removeEventListener("keydown", f10);
  }, []);

  return (
    <div ref={bar} className="menubar" role="menubar" aria-label="Application menu">
      {menus.map((m, i) => (
        <div key={m.id} className="menubar-slot">
          <button role="menuitem" aria-haspopup="menu" aria-expanded={open === i} className={cx("menubar-title", open === i && "on")}
                  onMouseDown={(e) => { e.preventDefault(); setOpen(open === i ? null : i); setHot(-1); }}
                  onMouseEnter={() => { if (open != null && open !== i) { setOpen(i); setHot(-1); } }}>
            {m.title}
          </button>
          {open === i && (
            <div className="ctx menubar-menu" role="menu" aria-label={m.title}>
              {m.items.map((it, j) => it.kind === "separator" ? <div key={j} className="ctx-div" role="separator" /> : it.kind === "command" ? (
                <button key={j} role={it.checked != null ? "menuitemcheckbox" : "menuitem"} aria-checked={it.checked} disabled={!it.enabled}
                        className={cx(hot === j && "hot")} onMouseEnter={() => setHot(j)}
                        onMouseDown={(e) => e.preventDefault()} onClick={() => { close(); onRun(it.id); }}>
                  <span className="ctx-ic">{it.checked ? "✓" : ""}</span>
                  <span className="ctx-label">{it.label}</span>
                  {it.shortcut && <span className="ctx-key">{it.shortcut}</span>}
                </button>
              ) : null)}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

// ---- the top row ----------------------------------------------------------------------------

export function TopBar({ menus, onRun, state, brand, switcher, right }: {
  /** The menus to draw here, or null where the system's menu bar holds them. */
  menus: ResolvedMenu[] | null;
  onRun: (id: CommandId | string) => void;
  state: Record<CommandId, CommandState>;
  /** The app's mark, at the far left. */
  brand: React.ReactNode;
  /** The project and controller, in the middle. */
  switcher: React.ReactNode;
  /** Bug report and approvals, at the far right. */
  right: React.ReactNode;
}) {
  const btn = (id: CommandId, label: string, Icon: LucideIcon) => {
    const k = shortcutOf(id, isMac);
    return (
      <Tip text={k ? `${label} (${k})` : label}>
        <span><button className="icon-btn top-btn" aria-label={label} disabled={!state[id]?.enabled || state[id]?.hidden} onClick={() => onRun(id)}>
          <Icon size={15} strokeWidth={1.8} />
        </button></span>
      </Tip>
    );
  };
  // The middle stays in the middle of the window, whatever the sides hold.
  const left = useRef<HTMLDivElement>(null);
  const rightRef = useRef<HTMLDivElement>(null);
  const [side, setSide] = useState(0);
  useLayoutEffect(() => {
    const measure = () => setSide(Math.max(left.current?.offsetWidth ?? 0, rightRef.current?.offsetWidth ?? 0));
    measure();
    const ro = new ResizeObserver(measure);
    if (left.current) ro.observe(left.current);
    if (rightRef.current) ro.observe(rightRef.current);
    return () => ro.disconnect();
  }, []);
  return (
    <header className="topbar">
      <div ref={left} className="topbar-side" style={{ minWidth: side }}>
        {brand}
        {menus && <MenuBar menus={menus} onRun={onRun} />}
        <span className="topbar-group">
          {btn("back", "Back", ArrowLeft)}
          {btn("forward", "Forward", ArrowRight)}
        </span>
      </div>
      <div className="topbar-mid">{switcher}</div>
      <div ref={rightRef} className="topbar-side end" style={{ minWidth: side }}>
        <span className="topbar-group">
          {btn("undo", "Undo the last change", Undo2)}
          {btn("redo", "Redo", Redo2)}
          {btn("refresh", "Refresh the project", RefreshCw)}
        </span>
        <button className="top-search" onClick={() => onRun("palette")} aria-label="Search and commands">
          <Search size={13} strokeWidth={1.8} /><span>Search</span><kbd className="kbd">{shortcutOf("palette", isMac)}</kbd>
        </button>
        {right}
      </div>
    </header>
  );
}
