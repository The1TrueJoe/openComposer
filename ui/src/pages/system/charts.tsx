/** The System page's small charts, drawn as plain SVG so they follow the theme's colors: a
 *  ring for a share of a whole, a sparkline for a history, and a bar for one row's share. */

import { cx } from "../../lib/ui";

/** How full something is, as a tone: fine, getting full, nearly full. */
export function tone(fraction: number, warn = 0.75, bad = 0.9): "ok" | "warn" | "bad" {
  return fraction >= bad ? "bad" : fraction >= warn ? "warn" : "ok";
}

/** A ring showing `parts` of a whole, each a fraction (0..1) with its own class. */
export function Ring({ parts, size = 112, stroke = 11, children, label }: {
  parts: { value: number; className: string }[];
  size?: number;
  stroke?: number;
  children?: React.ReactNode;
  label: string;
}) {
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  let at = 0;
  return (
    <div className="sys-ring" style={{ width: size, height: size }} role="img" aria-label={label}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
        <circle className="sys-ring-track" cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} fill="none" />
        {parts.map((p, i) => {
          const len = Math.max(0, Math.min(1, p.value)) * c;
          const dash = `${len} ${c - len}`;
          const offset = -at * c;
          at += Math.max(0, p.value);
          return (
            <circle key={i} className={cx("sys-ring-part", p.className)} cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} fill="none"
                    strokeDasharray={dash} strokeDashoffset={offset} transform={`rotate(-90 ${size / 2} ${size / 2})`} strokeLinecap="butt" />
          );
        })}
      </svg>
      <div className="sys-ring-mid">{children}</div>
    </div>
  );
}

/** A history as a line with a soft fill. `max` fixes the top (e.g. 100 for percent). */
export function Sparkline({ values, max, height = 44, className, label }: {
  values: number[];
  max?: number;
  height?: number;
  className?: string;
  label: string;
}) {
  const w = 240;
  const top = Math.max(max ?? 0, ...values, 0.0001);
  if (values.length < 2) return <div className={cx("sys-spark empty", className)} style={{ height }} aria-label={label}>Gathering…</div>;
  const step = w / (values.length - 1);
  const pts = values.map((v, i) => [i * step, height - 2 - (v / top) * (height - 4)] as const);
  const line = pts.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
  const area = `${line} L${w},${height} L0,${height} Z`;
  const [lx, ly] = pts[pts.length - 1];
  return (
    <svg className={cx("sys-spark", className)} viewBox={`0 0 ${w} ${height}`} preserveAspectRatio="none" style={{ height }} role="img" aria-label={label}>
      <path className="sys-spark-area" d={area} />
      <path className="sys-spark-line" d={line} vectorEffect="non-scaling-stroke" />
      <circle className="sys-spark-dot" cx={lx} cy={ly} r={2.5} vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

/** One row's share as a thin bar. */
export function Meter({ value, className }: { value: number; className?: string }) {
  const v = Math.max(0, Math.min(1, value));
  return <span className={cx("sys-meter", className ?? tone(v))}><i style={{ width: `${(v * 100).toFixed(1)}%` }} /></span>;
}

/** KB as people read it. */
export function kb(n: number): string {
  if (n < 1024) return `${n} KB`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10 * 1024 ? 1 : 0)} MB`;
  return `${(n / 1024 / 1024).toFixed(2)} GB`;
}

/** Bytes as people read them. */
export function bytesHuman(n: number): string {
  return n < 1024 ? `${n} B` : kb(Math.round(n / 1024));
}
