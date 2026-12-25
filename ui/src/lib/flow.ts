/** The connection flowchart's data and layout, shared by the Connections tab's graph (xyflow)
 *  and the Connections report's diagram (static SVG): which devices and wires to draw, and where
 *  ELK puts them, optionally grouped into rooms (and floors) as compound nodes. No drawing here. */

import ELK from "elkjs/lib/elk.bundled.js";
import type { ConnectionRow, TreeNode } from "../api/types.ts";
import { classRank, kindOf, type ConnKind } from "./connections.ts";

export const HEAD = 46;
export const ROW = 24;
export const WIDTH = 236;
/** What a flowchart shows unless asked for more. */
export const SHOWN: ConnKind[] = ["video", "audio", "control"];

export type Port = { id: number; name: string; cls: string };
// A type, not an interface: xyflow wants node data assignable to Record<string, unknown>.
export type Box = { id: number; name: string; room: string | null; inputs: Port[]; outputs: Port[]; focus: boolean };
export interface Wire { from: number; out: number; to: number; inp: number; cls: string }

/** Fold proxies and other sub-items into the device that owns them, as the project tree does. */
export function owners(tree: TreeNode | null): Map<number, number> {
  const up = new Map<number, number>();
  const walk = (n: TreeNode, device: number | null) => {
    const here = device ?? (n.kind === "device" ? n.id : null);
    if (here != null) up.set(n.id, here);
    if (n.proxy != null && here != null) up.set(n.proxy, here);
    n.children.forEach((c) => walk(c, here));
  };
  if (tree) walk(tree, null);
  return up;
}

/** Where each device sits: its room and floor, for grouping a whole-house chart. */
export interface Place { room: { id: number; name: string } | null; floor: { id: number; name: string } | null }

export function places(tree: TreeNode | null): Map<number, Place> {
  const out = new Map<number, Place>();
  const walk = (n: TreeNode, at: Place) => {
    const here: Place = n.kind === "floor" ? { floor: { id: n.id, name: n.name }, room: null }
      : n.kind === "room" ? { ...at, room: { id: n.id, name: n.name } } : at;
    if (n.kind === "device") out.set(n.id, here);
    n.children.forEach((c) => walk(c, here));
  };
  if (tree) walk(tree, { room: null, floor: null });
  return out;
}

/** The devices and wires to draw: connections of the shown kinds that are joined to something. */
export function build(rows: ConnectionRow[], up: Map<number, number>, focus: number[], whole: boolean, kinds: ConnKind[]) {
  const dev = (id: number) => up.get(id) ?? id;
  const names = new Map<number, { name: string; room: string | null }>();
  const wires = new Map<string, Wire>();
  for (const r of rows) {
    const d = dev(r.device.id);
    // A device's own row names it; a proxy's row only until the device's turns up.
    if (!names.has(d) || d === r.device.id) names.set(d, { name: r.device.name, room: r.device.room });
    if (!kinds.includes(kindOf(r.connection))) continue;
    for (const p of r.connection.connected_to) {
      const other = dev(p.device.id);
      if (other === d) continue;
      if (!names.has(other)) names.set(other, { name: p.device.name, room: null });
      const cls = [...p.classes, ...r.connection.classes].sort((a, b) => classRank([a]) - classRank([b]))[0] ?? "";
      const w = r.connection.role === "output"
        ? { from: d, out: r.connection.id, to: other, inp: p.binding, cls }
        : { from: other, out: p.binding, to: d, inp: r.connection.id, cls };
      wires.set(`${w.from}:${w.out}>${w.to}:${w.inp}`, w);
    }
  }
  // Port names come from whichever side lists them.
  const portName = new Map<string, string>();
  for (const r of rows) portName.set(`${dev(r.device.id)}:${r.connection.id}`, r.connection.name);

  let keep: Set<number>;
  if (whole) {
    keep = new Set([...wires.values()].flatMap((w) => [w.from, w.to]));
  } else {
    // Everything reachable from the selected device through the shown wires, either direction.
    keep = new Set(focus.map(dev));
    for (let grew = true; grew;) {
      grew = false;
      for (const w of wires.values()) {
        if (keep.has(w.from) !== keep.has(w.to)) { keep.add(w.from); keep.add(w.to); grew = true; }
      }
    }
  }
  const list = [...wires.values()].filter((w) => keep.has(w.from) && keep.has(w.to));
  const boxes = new Map<number, Box>();
  const box = (id: number) => {
    let b = boxes.get(id);
    if (!b) {
      const n = names.get(id);
      b = { id, name: n?.name ?? `#${id}`, room: n?.room ?? null, inputs: [], outputs: [], focus: focus.map(dev).includes(id) };
      boxes.set(id, b);
    }
    return b;
  };
  for (const id of keep) box(id);
  for (const w of list) {
    const o = box(w.from), i = box(w.to);
    if (!o.outputs.some((p) => p.id === w.out)) o.outputs.push({ id: w.out, name: portName.get(`${w.from}:${w.out}`) ?? `${w.out}`, cls: w.cls });
    if (!i.inputs.some((p) => p.id === w.inp)) i.inputs.push({ id: w.inp, name: portName.get(`${w.to}:${w.inp}`) ?? `${w.inp}`, cls: w.cls });
  }
  for (const b of boxes.values()) {
    const order = (a: Port, c: Port) => classRank([a.cls]) - classRank([c.cls]) || a.id - c.id;
    b.inputs.sort(order);
    b.outputs.sort(order);
  }
  return { boxes: [...boxes.values()], wires: list };
}

