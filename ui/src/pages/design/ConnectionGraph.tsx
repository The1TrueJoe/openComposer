/** The Connections tab drawn as a signal-flow graph: the selected device and everything wired to it
 *  (or the whole project), each device a box with its inputs on the left and outputs on the right,
 *  laid out left to right by ELK so sources sit before the things they feed. Loaded on demand. */

import { Printer } from "lucide-react";
import { Background, Controls, Handle, MarkerType, Position, ReactFlow, type Edge, type Node, type NodeProps } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type ItemDetail, type Report } from "../../api";
import { toast } from "sonner";
import { Spinner, Switch } from "../../components/controls";
import { ConnIcon } from "../../components/icons";
import { classLook, type ConnKind } from "../../lib/connections";
import { HEAD, ROW, SHOWN, WIDTH, build, height, layout, owners, paginate, places, type Box, type Placed, type Sheet, type Wire } from "../../lib/flow";
import { FlowSheets } from "../../components/FlowSvg";
import { PrintCopy, ReportView } from "../reports/ReportView";
import type { Shell } from "../../lib/shell";
import { useLoad } from "../../lib/ui";
import { useResolvedMode } from "../../lib/appearance";

type BoxNode = Node<Box, "box">;
type AreaNode = Node<{ label: string; kind: "floor" | "room" }, "area">;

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

/** A room (or floor) around its devices in the whole-project chart. */
function AreaView({ data }: NodeProps<AreaNode>) {
  return <div className={`flow-area ${data.kind}`}><span>{data.label}</span></div>;
}

const nodeTypes = { box: BoxView, area: AreaView };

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
  const [placed, setPlaced] = useState<{ nodes: (BoxNode | AreaNode)[]; edges: Edge[]; laid: { boxes: Box[]; wires: Wire[]; placed: Placed } } | null>(null);

  useEffect(() => {
    if (!graph) return;
    let live = true;
    // The whole project reads as a house: devices in their rooms (and floors).
    void layout(graph.boxes, graph.wires, whole && tree.data ? places(tree.data.tree) : undefined).then((laid) => {
      if (!live) return;
      const { at, areas } = laid;
      const nodes: (BoxNode | AreaNode)[] = [
        ...areas.map((a): AreaNode => ({ id: a.id, type: "area", position: { x: a.x, y: a.y }, data: { label: a.label, kind: a.kind },
          style: { width: a.width, height: a.height }, draggable: false, selectable: false, connectable: false, zIndex: -1 })),
        ...graph.boxes.map((b): BoxNode => ({ id: String(b.id), type: "box", position: at.get(b.id) ?? { x: 0, y: 0 }, data: b, draggable: true, connectable: false })),
      ];
      const edges: Edge[] = graph.wires.map((w, i) => {
        const l = classLook(w.cls);
        const color = `var(--conn-${l.tone}, var(--dim))`;
        return {
          id: `e${i}`, source: String(w.from), sourceHandle: `o:${w.out}`, target: String(w.to), targetHandle: `i:${w.inp}`,
          type: "smoothstep", label: l.label, className: "flow-edge",
          style: { stroke: color, strokeWidth: 1.8 }, markerEnd: { type: MarkerType.ArrowClosed, color, width: 14, height: 14 },
        };
      });
      setPlaced({ nodes, edges, laid: { boxes: graph.boxes, wires: graph.wires, placed: laid } });
    });
    return () => { live = false; };
  }, [graph, whole, tree.data]);

  // Printing draws the chart as SVG in a print copy, laid out like a report page.
  // Pages that keep the type readable (lib/flow.ts `paginate`), laid out when asked to print.
  const [printReq, setPrintReq] = useState(0);
  const [sheets, setSheets] = useState<Sheet[] | null>(null);
  // Only a click prints: the chart as it is at that moment.
  useEffect(() => {
    if (!printReq || !placed) return;
    let live = true;
    void paginate(placed.laid.boxes, placed.laid.wires, whole && tree.data ? places(tree.data.tree) : undefined).then((s) => {
      if (!live) return;
      setSheets(s);
      // Two frames: the print copy renders before the dialog opens.
      requestAnimationFrame(() => requestAnimationFrame(() => void api.printWindow().catch((e) => toast.error(errText(e)))));
    });
    return () => { live = false; };
  }, [printReq]);
  const sheet = useMemo<Report | null>(() => {
    if (!placed) return null;
    const b = shell.status.config.reports;
    const now = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    return {
      kind: "connections", title: whole ? "Connection diagram" : `Connections of ${d.name}`, subject: tree.data?.project ?? "Project",
      generated: `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`,
      branding: { dealer: b?.dealer || null, contact: b?.contact || null, logo: b?.logo ?? null },
      facts: [{ label: "Devices", value: String(placed.laid.boxes.length) }, { label: "Connections", value: String(placed.laid.wires.length) }],
      sections: [], notes: [],
    };
  }, [placed, shell.status.config.reports, whole, d.name, tree.data]);

  const error = rows.error ?? tree.error;
  return (
    <div className="flow">
      <div className="flow-bar">
        <label className="flow-opt"><Switch checked={whole} onCheckedChange={setWhole} label="Whole project" />Whole project</label>
        <label className="flow-opt"><Switch checked={extra} onCheckedChange={setExtra} label="Network and room" />Network and room</label>
        <span className="grow" />
        {graph && <span className="dim small">{graph.boxes.length} devices · {graph.wires.length} connections</span>}
        <button className="act small" disabled={!placed?.laid.boxes.length} onClick={() => setPrintReq((n) => n + 1)}>
          <Printer size={13} strokeWidth={1.8} />Print or save as PDF…</button>
      </div>
      {printReq > 0 && sheet && sheets && (
        <PrintCopy>
          <ReportView report={sheet} lead={{ node: <FlowSheets sheets={sheets} label={sheet.title} /> }} />
        </PrintCopy>
      )}
      {error ? <p className="hint">{error}</p>
        : !placed ? <div className="flow-wait"><Spinner /></div>
        : !placed.nodes.some((n) => n.type === "box") || (!whole && !placed.edges.length) ? <p className="hint">{d.name} isn't wired to anything{extra ? "" : " by video, audio or control"}.</p>
        : (
          <ReactFlow
            key={`${whole}:${extra}`}
            nodes={placed.nodes}
            edges={placed.edges}
            nodeTypes={nodeTypes}
            onNodeDoubleClick={(_, n) => { if (n.type === "box") onSelect(Number(n.id)); }}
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
