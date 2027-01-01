import { ChevronDown, ChevronRight, Search } from "lucide-react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import type { TreeNode } from "../../api";
import { DriverIcon, KindIcon } from "../../components/icons";
import { chain, filterTree, indexTree } from "../../lib/project";
import { cx, toggleIn } from "../../lib/ui";
import { begin } from "../../lib/perf";

type Row = { node: TreeNode; depth: number; open: boolean; hasKids: boolean };

/** Past this many rows only the ones in view are drawn: a big house's tree is thousands. */
const VIRTUAL_FROM = 300;

const controllable = (n: TreeNode) => n.kind === "device" || n.kind === "proxy" || n.kind === "room";

/** Everything down to rooms opens by default; a device's proxies stay folded, because in a
 *  real house they double the length of the tree and are rarely what you're looking for. */
const openByDefault = (n: TreeNode) => n.kind !== "device" && n.kind !== "proxy";

/** Composer's system tree: site → building → floor → room → device → proxy, then agents. */
export function ProjectTree({ root, sel, onSelect, onMenu, onControl, onKey: onItemKey }: {
  root: TreeNode;
  sel: number | null;
  onSelect: (id: number) => void;
  onMenu: (e: React.MouseEvent, n: TreeNode) => void;
  /** Double-click (or Enter) on a device, proxy or room: its control panel. */
  onControl: (id: number) => void;
  /** A key on the selected item, before the tree's own: true when it was taken. `row` is its element,
   *  for a menu opened from the keyboard. */
  onKey?: (e: React.KeyboardEvent, n: TreeNode, row: Element | null) => boolean;
}) {
  const [filter, setFilter] = useState("");
  // Rows whose open state differs from the default; a set of exceptions survives a refetch.
  const [flipped, setFlipped] = useState<Set<number>>(new Set());
  const listRef = useRef<HTMLDivElement>(null);
  const fold = (id: number) => {
    begin("tree-expand");
    setFlipped(toggleIn(flipped, id));
  };

  // Typing stays immediate; the tree catches up with the filter when it can (a big house's
  // tree is thousands of rows to filter and draw).
  const shownFilter = useDeferredValue(filter);
  const { places, agents } = useMemo(() => {
    const visible = filterTree(root, shownFilter) ?? { ...root, children: [] };
    return {
      places: { ...visible, children: visible.children.filter((c) => c.kind !== "agent") },
      agents: visible.children.filter((c) => c.kind === "agent"),
    };
  }, [root, shownFilter]);

  const rows = useMemo(() => {
    const out: Row[] = [];
    const walk = (n: TreeNode, depth: number) => {
      const open = !!shownFilter.trim() || openByDefault(n) !== flipped.has(n.id);
      out.push({ node: n, depth, open, hasKids: n.children.length > 0 });
      if (open) for (const c of n.children) walk(c, depth + 1);
    };
    walk(places, 0);
    for (const a of agents) walk(a, 0);
    return out;
  }, [places, agents, flipped, shownFilter]);

  const virtual = rows.length > VIRTUAL_FROM;
  const v = useVirtualizer({ count: virtual ? rows.length : 0, getScrollElement: () => listRef.current, estimateSize: () => 24, overscan: 12 });
  const showSel = () => {
    if (!virtual) return void listRef.current?.querySelector(".tw-row.sel")?.scrollIntoView({ block: "nearest" });
    const i = rows.findIndex((r) => r.node.id === sel);
    if (i >= 0) v.scrollToIndex(i, { align: "auto" });
  };

  // A selection made from outside (an assistant's ui_show, a device just added) may be inside
  // folded rows, or not in the tree yet until it refetches: open its ancestors once it is
  // there, then bring it into view.
  const reveal = useRef<number | null>(null);
  const scroll = useRef(false);
  useEffect(() => { reveal.current = sel; }, [sel]);
  useEffect(() => {
    const id = reveal.current;
    if (id == null) return;
    const idx = indexTree(root);
    if (!idx.has(id)) return;
    reveal.current = null;
    const next = chain(idx, id).slice(0, -1).reduce((acc, a) => (openByDefault(a) !== acc.has(a.id) ? acc : toggleIn(acc, a.id)), flipped);
    if (next === flipped) {
      showSel();
    } else {
      scroll.current = true;
      setFlipped(next);
    }
    // `flipped` is read, not watched: folding a row by hand must not re-open it.
  }, [sel, root]);
  useEffect(() => {
    if (!scroll.current) return;
    scroll.current = false;
    showSel();
  }, [rows]);

  // The tree's keys, as in any tree: arrows move and fold, Right goes into an open node and
  // Left up to the parent, Home and End go to the ends, Page keys a screenful.
  const onKey = (e: React.KeyboardEvent) => {
    const i = rows.findIndex((r) => r.node.id === sel);
    const r = rows[i];
    const go = (j: number) => {
      const next = rows[Math.max(0, Math.min(rows.length - 1, j))];
      if (next) onSelect(next.node.id);
    };
    const page = Math.max(1, Math.floor((listRef.current?.clientHeight ?? 240) / 24) - 1);
    const moves: Record<string, () => void> = {
      ArrowDown: () => go(i + 1),
      ArrowUp: () => go(i - 1),
      Home: () => go(0),
      End: () => go(rows.length - 1),
      PageDown: () => go(i + page),
      PageUp: () => go(i - page),
    };
    if (r && onItemKey?.(e, r.node, listRef.current?.querySelector('[aria-selected="true"]') ?? null)) return;
    if (moves[e.key]) {
      e.preventDefault();
      moves[e.key]();
    } else if (r && e.key === "Enter" && controllable(r.node)) {
      e.preventDefault();
      onControl(r.node.id);
    } else if (r && e.key === "ArrowRight") {
      e.preventDefault();
      if (r.hasKids && !r.open) fold(r.node.id);
      else if (r.hasKids) go(i + 1);
    } else if (r && e.key === "ArrowLeft") {
      e.preventDefault();
      if (r.hasKids && r.open) fold(r.node.id);
      else {
        // Up to the parent: the nearest row above that sits one level out.
        for (let j = i - 1; j >= 0; j--) if (rows[j].depth < r.depth) { go(j); break; }
      }
    }
  };

  const firstAgent = agents[0]?.id;
  const row = (r: Row) => (
    <>
      {r.node.id === firstAgent && <div className="group">Agents</div>}
      <div className={cx("tw-row", sel === r.node.id && "sel", r.node.kind === "proxy" && "proxy")}
           style={{ paddingLeft: 6 + r.depth * 14 }} role="treeitem" aria-selected={sel === r.node.id}
           aria-expanded={r.hasKids ? r.open : undefined}
           onClick={() => onSelect(r.node.id)} onContextMenu={(e) => { onSelect(r.node.id); onMenu(e, r.node); }}
           onDoubleClick={() => {
             // A room's chevron (or ←/→) folds it; a double-click is its controls, as for a device.
             if (controllable(r.node)) onControl(r.node.id);
             else if (r.hasKids) fold(r.node.id);
           }}>
        <span className={cx("tw-tw", r.hasKids && "hit")}
              onClick={(e) => { e.stopPropagation(); if (r.hasKids) fold(r.node.id); }}>
          {r.hasKids && (r.open ? <ChevronDown size={12} strokeWidth={1.8} /> : <ChevronRight size={12} strokeWidth={1.8} />)}
        </span>
        <span className="tw-ic">
          {r.node.kind === "device" || r.node.kind === "agent"
            ? <DriverIcon driver={r.node.driver} kind={r.node.kind} size={15} />
            : <KindIcon kind={r.node.kind} driver={r.node.driver} proxy={r.node.kind === "proxy" ? r.node.driver?.replace(/\.c4[iz]$/i, "") : null} />}
        </span>
        <span className="tw-label">{r.node.name}</span>
        {r.node.kind === "room" && <span className="tw-meta">{r.node.children.filter((c) => c.kind === "device").length || ""}</span>}
      </div>
    </>
  );

  return (
    <>
      <div className="search-box">
        <Search size={13} strokeWidth={1.8} />
        <input placeholder="Filter rooms, devices, drivers…" value={filter} onChange={(e) => setFilter(e.target.value)} />
      </div>
      <div className="panel-body tw" ref={listRef} tabIndex={0} onKeyDown={onKey} role="tree" aria-label="Project">
        {virtual ? (
          <div style={{ height: v.getTotalSize(), position: "relative" }}>
            {v.getVirtualItems().map((it) => (
              <div key={rows[it.index].node.id} data-index={it.index} ref={v.measureElement}
                   style={{ position: "absolute", top: 0, left: 0, right: 0, transform: `translateY(${it.start}px)` }}>
                {row(rows[it.index])}
              </div>
            ))}
          </div>
        ) : rows.map((r) => <div key={r.node.id}>{row(r)}</div>)}
        {rows.length <= 1 && filter && <p className="empty pad">Nothing matches “{filter}”.</p>}
      </div>
    </>
  );
}
