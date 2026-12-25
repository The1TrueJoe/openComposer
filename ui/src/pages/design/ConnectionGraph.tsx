/** The Connections tab drawn as a signal-flow graph: the selected device and everything wired to it
 *  (or the whole project), each device a box with its inputs on the left and outputs on the right,
 *  laid out left to right by ELK so sources sit before the things they feed. Loaded on demand. */

import { Background, Controls, Handle, MarkerType, Position, ReactFlow, type Edge, type Node, type NodeProps } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import ELK from "elkjs/lib/elk.bundled.js";
import { useEffect, useMemo, useState } from "react";
import { api, type ConnectionRow, type ItemDetail, type TreeNode } from "../../api";
import { Spinner, Switch } from "../../components/controls";
import { ConnIcon } from "../../components/icons";
import { classLook, classRank, kindOf, type ConnKind } from "../../lib/connections";
import type { Shell } from "../../lib/shell";
import { useLoad } from "../../lib/ui";
import { useResolvedMode } from "../../lib/appearance";

const HEAD = 46;
const ROW = 24;
const WIDTH = 236;
const SHOWN: ConnKind[] = ["video", "audio", "control"];

type Port = { id: number; name: string; cls: string };
// A type, not an interface: xyflow wants node data assignable to Record<string, unknown>.
type Box = { id: number; name: string; room: string | null; inputs: Port[]; outputs: Port[]; focus: boolean };
interface Wire { from: number; out: number; to: number; inp: number; cls: string }
type BoxNode = Node<Box, "box">;

