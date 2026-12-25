// Run by `npm test` under node: every wire ELK routes starts and ends on the dot its box draws
// for the port (components/FlowSvg.tsx), in every page `paginate` makes and in the grouped
// layout the Connections graph uses. The house is the fixture backend's (mock.ts), as wired there.
import assert from "node:assert/strict";
import { WIDTH, WHOLE, layout, paginate, portY, type Box, type Place, type Placed, type Wire } from "./flow.ts";

const port = (id: number, name: string, cls: string) => ({ id, name, cls });
const box = (id: number, name: string, inputs: Box["inputs"], outputs: Box["outputs"]): Box => ({ id, name, room: null, inputs, outputs, focus: false });

const boxes: Box[] = [
  box(10, "EA-5 Controller", [], [port(1, "IR 1", "IR_OUT"), port(3, "IR 3", "IR_OUT"), port(50, "Serial 1", "RS_232")]),
  box(11, "Theater Receiver", [], [port(2000, "HDMI OUT 1", "HDMI")]),
  box(12, "Theater Projector", [port(2000, "HDMI 1", "HDMI"), port(50, "RS-232", "RS_232")], []),
  box(13, "Theater Matrix", [port(1000, "HDMI IN 1 (Cable)", "HDMI")], []),
  box(20, "Living Apple TV", [], [port(2000, "HDMI OUT", "HDMI")]),
  box(21, "Living Receiver", [port(1000, "HDMI IN 1", "HDMI"), port(1, "IR", "IR_OUT")], [port(2000, "HDMI OUT", "HDMI")]),
  box(22, "Living TV", [port(1000, "HDMI 1", "HDMI")], []),
  box(23, "Living Cable Box", [], [port(2000, "HDMI OUT", "HDMI")]),
  box(30, "Bedroom TV", [port(1, "IR", "IR_OUT")], []),
];
const wire = (from: number, out: number, to: number, inp: number, cls: string): Wire => ({ from, out, to, inp, cls });
const wires: Wire[] = [
  wire(10, 1, 21, 1, "IR_OUT"),
  wire(10, 3, 30, 1, "IR_OUT"),
  wire(10, 50, 12, 50, "RS_232"),
  wire(11, 2000, 12, 2000, "HDMI"),
  wire(20, 2000, 21, 1000, "HDMI"),
  wire(21, 2000, 22, 1000, "HDMI"),
  wire(23, 2000, 13, 1000, "HDMI"),
];
const main = { id: 1, name: "Main Floor" }, up = { id: 2, name: "Upstairs" };
const theater = { id: 3, name: "Theater" }, living = { id: 4, name: "Living Room" }, bedroom = { id: 5, name: "Primary Bedroom" };
const where = new Map<number, Place>([
  ...[10, 11, 12, 13].map((id): [number, Place] => [id, { floor: main, room: theater }]),
  ...[20, 21, 22, 23].map((id): [number, Place] => [id, { floor: main, room: living }]),
  [30, { floor: up, room: bedroom }],
]);

/** Every wire's route begins on its output's dot and ends on its input's, within 1 unit. */
function attached(what: string, bs: Box[], ws: Wire[], placed: Placed) {
  const byId = new Map(bs.map((b) => [b.id, b]));
  const near = (a: { x: number; y: number }, b: { x: number; y: number }, end: string) =>
    assert.ok(Math.abs(a.x - b.x) <= 1 && Math.abs(a.y - b.y) <= 1, `${what}: ${end} at ${a.x},${a.y}, its port at ${b.x},${b.y}`);
  ws.forEach((w, i) => {
    const r = placed.routes[i];
    assert.ok(r && r.length >= 2, `${what}: wire ${w.from}>${w.to} has no route`);
    const from = placed.at.get(w.from)!, to = placed.at.get(w.to)!;
    const oi = byId.get(w.from)!.outputs.findIndex((p) => p.id === w.out);
    const ii = byId.get(w.to)!.inputs.findIndex((p) => p.id === w.inp);
    near(r[0], { x: from.x + WIDTH, y: from.y + portY(oi) }, `wire ${w.from}:${w.out} starts`);
    near(r[r.length - 1], { x: to.x, y: to.y + portY(ii) }, `wire ${w.to}:${w.inp} ends`);
  });
}

// Plain, and grouped into rooms and floors as the Connections graph lays out the whole project.
attached("plain", boxes, wires, await layout(boxes, wires));
attached("rooms and floors", boxes, wires, await layout(boxes, wires, where));

// The printed pages: each one's wires on its own boxes.
const sheets = await paginate(boxes, wires, where);
assert.equal(sheets[0].title, WHOLE);
for (const s of sheets) attached(`page ${s.title}`, s.boxes, s.wires, s.placed);
// Each wire of the house is on some page after the overview, or the overview is the only page.
if (sheets.length > 1) {
  assert.ok(sheets[0].landscape, "the overview is landscape");
  const drawn = new Set(sheets.slice(1).flatMap((s) => s.wires.map((w) => `${w.from}:${w.out}>${w.to}:${w.inp}`)));
  for (const w of wires) assert.ok(drawn.has(`${w.from}:${w.out}>${w.to}:${w.inp}`), `wire ${w.from}>${w.to} is on no detail page`);
}

console.log(`flow: wires end on their ports (${sheets.length} printed pages)`);
