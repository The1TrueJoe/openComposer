import { createColumnHelper } from "@tanstack/react-table";
import { Search } from "lucide-react";
import { useMemo, useState } from "react";
import type { SysInfo, SysPackage } from "../../api";
import { CopyButton } from "../../components/controls";
import { DataTable } from "../../components/DataTable";
import { cx } from "../../lib/ui";

const col = createColumnHelper<SysPackage>();

/** Every package installed on the controller, with its version: what to quote when asking
 *  whether a fix is on this controller. */
export function Software({ info }: { info: SysInfo }) {
  const [q, setQ] = useState("");
  const needle = q.trim().toLowerCase();
  const shown = info.packages.filter((p) => !needle || p.name.toLowerCase().includes(needle) || p.description.toLowerCase().includes(needle) || p.version.toLowerCase().includes(needle));
  const columns = useMemo(() => [
    col.accessor("name", { header: "Package", cell: (c) => <b>{c.getValue()}</b>, meta: { width: 240 } }),
    col.accessor("version", { header: "Version", cell: (c) => <span className="mono">{c.getValue()}</span>, meta: { width: 230 } }),
    col.accessor("arch", { header: "For", meta: { width: 70, hideBelow: 700 } }),
    col.accessor("description", { header: "What it is", cell: (c) => <span className="dim">{c.getValue()}</span>, meta: { hideBelow: 800 } }),
  ], []);
  return (
    <div className="sys-tab-fill">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a package or version" aria-label="Find a package" />
        </span>
        <span className="grow" />
        <span className="dim small">{shown.length === info.packages.length ? `${info.packages.length} packages` : `${shown.length} of ${info.packages.length}`}</span>
        <CopyButton text={info.packages.map((p) => `${p.name} ${p.version}`).join("\n")} label="Copy list" />
      </div>
      <DataTable label="Installed packages" data={shown} columns={columns} rowId={(r) => r.name} sort={[{ id: "name", desc: false }]}
                 empty={<p className="dim">No package matches “{q}”.</p>} />
    </div>
  );
}

/** The kernel's own messages since boot (as much as it still holds), with warnings and errors
 *  picked out. */
export function Kernel({ text }: { text: string }) {
  const [q, setQ] = useState("");
  const [problems, setProblems] = useState(false);
  const needle = q.trim().toLowerCase();
  const lines = useMemo(() => text.split("\n").filter((l) => l.trim()), [text]);
  const bad = (l: string) => /\b(error|fail(ed|ure)?|warn(ing)?|timeout|timed out|i\/o error|oops|bug)\b/i.test(l);
  const shown = lines.filter((l) => (!problems || bad(l)) && (!needle || l.toLowerCase().includes(needle)));
  return (
    <div className="sys-viewer">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter messages" aria-label="Filter kernel messages" />
        </span>
        <button className={cx("act small", problems && "on")} aria-pressed={problems} onClick={() => setProblems(!problems)}>Problems only ({lines.filter(bad).length})</button>
        <span className="grow" />
        <span className="dim small">{shown.length} of {lines.length} lines</span>
        <CopyButton text={shown.join("\n")} label="Copy" />
      </div>
      <div className="sys-log-lines mono static">
        {shown.map((l, i) => {
          const m = /^\[\s*([\d.]+)\]\s?(.*)$/.exec(l);
          return (
            <div key={i} className={cx("sys-log-line", bad(l) && "warn")}>
              {m ? <><span className="sys-log-ts">{Number(m[1]).toFixed(1)}s</span>{m[2]}</> : l}
            </div>
          );
        })}
      </div>
    </div>
  );
}
