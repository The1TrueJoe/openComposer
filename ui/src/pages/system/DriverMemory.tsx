/** Doctor's driver memory: each driver's daily lows from the controller's log snapshot, totals
 *  per category or room with a stacked 14-day chart, and the drivers of a picked group. */

import { useMemo, useState } from "react";
import { api, errText, type DriverMemoryGroup, type DriverMemoryReport } from "../../api";
import { Failure } from "../../components/shell";
import { cx } from "../../lib/ui";
import { Meter } from "./charts";

/** Groups drawn in their own color; the rest share one band. */
const SHOWN = 7;

const mb = (bytes: number) => (bytes / 1048576).toFixed(2) + " MiB";
const pct = (f: number | null) => (f == null ? "n/a" : (f * 100).toFixed(f < 0.01 ? 2 : 1) + "%");
const day = (t: number) => new Date(t * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });

export function DriverMemory() {
  const [data, setData] = useState<DriverMemoryReport>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [size, setSize] = useState(false);
  const [by, setBy] = useState<"category" | "room">("category");
  const [picked, setPicked] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    setError("");
    setData(undefined);
    setPicked(null);
    try { setData(await api.driverMemory()); }
    catch (e) { setError(errText(e)); }
    finally { setBusy(false); }
  };
  const groups = (by === "category" ? data?.categories : data?.rooms) ?? [];
  const group = groups.find((g) => g.name === picked) ?? null;
  const drivers = useMemo(() => {
    const all = data?.drivers ?? [];
    const only = group ? all.filter((d) => group.drivers.includes(d.id)) : all;
    return size ? [...only].sort((a, b) => b.bytes - a.bytes) : only;
  }, [data, group, size]);
  const pick = (name: string) => setPicked((p) => (p === name ? null : name));
  return <section className="dm">
    <button className="act" disabled={busy} onClick={run}>{busy ? "Reading controller logs…" : "Analyze driver memory"}</button>
    <p className="hint">Collects a log snapshot on demand. Three populated days of rising daily lows averaging at least 128 KiB/day suggest growth. A rising trend alone cannot prove a leak.</p>
    {error && <Failure error={error} retry={run} />}
    {data && <>
      <div className="dm-head">
        <b>{data.drivers.filter((d) => d.growing).length} of {data.drivers.length} drivers show sustained growth</b>
        <span className="grow" />
        <span className="seg" role="group" aria-label="Group drivers by">
          <button className={cx("act small", by === "category" && "on")} aria-pressed={by === "category"} onClick={() => { setBy("category"); setPicked(null); }}>By category</button>
          <button className={cx("act small", by === "room" && "on")} aria-pressed={by === "room"} onClick={() => { setBy("room"); setPicked(null); }}>By room</button>
        </span>
      </div>
      {groups.length > 0 && <>
        <Stacked days={data.days} groups={groups} picked={picked} onPick={pick} />
        <table className="grid-table dm-groups">
          <thead><tr><th>{by === "category" ? "Category" : "Room"}</th><th>Drivers</th><th>Memory now</th><th>Share of drivers</th><th>Share of controller RAM</th></tr></thead>
          <tbody>{groups.map((g, i) => <tr key={g.name} className={cx(picked === g.name && "sel")}>
            <td><button className="dm-name" onClick={() => pick(g.name)} aria-pressed={picked === g.name}>
              <i className={cx("dm-key", `dm-s${Math.min(i, SHOWN)}`)} />{g.name}</button></td>
            <td>{g.drivers.length}</td><td>{mb(g.bytes)}</td>
            <td><Meter value={g.share_of_drivers} className="ok" /> {pct(g.share_of_drivers)}</td>
            <td>{pct(g.share_of_controller)}</td>
          </tr>)}</tbody>
        </table>
        {data.controller_memory_bytes == null && <p className="hint">The controller's RAM couldn't be read, so its share is left out.</p>}
      </>}
      {group && <div className="dm-head"><b>Drivers in {group.name}</b><button className="act small" onClick={() => setPicked(null)}>Show all drivers</button></div>}
      <table className="grid-table"><thead><tr><th>Driver</th><th><button className="act small" onClick={() => setSize(true)}>Last sample</button></th>
        <th>Daily lows</th><th><button className="act small" onClick={() => setSize(false)}>Growth/day</button></th><th>Assessment</th></tr></thead>
        <tbody>{drivers.map((d) => <tr key={d.id}>
          <td>{d.name} · #{d.id}<div className="small dim">{by === "category" ? d.category : d.room?.name ?? "No room"}</div></td>
          <td title={new Date(d.last * 1000).toLocaleString()}>{mb(d.bytes)}<div className="small dim">{new Date(d.last * 1000).toLocaleString()}</div></td>
          <td><svg width="98" height="24" role="img" aria-label={d.baseline.map(mb).join(", ")}>
            {d.baseline.map((v, i) => { const h = Math.max(1, 24 * v / Math.max(1, ...d.baseline));
              return <rect key={i} x={i * 7} y={24 - h} width="5" height={h} fill="currentColor"><title>{mb(v)}</title></rect>; })}
          </svg></td>
          <td>{d.daily == null ? "Unknown" : mb(d.daily)}</td><td className={d.growing ? "warn" : ""}>{d.growing ? "Sustained growth" : d.daily == null ? "Short history" : "No sustained growth"}</td>
        </tr>)}</tbody></table>
    </>}
  </section>;
}

