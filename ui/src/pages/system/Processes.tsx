import { createColumnHelper } from "@tanstack/react-table";
import { Search } from "lucide-react";
import { useMemo, useState } from "react";
import type { PsRow, SysInfo } from "../../api";
import { Switch } from "../../components/controls";
import { DataTable } from "../../components/DataTable";
import { Loading } from "../../components/shell";
import { Meter, kb } from "./charts";
import type { Live } from "./live";

interface Row {
  pid: number;
  name: string;
  rss_kb: number;
  cpu: number;
  kernel: boolean;
  user: string;
  state: string;
  command: string;
  share: number;
}

const col = createColumnHelper<Row>();

/** What a process state letter means (busybox `ps`). */
const STATE: Record<string, string> = { R: "running", S: "sleeping", D: "waiting on disk", Z: "zombie", T: "stopped", W: "paging", I: "idle" };

/** Every process, updated live: memory, CPU, and (once the details are read) its user, state
 *  and full command line. */
export function Processes({ live, info }: { live: Live; info?: SysInfo }) {
  const [q, setQ] = useState("");
  const [kernel, setKernel] = useState(false);
  const ps = useMemo(() => new Map<number, PsRow>((info?.processes ?? []).map((p) => [p.pid, p])), [info]);
  const now = live.now;
  const total = Math.max(1, now?.memory.total_kb ?? 1);
  const rows = useMemo<Row[]>(() => (now?.processes ?? []).map((p) => {
    const d = ps.get(p.pid);
    return { ...p, kernel: d ? d.command.startsWith("[") : p.kernel, user: d?.user ?? "", state: d?.state ?? "", command: d?.command ?? "", share: p.rss_kb / total };
  }), [now, ps, total]);
  const needle = q.trim().toLowerCase();
  const shown = rows.filter((r) => (kernel || !r.kernel) && (!needle || r.name.toLowerCase().includes(needle) || r.command.toLowerCase().includes(needle) || String(r.pid) === needle));
  const columns = useMemo(() => [
    col.accessor("pid", { header: "PID", meta: { width: 70, align: "right", className: "mono" } }),
    col.accessor("name", { header: "Process", cell: (c) => <b className="sys-proc-name">{c.getValue()}</b>, meta: { width: 170 } }),
    col.accessor("rss_kb", {
      header: "Memory",
      cell: (c) => <span className="sys-cell-meter"><Meter value={c.row.original.share * 4} className="mem" /><span>{kb(c.getValue())}</span></span>,
      meta: { width: 170 },
    }),
    col.accessor("cpu", {
      header: "CPU",
      cell: (c) => <span className="sys-cell-meter"><Meter value={c.getValue() / 100} className="cpu" /><span>{c.getValue()}%</span></span>,
      meta: { width: 120 },
    }),
    col.accessor("user", { header: "User", meta: { width: 80, hideBelow: 700 } }),
    col.accessor("state", {
      header: "State",
      cell: (c) => { const s = c.getValue(); return s ? <span title={STATE[s[0]] ?? s}>{STATE[s[0]] ?? s}</span> : null; },
      meta: { width: 110, hideBelow: 800 },
    }),
    col.accessor("command", { header: "Command", cell: (c) => <span className="mono dim">{c.getValue()}</span>, meta: { hideBelow: 950 } }),
  ], []);

  if (!now) return live.error ? <p className="dim">{live.error}</p> : <Loading what="Reading the processes" />;
  const userCount = rows.filter((r) => !r.kernel).length;
  return (
    <div className="sys-tab-fill">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a process, command or pid" aria-label="Find a process" />
        </span>
        <label className="sys-switch"><Switch checked={kernel} onCheckedChange={setKernel} label="Show kernel threads" />Kernel threads</label>
        <span className="grow" />
        <span className="dim small">{userCount} programs · {rows.length - userCount} kernel threads · {kb(rows.reduce((s, r) => s + r.rss_kb, 0))} resident</span>
      </div>
      <DataTable label="Processes" data={shown} columns={columns} rowId={(r) => String(r.pid)} sort={[{ id: "rss_kb", desc: true }]}
                 empty={<p className="dim">No process matches “{q}”.</p>} />
    </div>
  );
}
