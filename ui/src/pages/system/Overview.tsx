import { ArrowDown, ArrowUp, Globe, HardDrive, Layers, MemoryStick, Network, Share2 } from "lucide-react";
import { useState } from "react";
import { api, type SysOverview } from "../../api";
import { Select } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { Meter, Ring, Sparkline, bytesHuman, kb, tone } from "./charts";
import type { Live } from "./live";
import { useSysAction } from "./act";

type Go = (tab: "processes" | "services" | "network") => void;

/** The controller at a glance: memory, load, storage, the busiest processes, services and its
 *  network, each card linking to the tab with the detail. */
export function Overview({ o, live, shell, onChanged, go }: { o: SysOverview; live: Live; shell: Shell; onChanged: () => void; go: Go }) {
  const m = live.now?.memory ?? o.memory;
  const load = live.now?.load ?? o.load;
  const procs = live.now?.processes;
  const mostMem = procs ? [...procs].sort((a, b) => b.rss_kb - a.rss_kb).slice(0, 7) : o.most_memory.slice(0, 7);
  const mostCpu = procs ? [...procs].filter((p) => p.cpu > 0).sort((a, b) => b.cpu - a.cpu).slice(0, 7) : o.most_cpu.slice(0, 7);
  const total = Math.max(1, m.total_kb);
  const swapUsed = m.swap_total_kb - m.swap_free_kb;
  const usedFrac = m.used_kb / total;
  const services = o.services ?? [];
  const enabled = services.filter((s) => s.enabled).length;
  const disks = (o.disks ?? []).filter((d) => d.size_kb > 0 && !["none", "udev", "devtmpfs"].includes(d.filesystem));

  return (
    <div className="sys-grid">
      <section className="sys-card mem">
        <h3><MemoryStick size={14} strokeWidth={1.8} />Memory</h3>
        <div className="sys-mem">
          <Ring label={`Memory ${Math.round(usedFrac * 100)}% used`} parts={[
            { value: usedFrac, className: tone(usedFrac, 0.8, 0.92) },
            { value: (m.buffers_kb + m.cached_kb) / total, className: "cache" },
          ]}>
            <b>{Math.round(usedFrac * 100)}%</b>
            <span>in use</span>
          </Ring>
          <dl className="sys-legend">
            <div><dt><i className={cx("dot", tone(usedFrac, 0.8, 0.92))} />Programs</dt><dd>{kb(m.used_kb)}</dd></div>
            <div><dt><i className="dot cache" />Cache</dt><dd>{kb(m.buffers_kb + m.cached_kb)}</dd></div>
            <div><dt><i className="dot free" />Free</dt><dd>{kb(m.free_kb)}</dd></div>
            <div className="sep"><dt>Total</dt><dd>{kb(m.total_kb)}</dd></div>
            {m.swap_total_kb > 0 && (
              <div className="swap"><dt>Swap</dt><dd><Meter value={swapUsed / m.swap_total_kb} />{kb(swapUsed)} of {kb(m.swap_total_kb)}</dd></div>
            )}
          </dl>
        </div>
        <Sparkline label="Memory in use, last few minutes" values={live.history.map((h) => h.memory)} max={100} className="mem" />
      </section>

      <section className="sys-card load">
        <h3><Layers size={14} strokeWidth={1.8} />Load</h3>
        {load ? (
          <div className="sys-load">
            <div><b>{load.one.toFixed(2)}</b><span>1 min</span></div>
            <div><b>{load.five.toFixed(2)}</b><span>5 min</span></div>
            <div><b>{load.fifteen.toFixed(2)}</b><span>15 min</span></div>
          </div>
        ) : <p className="dim">The controller didn't report its load.</p>}
        <Sparkline label="Load, last few minutes" values={live.history.map((h) => h.load)} className="load" />
        {load && <p className="sys-foot dim">{load.running} running of {load.tasks} tasks · CPU busy {Math.round(live.history.at(-1)?.cpu ?? 0)}% of a core</p>}
      </section>

      <section className="sys-card storage">
        <h3><HardDrive size={14} strokeWidth={1.8} />Storage</h3>
        {disks.length ? (
          <ul className="sys-disks">
            {disks.map((d) => {
              const f = d.used_kb / Math.max(1, d.size_kb);
              return (
                <li key={d.mount}>
                  <div className="sys-disk-head">
                    <span className="mono" title={d.mount}>{d.mount}</span>
                    {d.network && <span className="sys-badge"><Share2 size={10} strokeWidth={2} />share</span>}
                    <span className="grow" />
                    <span className="dim small">{kb(d.used_kb)} of {kb(d.size_kb)}</span>
                  </div>
                  <Meter value={f} />
                </li>
              );
            })}
          </ul>
        ) : <p className="dim">The controller didn't list its disks.</p>}
      </section>

      <section className="sys-card top">
        <h3><MemoryStick size={14} strokeWidth={1.8} />Most memory<span className="grow" /><button className="act quiet small" onClick={() => go("processes")}>All processes</button></h3>
        <ProcBars rows={mostMem.map((p) => ({ key: p.pid, name: p.name, value: p.rss_kb, label: kb(p.rss_kb) }))} max={mostMem[0]?.rss_kb ?? 1} />
      </section>

      <section className="sys-card top">
        <h3><Layers size={14} strokeWidth={1.8} />Most CPU<span className="grow" /><button className="act quiet small" onClick={() => go("processes")}>All processes</button></h3>
        {mostCpu.length
          ? <ProcBars rows={mostCpu.map((p) => ({ key: p.pid, name: p.name, value: p.cpu, label: `${p.cpu}%` }))} max={Math.max(100, mostCpu[0]?.cpu ?? 1)} cpu />
          : <p className="dim">Nothing is using the CPU right now.</p>}
      </section>

      <section className="sys-card services">
        <h3><Layers size={14} strokeWidth={1.8} />Services<span className="grow" /><button className="act quiet small" onClick={() => go("services")}>Manage</button></h3>
        <div className="sys-svc-sum">
          <div><b>{enabled}</b><span>start at boot</span></div>
          <div><b>{services.length - enabled}</b><span>off</span></div>
        </div>
        <div className="sys-svc-chips">
          {services.map((s) => <span key={s.name} className={cx("sys-svc-chip", s.enabled ? "on" : "off")}>{s.name}</span>)}
        </div>
      </section>

      <section className="sys-card net">
        <h3><Network size={14} strokeWidth={1.8} />Network<span className="grow" /><button className="act quiet small" onClick={() => go("network")}>Details</button></h3>
        {(o.interfaces ?? []).map((i) => (
          <div key={i.name} className="sys-if">
            <div className="sys-if-head"><span className={cx("sys-led", i.running ? "on" : "off")} /><b>{i.name}</b><span className="mono">{i.ipv4}</span><span className="grow" /><span className="dim small mono">{i.mac}</span></div>
            <div className="sys-if-io">
              <span><ArrowDown size={12} strokeWidth={2} />{bytesHuman(i.rx_bytes)} in</span>
              <span><ArrowUp size={12} strokeWidth={2} />{bytesHuman(i.tx_bytes)} out</span>
              {(i.rx_errors > 0 || i.tx_errors > 0) && <span className="warn">{i.rx_errors + i.tx_errors} errors</span>}
            </div>
          </div>
        ))}
        {o.about.nameservers.length > 0 && <p className="sys-foot dim"><Globe size={12} strokeWidth={1.8} />DNS {o.about.nameservers.join(", ")}</p>}
      </section>

      <section className="sys-card about">
        <h3><HardDrive size={14} strokeWidth={1.8} />This controller</h3>
        <dl className="sys-kv">
          <div><dt>Name</dt><dd>{o.about.hostname || "–"}</dd></div>
          <div><dt>Model</dt><dd>{o.about.model ?? "–"}</dd></div>
          <div><dt>OS</dt><dd>{o.about.system_version || "–"}</dd></div>
          <div><dt>Service tag</dt><dd className="mono">{o.about.service_tag || "–"}</dd></div>
          <div><dt>Certificate name</dt><dd className="mono">{o.about.common_name || "–"}</dd></div>
          {o.uname && <div><dt>Kernel</dt><dd className="mono small">{o.uname.split(" ").slice(2, 3).join(" ") || o.uname}</dd></div>}
          <div><dt>Time zone</dt><dd><TimeZone current={o.about.timezone} shell={shell} onChanged={onChanged} /></dd></div>
        </dl>
      </section>
    </div>
  );
}

function ProcBars({ rows, max, cpu }: { rows: { key: number; name: string; value: number; label: string }[]; max: number; cpu?: boolean }) {
  return (
    <ul className="sys-bars">
      {rows.map((r) => (
        <li key={r.key}>
          <span className="sys-bar-name" title={`${r.name} (pid ${r.key})`}>{r.name}</span>
          <span className={cx("sys-bar", cpu && "cpu")}><i style={{ width: `${Math.max(2, (r.value / Math.max(1, max)) * 100)}%` }} /></span>
          <span className="sys-bar-val">{r.label}</span>
        </li>
      ))}
    </ul>
  );
}

/** The zone, and on a writable controller a list to change it (loaded when first opened). */
function TimeZone({ current, shell, onChanged }: { current: string; shell: Shell; onChanged: () => void }) {
  const [editing, setEditing] = useState(false);
  const act = useSysAction(shell);
  const zones = useLoad(() => (editing ? api.systemTimezones() : Promise.resolve({ timezones: [] as string[] })), [editing]);
  if (!shell.writable) return <>{current || "–"}</>;
  if (!editing) return <button className="sys-link" onClick={() => setEditing(true)}>{current || "Set…"}</button>;
  const list = zones.data?.timezones ?? [];
  return list.length ? (
    <Select label="Time zone" value={current} options={list.map((z) => ({ value: z, label: z }))}
            onValueChange={(z) => { setEditing(false); if (z !== current) void act({ action: "set_timezone", timezone: z }).then(onChanged); }} />
  ) : <span className="dim">{zones.error ?? "Loading zones…"}</span>;
}