/** One bar per day, stacked by group (the largest first, from the bottom). */
function Stacked({ days, groups, picked, onPick }: { days: number[]; groups: DriverMemoryGroup[]; picked: string | null; onPick: (name: string) => void }) {
  const bands = useMemo(() => {
    const top = groups.slice(0, SHOWN).map((g, i) => ({ name: g.name, cls: `dm-s${i}`, history: g.history, pickable: true }));
    const rest = groups.slice(SHOWN);
    if (rest.length) {
      top.push({ name: `${rest.length} more`, cls: `dm-s${SHOWN}`, pickable: false,
        history: days.map((_, i) => rest.some((g) => g.history[i] != null) ? rest.reduce((n, g) => n + (g.history[i] ?? 0), 0) : null) });
    }
    return top;
  }, [days, groups]);
  const totals = days.map((_, i) => bands.reduce((n, b) => n + (b.history[i] ?? 0), 0));
  const max = Math.max(1, ...totals);
  const w = 560, h = 150, pad = 18, bw = (w - 8) / Math.max(1, days.length);
  if (!totals.some((t) => t > 0)) return <p className="hint">Not enough history for a chart yet.</p>;
  return <figure className="dm-chart">
    <svg viewBox={`0 0 ${w} ${h + pad}`} role="img" aria-label="Driver memory per day, stacked by group">
      <line className="dm-axis" x1={0} x2={w} y1={h} y2={h} />
      {days.map((t, i) => {
        let y = h;
        return <g key={t}>
          {bands.map((b) => {
            const v = b.history[i];
            if (!v) return null;
            const bh = (v / max) * (h - 4);
            y -= bh;
            return <rect key={b.name} x={4 + i * bw + 1} y={y} width={bw - 2} height={bh} className={cx(b.cls, picked && picked !== b.name && "dim")}
                         onClick={b.pickable ? () => onPick(b.name) : undefined}><title>{`${b.name}, ${day(t)}: ${mb(v)}`}</title></rect>;
          })}
        </g>;
      })}
      <text className="dm-label" x={2} y={10}>{mb(max)}</text>
      <text className="dm-label" x={4} y={h + 13}>{day(days[0])}</text>
      <text className="dm-label" x={w - 4} y={h + 13} textAnchor="end">{day(days[days.length - 1])}</text>
    </svg>
    <figcaption className="dm-legend">{bands.map((b) => <span key={b.name}><i className={cx("dm-key", b.cls)} />{b.name}</span>)}</figcaption>
  </figure>;
}
