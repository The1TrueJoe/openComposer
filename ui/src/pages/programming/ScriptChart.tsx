/** One event's script as a flowchart (lib/scriptFlow.ts, laid out by lib/flow.ts): a box per
 *  line, top to bottom, with an arrow for each way the script can go. Read-only: clicking a box
 *  selects its line, which the list view shows too. Lines that won't run are dimmed. */

import { useEffect, useId, useMemo, useState } from "react";
import { errText, type CodeLineView } from "../../api";
import { fit } from "../../components/FlowSvg";
import { Loading } from "../../components/shell";
import { layoutSteps, type StepPlaced } from "../../lib/flow";
import { scriptFlow, type Step } from "../../lib/scriptFlow";
import { cx } from "../../lib/ui";
import "../../styles/script-chart.css";

const W = 248;
const LINE = 15;
/** Characters per text line at 12 px in W less the padding (FlowSvg's measure). */
const CHARS = Math.floor((W - 24) / (12 * 0.56));

/** The text in up to three lines, broken at spaces. */
function wrap(s: string): string[] {
  const out: string[] = [];
  let cur = "";
  for (const word of s.split(/\s+/)) {
    if (cur && (cur + " " + word).length > CHARS) { out.push(cur); cur = word; } else cur = cur ? `${cur} ${word}` : word;
  }
  if (cur) out.push(cur);
  if (out.length > 3) return [...out.slice(0, 2), fit(out.slice(2).join(" "), W - 24, 12)];
  return out.map((l) => fit(l, W - 24, 12));
}

const h = (s: Step) => (s.kind === "start" || s.kind === "end" ? 32 : 18 + wrap(s.text).length * LINE);
const KIND: Partial<Record<Step["kind"], string>> = { if: "If", while: "While", delay: "Delay", stop: "Stop", break: "Break", comment: "Comment", variable: "Variable" };

export function ScriptChart({ lines, eventName, selected, onSelect }: {
  lines: CodeLineView[]; eventName: string; selected: number | null; onSelect: (id: number) => void;
}) {
  const { steps, arrows } = useMemo(() => scriptFlow(lines, eventName), [lines, eventName]);
  const [placed, setPlaced] = useState<StepPlaced | null>(null);
  const [error, setError] = useState<string | null>(null);
  const uid = `s${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;

  useEffect(() => {
    let live = true;
    setError(null);
    layoutSteps(steps.map((s) => ({ id: s.id, width: W, height: h(s) })), arrows)
      .then((p) => { if (live) setPlaced(p); }, (e) => { if (live) setError(errText(e)); });
    return () => { live = false; };
  }, [steps, arrows]);

  if (error) return <p className="err pad">Couldn't lay the chart out: {error}</p>;
  if (!placed) return <Loading what="Drawing the chart" />;
  const byId = new Map(steps.map((s) => [s.id, s]));

  return (
    <div className="sc-wrap">
      <svg className="sc" width={Math.ceil(placed.width)} height={Math.ceil(placed.height)} role="img"
           aria-label={`Flowchart of ${eventName}: ${steps.length - 1} steps`}>
        <defs>
          <marker id={`${uid}-arrow`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M0,0L10,5L0,10z" className="sc-head" />
          </marker>
        </defs>
        {arrows.map((a, i) => {
          const r = placed.routes[i];
          if (!r || r.length < 2) return null;
          const off = byId.get(a.from)?.off || byId.get(a.to)?.off;
          return (
            <g key={i} className={cx("sc-arrow", a.label, off && "off")}>
              <path d={`M${r.map((p) => `${p.x},${p.y}`).join("L")}`} markerEnd={`url(#${uid}-arrow)`} />
              {a.label && <text x={r[0].x + 5} y={r[0].y + 13}>{a.label}</text>}
            </g>
          );
        })}
        {steps.map((s) => {
          const p = placed.at.get(s.id) ?? { x: 0, y: 0 };
          const lid = s.index >= 0 ? Number(s.id) : null;
          const end = s.kind === "start" || s.kind === "end";
          const text = wrap(s.text);
          const pick = lid != null ? () => onSelect(lid) : undefined;
          return (
            <g key={s.id} className={cx("sc-step", s.kind, s.off && "off", lid != null && lid === selected && "sel")} transform={`translate(${p.x},${p.y})`}
               onClick={pick} role={pick ? "button" : undefined} tabIndex={pick ? 0 : undefined}
               aria-label={pick ? `${KIND[s.kind] ?? "Line"}: ${s.text}${s.off ? " (won't run)" : ""}` : undefined}
               onKeyDown={pick ? (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(); } } : undefined}>
              <rect width={W} height={h(s)} rx={end ? h(s) / 2 : s.kind === "if" || s.kind === "while" ? 3 : 7} />
              {end
                ? <text x={W / 2} y={20} textAnchor="middle">{fit(s.text, W - 32, 12)}</text>
                : text.map((t, j) => <text key={j} x={12} y={21 + j * LINE}>{t}</text>)}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
