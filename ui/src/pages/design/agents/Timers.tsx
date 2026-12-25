/** The Timer agent's own tab, in place of Composer's Timers page: each timer's interval and
 *  whether it runs, the picked one with the programming under its events. Timers are added,
 *  changed and removed as approvals (*_timer). Start, Stop and the rest act on the timer now,
 *  like the device controls: sent at once, and refused on a read-only Director. */

import { createColumnHelper } from "@tanstack/react-table";
import { Plus, Timer as TimerIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { api, errText, type TimerSpec, type TimerView } from "../../../api";
import { DataTable } from "../../../components/DataTable";
import { Tip, useDialog } from "../../../components/Dialogs";
import { Switch } from "../../../components/controls";
import type { Shell } from "../../../lib/shell";
import { cx, plural } from "../../../lib/ui";
import { AgentSplit, DetailPane, EditIcon, EditorCard, IconAct, ProgramLink, RemoveIcon, useWrites } from "./common";

const STATE = { stopped: "Stopped", running: "Running", paused: "Paused" };
/** The buttons Composer has, and when each does something. */
const ACTIONS: { command: string; label: string; does: string; when: (s: TimerView["state"]) => boolean }[] = [
  { command: "StartTimer", label: "Start", does: "Run it for its whole interval", when: () => true },
  { command: "StopTimer", label: "Stop", does: "Stop it; its Expires programming doesn't run", when: (s) => s !== "stopped" },
  { command: "RestartTimer", label: "Restart", does: "Stop it and start it over", when: () => true },
  { command: "ResetTimer", label: "Reset", does: "Give it its whole interval again", when: (s) => s !== "stopped" },
  { command: "PauseTimer", label: "Pause", does: "Hold the time it has left", when: (s) => s === "running" },
  { command: "ResumeTimer", label: "Resume", does: "Go on from where it was paused", when: (s) => s === "paused" },
];
const lines = (t: TimerView) => t.events.reduce((n, e) => n + e.programming.length, 0);
const col = createColumnHelper<TimerView>();

export function TimersView({ agent, timers, shell, reload }: {
  agent: { id: number; name: string }; timers: TimerView[]; shell: Shell; reload: () => void;
}) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [picked, setPicked] = useState<number | null>(null);
  const [editing, setEditing] = useState<TimerView | "new" | null>(null);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sel = timers.find((t) => t.id === picked) ?? null;

  const act = async (t: TimerView, command: string) => {
    setSending(true);
    setError(null);
    try {
      await api.sendCommand(agent.id, command, [{ name: "id", type: "INTEGER", value: String(t.id) }]);
      reload();
    } catch (e) {
      setError(errText(e));
    } finally {
      setSending(false);
    }
  };

  const remove = async (t: TimerView) => {
    if (await dialog.confirm({ title: `Remove “${t.name}”?`, description: "It is kept if programming still uses it.", confirmLabel: "Remove", danger: true })) {
      await w.propose([{ op: "remove_timer", agent: agent.id, id: t.id }], `Remove the timer “${t.name}”.`);
    }
  };
  const save = async (timer: TimerSpec) => {
    const ok = editing === "new"
      ? await w.propose([{ op: "add_timer", agent: agent.id, timer }], `Add the timer “${timer.name}”.`)
      : editing && await w.propose([{ op: "modify_timer", agent: agent.id, id: editing.id, timer }], `Change the timer “${editing.name}”.`);
    if (ok) setEditing(null);
  };

  const columns = useMemo(() => [
    col.accessor("name", { header: "Timer", cell: (c) => <span className="ellip">{c.getValue()}</span> }),
    col.accessor((t) => t.spec.interval_ms, {
      id: "interval", header: "Interval", meta: { width: "28%" },
      cell: (c) => <span className="ellip">{c.row.original.interval}{c.row.original.spec.repeating && <span className="dim"> · repeats</span>}</span>,
    }),
    col.accessor("state", { header: "Status", meta: { width: 90, hideBelow: 380 }, cell: (c) => <span className={cx(c.getValue() === "stopped" && "dim")}>{STATE[c.getValue()]}</span> }),
    col.accessor(lines, { id: "lines", header: "Lines", meta: { width: 58, align: "right" }, cell: (c) => c.getValue() || <span className="dim">—</span> }),
  ], []);

  const detail = editing ? (
    <TimerEditor key={editing === "new" ? "new" : editing.id} t={editing === "new" ? null : editing} busy={w.busy}
      taken={timers.filter((x) => editing === "new" || x.id !== editing.id).map((x) => x.name.trim().toLowerCase())}
      onCancel={() => setEditing(null)} onSave={save} />
  ) : sel && (
    <DetailPane icon={<TimerIcon size={14} strokeWidth={1.8} />} title={sel.name} tags={<span className="dim mono small">#{sel.id}</span>}
      actions={<>
        <IconAct label="Edit" why={w.why} disabled={w.busy} onClick={() => setEditing(sel)}><EditIcon /></IconAct>
        <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(sel)}><RemoveIcon /></IconAct>
      </>}>
      <dl className="ag-dl">
        <dt>Interval</dt><dd>{sel.interval}{sel.spec.repeating && <span className="dim"> · starts over each time it runs out</span>}</dd>
        <dt>Status</dt><dd>{STATE[sel.state]} <span className="dim">when last read; pick it again to update</span></dd>
        <dt>Run it</dt>
        <dd className="ag-row">
          {ACTIONS.map((a) => (
            <Tip key={a.command} text={w.why ?? a.does}>
              <span><button type="button" className="act small" disabled={!!w.why || sending || !a.when(sel.state)} onClick={() => void act(sel, a.command)}>{a.label}</button></span>
            </Tip>
          ))}
          {error && <span className="ag-problem">{error}</span>}
        </dd>
      </dl>
      <h4 className="ag-h ag-pad">Programming</h4>
      <dl className="ag-dl">
        {sel.events.map((e) => [
          <dt key={`${e.event}t`}>{e.name}</dt>,
          <dd key={e.event}><ProgramLink lines={e.programming.length} onClick={() => shell.program({ device: agent.id, event: e.event })} /></dd>,
        ])}
      </dl>
    </DetailPane>
  );

  return (
    <AgentSplit id="timer" detail={detail} bar={<>
      <span className="dim small">{plural(timers.length, "timer")}</span>
      <span className="spread" />
      <Tip text={w.why ?? "Add a timer"}>
        <span><button className="act small primary" disabled={!w.can} onClick={() => { setPicked(null); setEditing("new"); }}><Plus size={13} strokeWidth={2} />Add</button></span>
      </Tip>
    </>}>
      <DataTable data={timers} columns={columns} rowId={(t) => String(t.id)} label="Timers" sort={[{ id: "name", desc: false }]}
        selected={sel ? String(sel.id) : null} onSelect={(t) => { setPicked(t.id); if (!editing) reload(); setError(null); if (editing !== "new" && editing?.id !== t.id) setEditing(null); }}
        onActivate={(t) => { if (w.can) setEditing(t); }}
        empty={<p className="empty">No timers set up.</p>} />
    </AgentSplit>
  );
}

