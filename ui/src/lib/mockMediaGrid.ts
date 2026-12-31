/** The media grid for the browser build: each room's sources from the same walk the room's own
 *  source list uses (lib/control.ts `roomSources`), in the shape media_grid answers. */

import type { ConnectionRow, ItemDetail, MediaCell, MediaGrid, MediaGridMenu, MediaGridRoom, MediaGridSource, MediaMenu, TreeNode } from "../api/types.ts";
import { roomSources } from "./control.ts";
import type { MProject } from "./fixtures.ts";

export interface MediaGridCtx {
  project: MProject;
  rows: ConnectionRow[];
  tree: TreeNode | null;
  detail: (id: number) => ItemDetail;
  roomOf: (id: number) => { id: number; name: string } | undefined;
  floorOf: (id: number) => string;
  /** Whether a room hides a source from a menu. */
  hidden: (room: number, menu: MediaMenu, source: number) => boolean;
}

const listOf = (names: string[]) => (names.length <= 1 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`);

export function mockMediaGrid(c: MediaGridCtx): MediaGrid {
  const rooms = [...c.project.items.values()].filter((i) => i.kind === "room").sort((a, b) => a.name.localeCompare(b.name));
  const reach = new Map(rooms.map((r) => [r.id, roomSources(c.detail(r.id), c.rows, c.tree)]));
  const owner = (id: number) => (c.project.items.get(id)?.kind === "proxy" ? c.project.items.get(id)!.parent ?? id : id);
  const outputs = (id: number) => c.project.bindings.some((b) => owner(b.provider_device) === owner(id) && !b.classes.every((k) => /_SELECTION|_VOLUME/.test(k)));
  const menu = (m: MediaMenu): MediaGridMenu => {
    const found = new Map<number, string>();
    for (const r of reach.values()) for (const s of r[m]) found.set(s.id, s.name);
    // A player in the Den with nothing plugged in: the column every handover wants to see.
    const loose = [...c.project.items.values()].filter((i) => i.kind === "proxy" && /^(dvd|media_player)/.test(i.driver ?? "") && !found.has(i.id) && !outputs(i.id));
    for (const l of loose) found.set(l.id, l.name);
    const sources: MediaGridSource[] = [...found.keys()].map((id) => ({
      id, name: found.get(id)!, room: c.roomOf(id)?.name ?? null, driver: c.project.items.get(owner(id))?.driver ?? null,
      connected: outputs(id), rooms: [...reach.values()].filter((r) => r[m].some((s) => s.id === id)).length,
    })).sort((a, b) => (a.room ?? "").localeCompare(b.room ?? "") || a.name.localeCompare(b.name));
    const counts = { plays: 0, hidden: 0, gaps: 0 };
    const out: MediaGridRoom[] = rooms.map((r) => {
      const got = reach.get(r.id)!;
      const ends = got.endpoints[m];
      const endNames = ends.map((e) => e.name);
      const cells: MediaCell[] = sources.map((s) => {
        const hit = got[m].find((x) => x.id === s.id);
        const here = c.roomOf(s.id)?.id === r.id;
        let cell: MediaCell;
        if (!ends.length) {
          cell = { source: s.id, status: here ? "no_path" : "none", reason: `${r.name} has no ${m === "watch" ? "video" : "audio"} end-point: connect the room's ${m === "watch" ? "Video End-Point to its display" : "Audio End-Point to its receiver or amplifier"}.` };
        } else if (hit) {
          const path = [s.name, ...hit.via, ...endNames].join(" › ");
          cell = c.hidden(r.id, m, s.id)
            ? { source: s.id, status: "hidden", reason: `Has a path (${path}), but ${r.name} hides it from its ${m === "watch" ? "Watch" : "Listen"} menu.` }
            : { source: s.id, status: "plays", reason: `Plays here: ${path}.` };
        } else {
          const elsewhere = rooms.filter((x) => reach.get(x.id)![m].some((y) => y.id === s.id)).map((x) => x.name);
          const reason = !s.connected
            ? `${s.name}'s ${m === "watch" ? "video" : "audio"} outputs aren't connected to anything.`
            : `No path to ${listOf(endNames)}.${elsewhere.length ? ` It plays in ${listOf(elsewhere)}.` : ""}`;
          cell = { source: s.id, status: here ? "no_path" : "none", reason };
        }
        if (cell.status === "plays") counts.plays++;
        else if (cell.status === "hidden") counts.hidden++;
        else if (cell.status === "no_path") counts.gaps++;
        return cell;
      });
      const playing = cells.some((x) => x.status === "plays");
      return {
        id: r.id, name: r.name, floor: c.floorOf(r.id), hidden: false,
        endpoints: ends.map((e) => ({ id: e.id, name: e.name })),
        note: !ends.length ? `No ${m === "watch" ? "video" : "audio"} end-point` : !playing ? `Nothing reaches ${listOf(endNames)}` : null,
        cells,
      };
    });
    return { sources, rooms: out, counts };
  };
  return { project: c.project.name, from: "project and controller", watch: menu("watch"), listen: menu("listen") };
}
