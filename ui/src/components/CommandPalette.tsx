import * as Dialog from "@radix-ui/react-dialog";
import { Command } from "cmdk";
import { Search } from "lucide-react";
import { useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { begin } from "../lib/perf";
import { api, errText, type ProgrammingEvent, type TreeNode, type VariableRow } from "../api";
import { scoreEntry } from "../lib/fuzzy";
import type { Shell } from "../lib/shell";
import { plural } from "../lib/ui";
import { Spinner } from "./controls";

/** One thing the palette can find or do. `key` is unique and stable across launches: it's
 *  what "recent" remembers. */
export interface PaletteEntry {
  key: string;
  group: Group;
  title: string;
  sub?: string;
  /** The shortcut, as shown ("⌘K"). */
  shortcut?: string;
  /** More words to match on. */
  words?: string;
  run: () => void;
}

export type Group = "Recent" | "Actions" | "Pages" | "Places" | "Settings" | "Rooms" | "Devices" | "Agents" | "Drivers" | "Programming" | "Variables" | "Ask";
const ORDER: Group[] = ["Recent", "Actions", "Pages", "Places", "Settings", "Rooms", "Devices", "Agents", "Drivers", "Programming", "Variables"];
/** Every tab of every page: shown once something is typed, so the empty palette stays short. */
const ON_QUERY: Group[] = ["Places", "Settings"];
const PROJECT: Group[] = ["Rooms", "Devices", "Agents", "Drivers", "Programming", "Variables"];
/** Per group, with a query: past that the person types more, rather than scrolls. */
const PER_GROUP = 40;

// ---- recent ------------------------------------------------------------------------------

const RECENT_KEY = "oc.palette.recent";
const RECENT_MAX = 12;

function readRecent(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

/** Put a pick first in "recent", for the palette and the agent bar's `>` commands. */
export function remember(key: string) {
  const next = [key, ...readRecent().filter((k) => k !== key)].slice(0, RECENT_MAX);
  try { localStorage.setItem(RECENT_KEY, JSON.stringify(next)); } catch { /* private mode: no memory, still works */ }
}

// ---- the project's index -------------------------------------------------------------------

const PLACES = new Set(["site", "building", "floor", "room"]);

/** Everything findable in the open project, read when the palette first needs it and again only
 *  after the project changed. Entries jump through `nav`, read at the time of the jump. */
function useProjectIndex(on: boolean, shell: Shell | null) {
  const nav = useRef(shell);
  nav.current = shell;
  const key = on && shell?.director && shell.connected ? `${shell.director.id}:${shell.rev}` : null;
  // `waiting`: the Director hasn't read the project yet; its project-changed event bumps `rev`.
  const [state, setState] = useState<{ key: string | null; entries: PaletteEntry[]; waiting?: boolean; error?: string }>({ key: null, entries: [] });

  useEffect(() => {
    if (!key || state.key === key) return;
    let gone = false;
    const dir = key.slice(0, key.lastIndexOf(":"));
    void Promise.allSettled([api.tree(), api.programming(), api.variables()]).then(([t, p, v]) => {
      if (gone) return;
      if (t.status === "rejected") { setState({ key, entries: [], error: errText(t.reason) }); return; }
      const tree = t.value.tree;
      if (!tree) { setState({ key, entries: [], waiting: true }); return; }
      const events = p.status === "fulfilled" ? p.value.events : [];
      const vars = v.status === "fulfilled" ? v.value.variables : [];
      setState({ key, entries: indexOf(dir, tree, events, vars, () => nav.current) });
    });
    return () => { gone = true; };
  }, [key, state.key]);

  // Loading is "asked for and not answered yet", so a palette closed mid-read never sticks on it.
  const here = !!key && state.key === key;
  return {
    entries: here ? state.entries : [],
    loading: !!key && (!here || !!state.waiting),
    error: here ? state.error : undefined,
  };
}

function indexOf(dir: string, tree: TreeNode | null, events: ProgrammingEvent[], vars: VariableRow[], nav: () => Shell | null): PaletteEntry[] {
  const out: PaletteEntry[] = [];
  const ids = new Set<number>();
  const drivers = new Map<string, number>();
  const show = (id: number) => { const s = nav(); if (s) { s.select(id); s.go("design"); } };

  const walk = (n: TreeNode, path: string[]) => {
    for (const c of n.children) {
      ids.add(c.id);
      if (c.proxy != null) ids.add(c.proxy);
      const sub = path.join(" › ") || undefined;
      const item = { key: `item:${dir}:${c.id}`, title: c.name, sub, words: c.driver ?? undefined, run: () => show(c.id) };
      if (PLACES.has(c.kind)) out.push({ ...item, group: "Rooms", sub: sub ? `${c.kind} in ${sub}` : c.kind });
      else if (c.kind === "agent") out.push({ ...item, group: "Agents" });
      else if (c.kind !== "project") {
        out.push({ ...item, group: "Devices" });
        if (c.driver) drivers.set(c.driver, (drivers.get(c.driver) ?? 0) + 1);
      }
      walk(c, c.kind === "project" ? path : [...path, c.name]);
    }
  };
  if (tree) walk(tree, []);

  for (const [file, n] of [...drivers].sort((a, b) => a[0].localeCompare(b[0]))) {
    out.push({ key: `driver:${dir}:${file}`, group: "Drivers", title: file, sub: `used by ${plural(n, "device")}`, run: () => nav()?.go("drivers", "mine") });
  }
  for (const e of events) {
    out.push({
      key: `event:${dir}:${e.device.id}:${e.event}`, group: "Programming",
      title: `${e.device.name}: ${e.event_name ?? `event ${e.event}`}`, sub: plural(e.lines.length, "line"),
      run: () => nav()?.program({ device: e.device.id, event: e.event }),
    });
  }
  for (const v of vars) {
    out.push({
      key: `var:${dir}:${v.device}:${v.id}`, group: "Variables", title: v.name, sub: `${v.owner} · ${v.type_name}`, words: v.owner,
      run: () => {
        const s = nav();
        if (!s) return;
        // Project variables have no item in the tree; Programming lists them.
        if (!ids.has(v.device)) return s.go("programming");
        s.select(v.device);
        s.setInspectorTab("variables");
        s.go("design");
      },
    });
  }
  return out;
}

// ---- the palette -------------------------------------------------------------------------

export type PaletteMode = "all" | "project";

/** Ctrl+K / Cmd+K: find anything in the project, go to any page, run a command. Filtering is
 *  ours (`lib/fuzzy`), so recent picks can come first and results stay grouped by kind; cmdk
 *  keeps the list keyboard-driven. */
export function CommandPalette({ open, mode, onOpenChange, actions, shell, project, onAsk, onAskClosed }: {
  open: boolean;
  mode: PaletteMode;
  onOpenChange: (o: boolean) => void;
  /** Pages and commands that can run now. */
  actions: PaletteEntry[];
  shell: Shell | null;
  /** A project is open (past the connect screen), so there is something to find. */
  project: boolean;
  /** Hand what was typed to the agent bar: the last row, whatever else matched. */
  onAsk?: (text: string) => void;
  /** Called instead of giving focus back to where it was, after a question was handed on. */
  onAskClosed?: () => void;
}) {
  const asked = useRef(false);
  const [query, setQuery] = useState("");
  const [value, setValue] = useState("");
  const [recent, setRecent] = useState<string[]>([]);
  const index = useProjectIndex(open && project, shell);

  useEffect(() => {
    if (!open) return;
    begin("palette");
    setQuery("");
    setRecent(readRecent());
  }, [open, mode]);

  // Typing stays quick in a big house: the list catches up with the box between keystrokes.
  const shownQuery = useDeferredValue(query);
  const groups = useMemo(() => {
    const pool = mode === "project" ? index.entries : [...actions, ...index.entries];
    const rank = new Map(recent.map((k, i) => [k, i]));
    const q = shownQuery.trim();
    const by = new Map<Group, { e: PaletteEntry; s: number }[]>();
    const add = (g: Group, e: PaletteEntry, s: number) => { if (!by.has(g)) by.set(g, []); by.get(g)!.push({ e, s }); };
    for (const e of pool) {
      const r = rank.get(e.key);
      if (!q) {
        // Nothing typed: recent picks, then every command and page. Project items wait for a query.
        if (r != null) add("Recent", e, -r);
        else if (!PROJECT.includes(e.group) && !ON_QUERY.includes(e.group)) add(e.group, e, 0);
        continue;
      }
      const s = scoreEntry(q, e.title, [e.sub, e.words].filter(Boolean).join(" "));
      if (s <= 0) continue;
      add(r != null ? "Recent" : e.group, e, r != null ? s + 1 - r * 0.02 : s);
    }
    const out = ORDER.filter((g) => by.has(g)).map((g) => {
      const rows = by.get(g)!;
      if (q || g === "Recent") rows.sort((a, b) => b.s - a.s);
      return { group: g, rows: (q ? rows.slice(0, PER_GROUP) : rows).map((r) => r.e), more: Math.max(0, rows.length - PER_GROUP) };
    });
    // A question rather than a name: the last row passes it on, so typing here is never a dead end.
    if (q && onAsk) {
      out.push({ group: "Ask", more: 0, rows: [{ key: "ask:", group: "Ask", title: `Ask the agent: ${q}`, run: () => onAsk(q) }] });
    }
    return out;
  }, [actions, index.entries, recent, shownQuery, mode, onAsk]);

  // The best match is the one Enter picks, as the list changes under the typing.
  // Why the project's rows may be missing, so an empty list never reads as "nothing matches".
  const note = index.loading ? "Reading the project…"
    : index.error ? `Couldn't read the project: ${index.error}`
    : project && !shell?.connected ? "Connect to the controller to search its project." : null;

  const first = groups[0]?.rows[0]?.key ?? "";
  useEffect(() => setValue(first), [first]);

  const pick = (e: PaletteEntry) => {
    asked.current = e.key.startsWith("ask:");
    if (!asked.current) remember(e.key);
    onOpenChange(false);
    e.run();
  };

  const counts = useMemo(() => {
    const c = new Map<Group, number>();
    for (const e of index.entries) c.set(e.group, (c.get(e.group) ?? 0) + 1);
    return c;
  }, [index.entries]);
  const placeholder = mode === "project" ? "Find a room, device, driver, agent, event or variable" : project
    ? "Search the project, pages and commands" : "Search pages and commands";

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay palette-overlay" />
        <Dialog.Content className="dlg palette" aria-describedby={undefined}
          onCloseAutoFocus={(e) => { if (asked.current) { asked.current = false; e.preventDefault(); onAskClosed?.(); } }}>
          <Dialog.Title className="sr-only">{mode === "project" ? "Find in project" : "Command palette"}</Dialog.Title>
          <Command label={mode === "project" ? "Find in project" : "Command palette"} shouldFilter={false} loop value={value} onValueChange={setValue}>
            <div className="palette-input">
              <Search size={15} strokeWidth={1.8} />
              <Command.Input value={query} onValueChange={setQuery} placeholder={placeholder} />
              {index.loading && <Spinner />}
            </div>
            <Command.List className="palette-list">
              {!groups.length ? (
                <Command.Empty className="palette-empty">
                  {note ?? (query.trim() ? `Nothing matches “${query.trim()}”.` : "Type to search.")}
                </Command.Empty>
              ) : note && query.trim() ? <div className="palette-empty palette-note">{note}</div> : null}
              {groups.map(({ group, rows, more }) => (
                <Command.Group key={group} heading={group} className="palette-group">
                  {rows.map((e) => (
                    <Command.Item key={e.key} value={e.key} onSelect={() => pick(e)} className={e.group === "Ask" ? "palette-item palette-ask" : "palette-item"}>
                      <span className="palette-title">{e.title}</span>
                      {e.sub && <span className="palette-sub">{e.sub}</span>}
                      {e.shortcut && <kbd className="kbd">{e.shortcut}</kbd>}
                    </Command.Item>
                  ))}
                  {more > 0 && <div className="palette-more">{more} more; type more to narrow it down</div>}
                </Command.Group>
              ))}
            </Command.List>
            <div className="palette-foot">
              <span><kbd className="kbd">↑</kbd><kbd className="kbd">↓</kbd> move</span>
              <span><kbd className="kbd">↵</kbd> open</span>
              <span><kbd className="kbd">Esc</kbd> close</span>
              <span className="grow" />
              {project && !query.trim() && index.entries.length > 0 && (
                <span>{PROJECT.filter((g) => counts.get(g)).map((g) => `${counts.get(g)} ${g === "Programming" ? "events" : g.toLowerCase()}`).join(", ")}</span>
              )}
            </div>
          </Command>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
