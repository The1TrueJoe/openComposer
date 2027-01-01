/** The connection flowchart's data and layout, shared by the Connections tab's graph (xyflow)
 *  and the Connections report's diagram (static SVG): which devices and wires to draw, and where
 *  ELK puts them, optionally grouped into rooms (and floors) as compound nodes. Also `layoutSteps`,
 *  the same engine top to bottom for plain boxes and arrows (a script's flowchart). No drawing here. */

import type ElkApi from "elkjs/lib/elk-api.js";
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

// ELK is large (about 440 KB gzipped) and its layout is heavy work: it is fetched only when a
// graph is first laid out, and it runs in a worker, so the page keeps drawing meanwhile.
type Elk = InstanceType<typeof ElkApi>;
let elk: Promise<Elk> | null = null;
// Under node (flow.check.ts) there are no workers: the in-process build, out of the bundle.
const IN_PROCESS = "elkjs/lib/elk.bundled.js";
function getElk(): Promise<Elk> {
  elk ??= typeof window === "undefined"
    ? import(/* @vite-ignore */ IN_PROCESS).then((m: { default: new () => Elk }) => new m.default())
    : Promise.all([import("elkjs/lib/elk-api.js"), import("elkjs/lib/elk-worker.min.js?url")])
      .then(([api, worker]) => new api.default({ workerUrl: worker.default }));
  // A failed fetch (offline, a new build replaced the chunk) is asked for again next time.
  elk.catch(() => { elk = null; });
  return elk;
}
const AREA_PAD = "[top=36,left=18,bottom=18,right=18]";

// The parts of ELK's answer read back here; positions are relative to the parent node.
interface Laid {
  id: string; x?: number; y?: number; width?: number; height?: number; children?: Laid[];
  edges?: { id: string; sections?: { startPoint: { x: number; y: number }; endPoint: { x: number; y: number }; bendPoints?: { x: number; y: number }[] }[] }[];
}

/** Lay the boxes out left to right so sources sit before what they feed. With `places`, each
 *  device goes in its room, and rooms in their floors when there is more than one floor. */
