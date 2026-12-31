/** History: what happened. Changes are the proposals that were decided (applied, failed,
 *  declined, expired), newest first, each with its undo when it has one; Tool calls is every
 *  call from MCP clients, the agent and this window, as it happens. */

import { Search, Undo2 } from "lucide-react";
import { useMemo, useState } from "react";
import { api, type Approval } from "../../api";
import { SourceBadge } from "../../components/DiffView";
import { Tip } from "../../components/Dialogs";
import { Select, Tabs } from "../../components/controls";
import { TABS } from "../../lib/nav";
import { usePageTab } from "../../lib/pageTab";
import type { Shell } from "../../lib/shell";
import { cx, dateTime, ago } from "../../lib/ui";
import { ToolCalls } from "./ToolCalls";

const IDS = ["changes", "calls"] as const;
const WORD: Partial<Record<Approval["status"], string>> = { applied: "Applied", failed: "Failed", denied: "Declined", expired: "Expired", applying: "Applying" };

export function HistoryPage({ shell }: { shell: Shell }) {
  const [tab, setTab] = usePageTab(shell, "history", IDS, "changes");
  return (
    <div className="page">
      <Tabs className="page-tabs" value={tab} onChange={setTab} tabs={TABS.history!.map((t) => ({ id: t.id as (typeof IDS)[number], label: t.label }))} />
      <div className="page-fill">{tab === "calls" ? <ToolCalls /> : <Changes shell={shell} />}</div>
    </div>
  );
}

function Changes({ shell }: { shell: Shell }) {
  const [text, setText] = useState("");
  const [which, setWhich] = useState("this");
  const [status, setStatus] = useState("");
  const rows = useMemo(() => {
    const q = text.trim().toLowerCase();
    return shell.approvals
      .filter((a) => a.status !== "pending")
      .filter((a) => which === "all" || a.director_id === shell.director?.id)
      .filter((a) => !status || a.status === status)
      .filter((a) => !q || [a.reason, a.source, a.project, ...a.descriptions].join(" ").toLowerCase().includes(q))
      .sort((a, b) => (b.decided ?? b.created).localeCompare(a.decided ?? a.created));
  }, [shell.approvals, shell.director?.id, text, which, status]);
  const undoable = (a: Approval) => a.status === "applied" && !!a.undo && !a.undo.undone_by && a.undo.changes > 0;

  return (
    <div className="panel full">
      <div className="filters">
        <div className="search-box inline">
          <Search size={13} strokeWidth={1.8} />
          <input placeholder="Filter changes" aria-label="Filter changes" value={text} onChange={(e) => setText(e.target.value)} />
        </div>
        <Select value={which} onValueChange={setWhich} label="Controller"
                options={[{ value: "this", label: shell.director?.name ?? "This controller" }, { value: "all", label: "Every controller" }]} />
        <Select value={status} onValueChange={setStatus} label="Result"
                options={[{ value: "", label: "Any result" }, ...Object.entries(WORD).map(([value, label]) => ({ value, label: label! }))]} />
        <span className="spread dim">{rows.length === 1 ? "1 change" : `${rows.length} changes`}</span>
      </div>
      <div className="panel-body hist-changes">
        {rows.map((a) => (
          <div key={a.id} className="hist-change">
            <span className={cx("hist-status", a.status)}>{WORD[a.status] ?? a.status}</span>
            <div className="home-text">
              <b>{a.reason || a.descriptions[0] || "A change"}</b>
              <p><SourceBadge source={a.source} /> · {a.director_name} · <span title={dateTime(a.decided ?? a.created)}>{ago(a.decided ?? a.created)}</span>
                {a.undo?.undone_by && " · undone"}{a.undo_of && " · an undo"}</p>
              {a.descriptions.length > 0 && (
                <ul>
                  {a.descriptions.slice(0, 5).map((d, i) => <li key={i}>{d}</li>)}
                  {a.descriptions.length > 5 && <li className="dim">and {a.descriptions.length - 5} more</li>}
                </ul>
              )}
              {a.error && <p className="err">{a.error}</p>}
            </div>
            {undoable(a) && (
              <Tip text={shell.writable && a.director_id === shell.director?.id ? "Propose the reverse of this change, on an approval card" : "Undo works on the active controller when it isn't read-only"}>
                <span><button className="act small" disabled={!shell.writable || a.director_id !== shell.director?.id}
                              onClick={() => void shell.settle(api.undoChange(a.id))}><Undo2 size={13} strokeWidth={1.8} />Undo</button></span>
              </Tip>
            )}
          </div>
        ))}
        {!rows.length && <p className="empty pad">{shell.approvals.some((a) => a.status !== "pending") ? "Nothing matches these filters." : "No changes decided yet. They show here once applied, declined or expired."}</p>}
      </div>
    </div>
  );
}