function TimerEditor({ t, taken, busy, onCancel, onSave }: {
  t: TimerView | null; taken: string[]; busy: boolean; onCancel: () => void; onSave: (s: TimerSpec) => void;
}) {
  const [name, setName] = useState(t?.spec.name ?? "");
  const [repeating, setRepeating] = useState(t?.spec.repeating ?? false);
  const at = t?.spec.interval_ms ?? 300_000;
  const was = [Math.floor(at / 3_600_000), Math.floor(at / 60_000) % 60, Math.floor(at / 1000) % 60];
  const [hms, setHms] = useState(was);
  // Left alone, an interval keeps the part of a second these fields don't show.
  const interval_ms = hms.every((v, i) => v === was[i]) ? at : (hms[0] * 3600 + hms[1] * 60 + hms[2]) * 1000;
  const problem = !name.trim() ? "Give it a name." : taken.includes(name.trim().toLowerCase()) ? "Another timer has that name."
    : hms[0] > 999 ? "Use fewer hours." : interval_ms < 1000 ? "It runs for at least 1 second." : null;
  return (
    <EditorCard icon={<TimerIcon size={15} strokeWidth={1.8} />} title={t ? `Edit “${t.name}”` : "New timer"} problem={problem} busy={busy}
      saveLabel={t ? "Save changes" : "Add timer"} onCancel={onCancel} onSave={() => onSave({ name: name.trim(), interval_ms, repeating })}
      aside={<label className="ag-switch"><Switch checked={repeating} onCheckedChange={setRepeating} label="Repeating" /><span>Repeating</span></label>}>
      <label>Name</label>
      <input autoFocus value={name} placeholder="e.g. Fan off" onChange={(e) => setName(e.target.value)} />
      <label>Interval</label>
      <div className="ag-row">
        {["hours", "minutes", "seconds"].map((unit, i) => (
          <span key={unit} className="ag-row">
            <input className="narrow" type="number" min={0} max={i ? 59 : 999} value={hms[i]} aria-label={unit}
              onChange={(e) => setHms(hms.map((v, j) => (j === i ? Math.max(0, Math.floor(Number(e.target.value)) || 0) : v)))} />
            <span className="dim small">{unit}</span>
          </span>
        ))}
      </div>
    </EditorCard>
  );
}
