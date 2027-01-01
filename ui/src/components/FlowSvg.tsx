/** A connection flowchart (lib/flow.ts) drawn as plain SVG: for reports and printing, where it
 *  has to stay sharp at any size and needs no interaction. Colours are the connector tokens, on
 *  paper (wrap it in `.paper-tones`). */

import { useId, type CSSProperties } from "react";
import { classLook } from "../lib/connections";
import { HEAD, ROW, WIDTH, height, portY, type Box, type Placed, type Sheet, type Wire } from "../lib/flow";
import { cx } from "../lib/ui";
// Its styles live with the reports' (it prints in them); loaded with it, not on the first load.
import "../styles/reports.css";

/** Cut to roughly what fits `px` at `size` px type; SVG text doesn't wrap or ellipsize. */
export function fit(s: string, px: number, size: number): string {
  const n = Math.floor(px / (size * 0.56));
  return s.length > n ? `${s.slice(0, Math.max(1, n - 1)).trimEnd()}…` : s;
}

const tone = (cls: string) => `var(--conn-${classLook(cls).tone}, var(--paper-dim))`;

export function FlowSvg({ boxes, wires, placed, label, scale, home }: { boxes: Box[]; wires: Wire[]; placed: Placed; label: string; scale?: number; home?: Set<number> }) {
  const tones = [...new Set(wires.map((w) => classLook(w.cls).tone))];
  // Unique per drawing: the screen copy and the print copy are both in the document, and a marker
  // inside a hidden copy doesn't draw.
  const uid = `f${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const pos = (id: number) => placed.at.get(id) ?? { x: 0, y: 0 };
  const byId = new Map(boxes.map((b) => [b.id, b]));
  const path = (w: Wire, i: number) => {
    const pts = placed.routes[i];
    if (pts && pts.length > 1) return `M${pts.map((p) => `${p.x},${p.y}`).join("L")}`;
    // No route from ELK: a plain step between the two ports.
    const a = pos(w.from), b = pos(w.to);
    const oi = byId.get(w.from)?.outputs.findIndex((p) => p.id === w.out) ?? 0;
    const ii = byId.get(w.to)?.inputs.findIndex((p) => p.id === w.inp) ?? 0;
    const [x1, y1, x2, y2] = [a.x + WIDTH, a.y + portY(oi), b.x, b.y + portY(ii)];
    const mx = (x1 + x2) / 2;
    return `M${x1},${y1}H${mx}V${y2}H${x2}`;
  };
  return (
    <svg className="flow-svg" viewBox={`0 0 ${Math.ceil(placed.width)} ${Math.ceil(placed.height)}`} role="img" aria-label={label}
      // Its printed size (styles/reports.css): `scale` pt per chart unit.
      style={scale ? { "--print-w": `${(placed.width * scale).toFixed(1)}pt`, "--print-h": `${(placed.height * scale).toFixed(1)}pt` } as CSSProperties : undefined}>
      <defs>
        {tones.map((t) => (
          <marker key={t} id={`${uid}-arrow-${t}`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M0,0L10,5L0,10z" style={{ fill: `var(--conn-${t}, var(--paper-dim))` }} />
          </marker>
        ))}
      </defs>
      {placed.areas.map((a) => (
        <g key={a.id} className={`flow-svg-area ${a.kind}`}>
          <rect x={a.x} y={a.y} width={a.width} height={a.height} rx={10} />
          <text x={a.x + 14} y={a.y + 21}>{fit(a.label, a.width - 28, 12)}</text>
        </g>
      ))}
      {wires.map((w, i) => (
        <path key={i} className="flow-svg-wire" d={path(w, i)} style={{ stroke: tone(w.cls) }} markerEnd={`url(#${uid}-arrow-${classLook(w.cls).tone})`} />
      ))}
      {boxes.map((b) => {
        const { x, y } = pos(b.id);
        const rows = Math.max(1, b.inputs.length, b.outputs.length);
        // Inside a room's frame, or on its own room's page, the room needn't be said again.
        const room = placed.areas.length || home?.has(b.id) ? null : b.room;
        return (
          <g key={b.id} className="flow-svg-box" transform={`translate(${x},${y})`}>
            <rect width={WIDTH} height={height(b)} rx={8} />
            <path className="flow-svg-head" d={`M0,${HEAD}H${WIDTH}`} />
            <text className="flow-svg-name" x={12} y={room ? 20 : 28}>{fit(b.name, WIDTH - 24, 12.5)}</text>
            {room && <text className="flow-svg-room" x={12} y={36}>{fit(room, WIDTH - 24, 10.5)}</text>}
            {Array.from({ length: rows }, (_, i) => {
              const inp = b.inputs[i], out = b.outputs[i];
              const cy = HEAD + i * ROW + ROW / 2;
              return (
                <g key={i}>
                  {inp && <><circle cx={0} cy={cy} r={3} style={{ fill: tone(inp.cls) }} /><text className="flow-svg-port" x={10} y={cy + 3.5}>{fit(inp.name, WIDTH / 2 - 16, 10.5)}</text></>}
                  {out && <><circle cx={WIDTH} cy={cy} r={3} style={{ fill: tone(out.cls) }} /><text className="flow-svg-port" x={WIDTH - 10} y={cy + 3.5} textAnchor="end">{fit(out.name, WIDTH / 2 - 16, 10.5)}</text></>}
                </g>
              );
            })}
          </g>
        );
      })}
    </svg>
  );
}

/** The connector colours a chart uses, with their names. */
export function FlowLegend({ wires }: { wires: Wire[] }) {
  const seen = new Map<string, string>();
  for (const w of wires) {
    const l = classLook(w.cls);
    if (!seen.has(l.label)) seen.set(l.label, l.tone);
  }
  return (
    <ul className="flow-legend">
      {[...seen].map(([label, t]) => (
        <li key={label}><span style={{ background: `var(--conn-${t}, var(--paper-dim))` }} />{label}</li>
      ))}
    </ul>
  );
}

/** A chart split into printed pages (lib/flow.ts `paginate`): each its own figure, which prints
 *  on a page of its own, landscape when it is wider than tall. */
export function FlowSheets({ sheets, label }: { sheets: Sheet[]; label: string }) {
  return (
    <>
      {sheets.map((s, i) => (
        <figure key={i} className={cx("r-figure", s.landscape && "landscape")}>
          {s.title && <h3>{s.title}</h3>}
          <FlowSvg boxes={s.boxes} wires={s.wires} placed={s.placed} scale={s.scale} home={s.home} label={s.title ? `${label}: ${s.title}` : label} />
          <FlowLegend wires={s.wires} />
        </figure>
      ))}
    </>
  );
}
