/** The media grid as shown: filtered to the rooms and sources asked for, and as text or CSV to
 *  copy. The grid itself is the backend's (crates/opencomposer-core/src/media_grid.rs); the
 *  text and CSV here read like its MCP answers, but follow the filters on screen. */

import type { MediaCell, MediaGridMenu, MediaGridRoom, MediaGridSource, MediaMenu } from "../api/types.ts";

export interface GridFilter { room: string; source: string; gapsOnly: boolean }

export interface GridView {
  sources: MediaGridSource[];
  rooms: { room: MediaGridRoom; cells: MediaCell[] }[];
}

export const isGap = (c: MediaCell) => c.status === "no_path" || c.status === "controller_missing";

/** What a cell says in one word (CSV) or none. */
export function mark(c: MediaCell | undefined): string {
  switch (c?.status) {
    case "plays": return c.silent ? "plays, no sound" : "plays";
    case "hidden": return "hidden";
    case "no_path":
    case "controller_missing": return "gap";
    default: return "";
  }
}

const has = (hay: (string | null | undefined)[], needle: string) => {
  const n = needle.trim().toLowerCase();
  return !n || hay.some((h) => h?.toLowerCase().includes(n));
};

/** The rooms and sources that match. Gaps only keeps rooms with a gap or a note and sources
 *  with a gap or nothing connected. Cells stay lined up with `sources`. */
export function view(m: MediaGridMenu, f: GridFilter): GridView {
  const byId = new Map(m.sources.map((s, i) => [s.id, i]));
  const cellsOf = (r: MediaGridRoom) => {
    const out: MediaCell[] = new Array(m.sources.length);
    for (const c of r.cells) {
      const i = byId.get(c.source);
      if (i != null) out[i] = c;
    }
    return out;
  };
  let rooms = m.rooms.filter((r) => has([r.name, r.floor], f.room)).map((room) => ({ room, cells: cellsOf(room) }));
  let keep = m.sources.map((s) => has([s.name, s.room], f.source));
  if (f.gapsOnly) {
    keep = keep.map((k, i) => k && (!m.sources[i].connected || rooms.some((r) => r.cells[i] && isGap(r.cells[i]))));
    rooms = rooms.filter((r) => r.room.note || r.cells.some((c, i) => keep[i] && c && isGap(c)));
  }
  return {
    sources: m.sources.filter((_, i) => keep[i]),
    rooms: rooms.map((r) => ({ room: r.room, cells: r.cells.filter((_, i) => keep[i]) })),
  };
}

const csvField = (s: string) => (/[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);

/** A row per room, a column per source. */
export function toCsv(v: GridView): string {
  const head = ["Room", "Floor", "End-points", ...v.sources.map((s) => s.name)];
  const rows = v.rooms.map((r) => [r.room.name, r.room.floor, r.room.endpoints.map((e) => e.name).join("; "), ...r.cells.map((c) => mark(c))]);
  return [head, ...rows].map((row) => row.map(csvField).join(",")).join("\n") + "\n";
}

const LABEL: Record<MediaMenu, string> = { watch: "Watch", listen: "Listen" };
const KIND: Record<MediaMenu, string> = { watch: "video", listen: "audio" };

/** Per room: what it plays, hides and can't play, then sources connected to nothing. */
export function toText(v: GridView, menu: MediaMenu, project: string): string {
  const lines = [`${LABEL[menu]} in ${project}`, ""];
  for (const { room, cells } of v.rooms) {
    const head = room.floor ? `${room.name} (${room.floor})` : room.name;
    if (!room.endpoints.length) {
      lines.push(`${head}: no ${KIND[menu]} end-point`);
      continue;
    }
    lines.push(`${head}: on ${room.endpoints.map((e) => e.name).join(", ")}`);
    const named = (want: (c: MediaCell) => boolean) => cells.flatMap((c, i) => (c && want(c) ? [[v.sources[i], c] as const] : []));
    const plays = named((c) => c.status === "plays").map(([s, c]) => (c.silent ? `${s.name} (no sound)` : s.name));
    lines.push(`  plays: ${plays.length ? plays.join(", ") : "nothing"}`);
    const hidden = named((c) => c.status === "hidden").map(([s]) => s.name);
    if (hidden.length) lines.push(`  hidden: ${hidden.join(", ")}`);
    for (const [s, c] of named(isGap)) lines.push(`  gap: ${s.name}: ${c.reason}`);
  }
  const loose = v.sources.filter((s) => !s.connected).map((s) => s.name);
  if (loose.length) lines.push("", `${LABEL[menu]} outputs connected to nothing: ${loose.join(", ")}`);
  return lines.join("\n") + "\n";
}