export async function layout(boxes: Box[], wires: Wire[], where?: Map<number, Place>, between = 110): Promise<Placed> {
  const node = (b: Box) => ({
    id: String(b.id),
    width: WIDTH,
    height: height(b),
    // Ports exactly where the box draws its dots, so wires end on them (FIXED_ORDER would let
    // ELK spread them out). A 1-unit port: its outer edge on the box side, centred on the row.
    layoutOptions: { "elk.portConstraints": "FIXED_POS" },
    ports: [
      ...b.inputs.map((p, i) => ({ id: `${b.id}:i:${p.id}`, width: 1, height: 1, x: 0, y: portY(i) - 0.5, layoutOptions: { "elk.port.side": "WEST" } })),
      ...b.outputs.map((p, i) => ({ id: `${b.id}:o:${p.id}`, width: 1, height: 1, x: WIDTH - 1, y: portY(i) - 0.5, layoutOptions: { "elk.port.side": "EAST" } })),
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
  const engine = await getElk();
  const g = (await engine.layout({
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "RIGHT",
      "elk.edgeRouting": "ORTHOGONAL",
      "elk.layered.spacing.nodeNodeBetweenLayers": String(between),
      // Wires keep clear of the room frames they pass.
      "elk.spacing.edgeNode": "20",
      "elk.layered.spacing.edgeNodeBetweenLayers": "20",
      "elk.spacing.nodeNode": "34",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
      // Rooms and floors are laid out with their devices, so wires route between them.
      "elk.hierarchyHandling": "INCLUDE_CHILDREN",
      // Wire routes in the root's coordinates, whichever room they cross; node positions stay
      // relative to their parent (walked into absolute ones below).
      "elk.json.edgeCoords": "ROOT",
      "elk.json.shapeCoords": "PARENT",
      "elk.padding": "[top=12,left=12,bottom=12,right=12]",
    },
    children,
    edges: wires.map((w, i) => ({ id: `e${i}`, sources: [`${w.from}:o:${w.out}`], targets: [`${w.to}:i:${w.inp}`] })),
  } as Parameters<Elk["layout"]>[0])) as Laid;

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
  // Edges are read wherever ELK left them (it may file one under the room both ends are in).
  const edges = new Map<string, NonNullable<Laid["edges"]>[number]>();
  const collect = (n: Laid) => { for (const e of n.edges ?? []) edges.set(e.id, e); n.children?.forEach(collect); };
  collect(g);
  const routes = wires.map((_, i) => {
    const ss = edges.get(`e${i}`)?.sections ?? [];
    return ss.length ? ss.flatMap((s) => [s.startPoint, ...(s.bendPoints ?? []), s.endPoint]) : null;
  });
  return { at, areas, routes, width: g.width ?? 0, height: g.height ?? 0 };
}

// ---- printing -----------------------------------------------------------------------------------

/** What a chart may fill on a printed page, pt: the smaller of Letter and A4 inside the margins,
 *  less the chart's title and legend. */
const PAGE = { landscape: { w: 720, h: 440 }, portrait: { w: 525, h: 620 } };
/** The smallest type in a chart (port names), in chart units. */
const SMALL_TEXT = 10.5;
/** Chart units to pt that keep the smallest type at 7 pt. */
export const MIN_SCALE = 7 / SMALL_TEXT;
const MAX_SCALE = 1;
/** The title of the page with the whole house on it. */
export const WHOLE = "Whole house";

/** One printed page of a chart: its part of the boxes and wires, laid out, and the scale it
 *  prints at (pt per chart unit). */
export interface Sheet {
  title: string | null; boxes: Box[]; wires: Wire[]; placed: Placed; landscape: boolean; scale: number;
  /** On a room's page: the room's own devices, which need no room line (the others have one). */
  home?: Set<number>;
}

/** Only the wires touching `ids`, and the boxes at their ends with just those wires' ports. */
function slice(boxes: Box[], wires: Wire[], ids: Set<number>) {
  const ws = wires.filter((w) => ids.has(w.from) || ids.has(w.to));
  const used = new Set(ws.flatMap((w) => [`${w.from}:o:${w.out}`, `${w.to}:i:${w.inp}`]));
  const ends = new Set(ws.flatMap((w) => [w.from, w.to]));
  const bs = boxes.filter((b) => ends.has(b.id)).map((b) => ({
    ...b,
    inputs: b.inputs.filter((p) => used.has(`${b.id}:i:${p.id}`)),
    outputs: b.outputs.filter((p) => used.has(`${b.id}:o:${p.id}`)),
  }));
  return { boxes: bs, wires: ws };
}

/** Split a chart into pages that print with no type under 7 pt: the whole house if it fits,
 *  else an overview of the whole house (smaller type) followed by a page per floor, or per room
 *  where a floor doesn't fit. Pages group by room only (the page says the floor) and show the
 *  devices elsewhere that their devices are wired to. A room too big for a page also prints
 *  smaller. */
export async function paginate(boxes: Box[], wires: Wire[], where?: Map<number, Place>): Promise<Sheet[]> {
  const floorIds = new Set(boxes.map((b) => where?.get(b.id)?.floor?.id ?? null));
  const many = floorIds.size > 1;
  // Rooms only; a room on another floor than the page's says which.
  const rooms = (home: number | null | undefined) => where && new Map([...where].map(([id, p]): [number, Place] => [id, {
    floor: null,
    room: p.room && { id: p.room.id, name: many && p.floor && p.floor.id !== home ? `${p.room.name} (${p.floor.name})` : p.room.name },
  }]));
  const sheet = async (title: string | null, part: { boxes: Box[]; wires: Wire[] }, home?: number | null, own?: Set<number>): Promise<Sheet> => {
    let boxes = part.boxes;
    let group = rooms(home);
    if (own) {
      // A room's page has no frames, which would cost a column each: boxes from elsewhere say
      // their room instead.
      boxes = boxes.map((b) => ({ ...b, room: group?.get(b.id)?.room?.name ?? b.room }));
      group = undefined;
    }
    const placed = await layout(boxes, part.wires, group, 80);
    const landscape = placed.width > placed.height;
    const page = landscape ? PAGE.landscape : PAGE.portrait;
    const scale = Math.min(page.w / Math.max(1, placed.width), page.h / Math.max(1, placed.height), MAX_SCALE);
    return { title, boxes, wires: part.wires, placed, landscape, scale, home: own };
  };
  const all = await sheet(where ? WHOLE : null, { boxes, wires });
  if (!where || all.scale >= MIN_SCALE) return [all];
  // Too big to read on one page: the whole house first anyway, as an overview on a landscape
  // page (its type may be small), then the parts at full size.
  const overview: Sheet = {
    ...all, landscape: true,
    scale: Math.min(PAGE.landscape.w / Math.max(1, all.placed.width), PAGE.landscape.h / Math.max(1, all.placed.height), MAX_SCALE),
  };

  // Floors and their rooms in project order, holding the chart's devices.
  const shown = new Set(boxes.map((b) => b.id));
  const floors = new Map<number | null, { name: string; rooms: Map<number | null, { name: string; ids: Set<number> }> }>();
  const add = (id: number, p: Place | undefined) => {
    const fid = p?.floor?.id ?? null, rid = p?.room?.id ?? null;
    let f = floors.get(fid);
    if (!f) { f = { name: p?.floor?.name ?? "Other devices", rooms: new Map() }; floors.set(fid, f); }
    let r = f.rooms.get(rid);
    if (!r) { r = { name: p?.room?.name ?? "No room", ids: new Set() }; f.rooms.set(rid, r); }
    r.ids.add(id);
  };
  for (const [id, p] of where) if (shown.has(id)) add(id, p);
  for (const b of boxes) if (!where.has(b.id)) add(b.id, undefined);

  const out: Sheet[] = [overview];
  for (const [fid, f] of floors) {
    if (many) {
      const s = await sheet(f.name, slice(boxes, wires, new Set([...f.rooms.values()].flatMap((r) => [...r.ids]))), fid);
      if (s.scale >= MIN_SCALE) { out.push(s); continue; }
    }
    for (const r of f.rooms.values()) {
      out.push(await sheet(many ? `${r.name} (${f.name})` : r.name, slice(boxes, wires, r.ids), fid, r.ids));
    }
  }
  return out;
}

// ---- plain steps --------------------------------------------------------------------------------

export interface StepNode { id: string; width: number; height: number }
export interface StepPlaced {
  at: Map<string, { x: number; y: number }>;
  /** Each arrow's route (same order as the arrows), when ELK gave one. */
  routes: ({ x: number; y: number }[] | null)[];
  width: number;
  height: number;
}

/** Boxes and arrows top to bottom, arrows routed at right angles round the boxes: for a flowchart
 *  that has no ports (lib/scriptFlow.ts). Arrows back up (a loop) are routed like any other. */
export async function layoutSteps(nodes: StepNode[], arrows: { from: string; to: string }[]): Promise<StepPlaced> {
  const engine = await getElk();
  const g = (await engine.layout({
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "DOWN",
      "elk.edgeRouting": "ORTHOGONAL",
      "elk.layered.spacing.nodeNodeBetweenLayers": "36",
      "elk.spacing.nodeNode": "40",
      "elk.spacing.edgeNode": "16",
      "elk.layered.spacing.edgeNodeBetweenLayers": "16",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      // Keep the script's own order across a layer (yes to the left of no), not ELK's.
      "elk.layered.considerModelOrder.strategy": "NODES_AND_EDGES",
      "elk.padding": "[top=12,left=12,bottom=12,right=12]",
    },
    children: nodes.map((n) => ({ id: n.id, width: n.width, height: n.height })),
    edges: arrows.map((a, i) => ({ id: `e${i}`, sources: [a.from], targets: [a.to] })),
  } as Parameters<Elk["layout"]>[0])) as Laid;
  const at = new Map<string, { x: number; y: number }>();
  for (const c of g.children ?? []) at.set(c.id, { x: c.x ?? 0, y: c.y ?? 0 });
  const edges = new Map((g.edges ?? []).map((e) => [e.id, e]));
  const routes = arrows.map((_, i) => {
    const ss = edges.get(`e${i}`)?.sections ?? [];
    return ss.length ? ss.flatMap((s) => [s.startPoint, ...(s.bendPoints ?? []), s.endPoint]) : null;
  });
  return { at, routes, width: g.width ?? 0, height: g.height ?? 0 };
}