/** Fold proxies and other sub-items into the device that owns them, as the project tree does. */
function owners(tree: TreeNode | null): Map<number, number> {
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

/** The devices and wires to draw: connections of the shown kinds that are joined to something. */
function build(rows: ConnectionRow[], up: Map<number, number>, focus: number[], whole: boolean, kinds: ConnKind[]) {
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

const height = (b: Box) => HEAD + Math.max(1, b.inputs.length, b.outputs.length) * ROW + 8;
const elk = new ELK();

async function layout(boxes: Box[], wires: Wire[]): Promise<Map<number, { x: number; y: number }>> {
  const g = await elk.layout({
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": "RIGHT",
      "elk.edgeRouting": "ORTHOGONAL",
      "elk.layered.spacing.nodeNodeBetweenLayers": "110",
      "elk.spacing.nodeNode": "34",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
    },
    children: boxes.map((b) => ({
      id: String(b.id),
      width: WIDTH,
      height: height(b),
      layoutOptions: { "elk.portConstraints": "FIXED_ORDER" },
      ports: [
        ...b.inputs.map((p, i) => ({ id: `${b.id}:i:${p.id}`, width: 1, height: 1, x: 0, y: HEAD + i * ROW + ROW / 2, layoutOptions: { "elk.port.side": "WEST" } })),
        ...b.outputs.map((p, i) => ({ id: `${b.id}:o:${p.id}`, width: 1, height: 1, x: WIDTH, y: HEAD + i * ROW + ROW / 2, layoutOptions: { "elk.port.side": "EAST" } })),
      ],
    })),
    edges: wires.map((w, i) => ({ id: `e${i}`, sources: [`${w.from}:o:${w.out}`], targets: [`${w.to}:i:${w.inp}`] })),
  });
  return new Map((g.children ?? []).map((c) => [Number(c.id), { x: c.x ?? 0, y: c.y ?? 0 }]));
}

function BoxView({ data }: NodeProps<BoxNode>) {
  const rows = Math.max(1, data.inputs.length, data.outputs.length);
  return (
    <div className={data.focus ? "flow-box focus" : "flow-box"} style={{ width: WIDTH, height: height(data) }}>
      <div className="flow-head">
        <b title={data.name}>{data.name}</b>
        {data.room && <span>{data.room}</span>}
      </div>
      {Array.from({ length: rows }, (_, i) => {
        const a = data.inputs[i], b = data.outputs[i];
        return (
          <div className="flow-row" key={i}>
            <span className="flow-in">{a && <><Look cls={a.cls} />{a.name}</>}</span>
            <span className="flow-out">{b && <>{b.name}<Look cls={b.cls} /></>}</span>
          </div>
        );
      })}
      {data.inputs.map((p, i) => <Handle key={`i${p.id}`} id={`i:${p.id}`} type="target" position={Position.Left} isConnectable={false} style={{ top: HEAD + i * ROW + ROW / 2 }} />)}
      {data.outputs.map((p, i) => <Handle key={`o${p.id}`} id={`o:${p.id}`} type="source" position={Position.Right} isConnectable={false} style={{ top: HEAD + i * ROW + ROW / 2 }} />)}
    </div>
  );
}

function Look({ cls }: { cls: string }) {
  return <span className="flow-look" title={classLook(cls).label}><ConnIcon cls={cls} size={13} /></span>;
}

const nodeTypes = { box: BoxView };

export default function ConnectionGraph({ d, shell, onSelect }: { d: ItemDetail; shell: Shell; onSelect: (id: number) => void }) {
  const rows = useLoad(() => api.connections(), [shell.rev]);
  const tree = useLoad(() => api.tree(), [shell.rev]);
  const [whole, setWhole] = useState(false);
  const [extra, setExtra] = useState(false);
  const mode = useResolvedMode();
  const kinds = useMemo<ConnKind[]>(() => (extra ? [...SHOWN, "network", "room"] : SHOWN), [extra]);
  const graph = useMemo(() => {
    if (!rows.data || !tree.data) return null;
    const focus = [d.id, ...d.children.map((c) => c.id)];
    return build(rows.data.connections, owners(tree.data.tree), focus, whole, kinds);
  }, [rows.data, tree.data, d, whole, kinds]);
  const [placed, setPlaced] = useState<{ nodes: BoxNode[]; edges: Edge[] } | null>(null);

  useEffect(() => {
    if (!graph) return;
    let live = true;
    void layout(graph.boxes, graph.wires).then((at) => {
      if (!live) return;
      const nodes: BoxNode[] = graph.boxes.map((b) => ({ id: String(b.id), type: "box", position: at.get(b.id) ?? { x: 0, y: 0 }, data: b, draggable: true, connectable: false }));
      const edges: Edge[] = graph.wires.map((w, i) => {
        const l = classLook(w.cls);
        const color = `var(--conn-${l.tone}, var(--dim))`;
        return {
          id: `e${i}`, source: String(w.from), sourceHandle: `o:${w.out}`, target: String(w.to), targetHandle: `i:${w.inp}`,
          type: "smoothstep", label: l.label, className: "flow-edge",
          style: { stroke: color, strokeWidth: 1.8 }, markerEnd: { type: MarkerType.ArrowClosed, color, width: 14, height: 14 },
        };
      });
      setPlaced({ nodes, edges });
    });
    return () => { live = false; };
  }, [graph]);

  const error = rows.error ?? tree.error;
  return (
    <div className="flow">
      <div className="flow-bar">
        <label className="flow-opt"><Switch checked={whole} onCheckedChange={setWhole} label="Whole project" />Whole project</label>
        <label className="flow-opt"><Switch checked={extra} onCheckedChange={setExtra} label="Network and room" />Network and room</label>
        <span className="grow" />
        {graph && <span className="dim small">{graph.boxes.length} devices · {graph.wires.length} connections</span>}
      </div>
      {error ? <p className="hint">{error}</p>
        : !placed ? <div className="flow-wait"><Spinner /></div>
        : !placed.nodes.length || (!whole && !placed.edges.length) ? <p className="hint">{d.name} isn't wired to anything{extra ? "" : " by video, audio or control"}.</p>
        : (
          <ReactFlow
            key={`${whole}:${extra}`}
            nodes={placed.nodes}
            edges={placed.edges}
            nodeTypes={nodeTypes}
            onNodeDoubleClick={(_, n) => onSelect(Number(n.id))}
            nodesConnectable={false}
            fitView
            fitViewOptions={{ padding: 0.12, maxZoom: 1.1 }}
            minZoom={0.15}
            proOptions={{ hideAttribution: true }}
            colorMode={mode}
          >
            <Background gap={18} size={1} />
            <Controls showInteractive={false} />
          </ReactFlow>
        )}
    </div>
  );
}