export const height = (b: Box) => HEAD + Math.max(1, b.inputs.length, b.outputs.length) * ROW + 8;
/** Where a port's wire meets its box, from the box's top. */
export const portY = (i: number) => HEAD + i * ROW + ROW / 2;

/** A room or floor drawn around its devices. */
export interface Area { id: string; label: string; kind: "floor" | "room"; x: number; y: number; width: number; height: number }
export interface Placed {
  at: Map<number, { x: number; y: number }>;
  areas: Area[];
  /** Each wire's route (same order as the wires), when ELK gave one. */
  routes: ({ x: number; y: number }[] | null)[];
  width: number;
  height: number;
}

const elk = new ELK();
const AREA_PAD = "[top=34,left=14,bottom=14,right=14]";

// The parts of ELK's answer read back here; positions are relative to the parent node.
interface Laid {
  id: string; x?: number; y?: number; width?: number; height?: number; children?: Laid[];
  edges?: { id: string; sections?: { startPoint: { x: number; y: number }; endPoint: { x: number; y: number }; bendPoints?: { x: number; y: number }[] }[] }[];
}

/** Lay the boxes out left to right so sources sit before what they feed. With `places`, each
 *  device goes in its room, and rooms in their floors when there is more than one floor. */
export async function layout(boxes: Box[], wires: Wire[], where?: Map<number, Place>): Promise<Placed> {
  const node = (b: Box) => ({
    id: String(b.id),
    width: WIDTH,
    height: height(b),
    layoutOptions: { "elk.portConstraints": "FIXED_ORDER" },
    ports: [
      ...b.inputs.map((p, i) => ({ id: `${b.id}:i:${p.id}`, width: 1, height: 1, x: 0, y: portY(i), layoutOptions: { "elk.port.side": "WEST" } })),
      ...b.outputs.map((p, i) => ({ id: `${b.id}:o:${p.id}`, width: 1, height: 1, x: WIDTH, y: portY(i), layoutOptions: { "elk.port.side": "EAST" } })),
    ],
  });
  type ElkIn = { id: string; layoutOptions?: Record<string, string>; children?: ElkIn[]; width?: number; height?: number };
  const labels = new Map<string, { label: string; kind: "floor" | "room" }>();
  let children: ElkIn[] = boxes.map(node);
  if (where) {
    const floors = new Set([...where.values()].map((p) => p.floor?.id).filter((f) => f != null));
    const byFloor = floors.size > 1;
    const rooms = new Map<string, ElkIn>();
    const floorNodes = new Map<string, ElkIn>();
    const top: ElkIn[] = [];
    const area = (id: string, label: string, kind: "floor" | "room") => {
      labels.set(id, { label, kind });
      return { id, layoutOptions: { "elk.padding": AREA_PAD }, children: [] as ElkIn[] };
    };
    for (const b of boxes) {
      const p = where.get(b.id);
      if (!p?.room) { top.push(node(b)); continue; }
      const rid = `room:${p.room.id}`;
      let room = rooms.get(rid);
      if (!room) {
        room = area(rid, p.room.name, "room");
        rooms.set(rid, room);
        if (byFloor && p.floor) {
          const fid = `floor:${p.floor.id}`;
          let floor = floorNodes.get(fid);
          if (!floor) { floor = area(fid, p.floor.name, "floor"); floorNodes.set(fid, floor); top.push(floor); }
          floor.children!.push(room);
        } else {
          top.push(room);
        }
      }
      room.children!.push(node(b));
    }
    children = top;
  }
  const g = (await elk.layout({
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "RIGHT",
      "elk.edgeRouting": "ORTHOGONAL",
      "elk.layered.spacing.nodeNodeBetweenLayers": "110",
      "elk.spacing.nodeNode": "34",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
      // Rooms and floors are laid out with their devices, so wires route between them.
      "elk.hierarchyHandling": "INCLUDE_CHILDREN",
      // Wire routes in the root's coordinates, whichever room they cross.
      "elk.json.edgeCoords": "ROOT",
      "elk.padding": "[top=12,left=12,bottom=12,right=12]",
    },
    children,
    edges: wires.map((w, i) => ({ id: `e${i}`, sources: [`${w.from}:o:${w.out}`], targets: [`${w.to}:i:${w.inp}`] })),
  } as Parameters<typeof elk.layout>[0])) as Laid;

  const at = new Map<number, { x: number; y: number }>();
  const areas: Area[] = [];
  const walk = (n: Laid, ox: number, oy: number) => {
    for (const c of n.children ?? []) {
      const x = ox + (c.x ?? 0), y = oy + (c.y ?? 0);
      const l = labels.get(c.id);
      if (l) areas.push({ id: c.id, ...l, x, y, width: c.width ?? 0, height: c.height ?? 0 });
      else at.set(Number(c.id), { x, y });
      walk(c, x, y);
    }
  };
  walk(g, 0, 0);
  const routes = wires.map((_, i) => {
    const s = g.edges?.find((e) => e.id === `e${i}`)?.sections?.[0];
    return s ? [s.startPoint, ...(s.bendPoints ?? []), s.endPoint] : null;
  });
  return { at, areas, routes, width: g.width ?? 0, height: g.height ?? 0 };
}
