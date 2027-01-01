import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, ArrowRight, Check, GitBranch, Info } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type RepointCandidate, type RepointPlan } from "../../api";
import { Spinner } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";

/** Move every programming line that acts on one device onto another device of the same type
 *  (same driver, or the same proxy), so its commands and tests still fit. One approval; each
 *  line changes in place and undo puts them all back. Not the driver swap, which moves wiring
 *  and settings between different drivers. */
export function RepointDialog({ shell, device, onClose }: { shell: Shell; device: { id: number; name: string }; onClose: () => void }) {
  const [candidates, setCandidates] = useState<RepointCandidate[] | null>(null);
  const [to, setTo] = useState<number | null>(null);
  const [plan, setPlan] = useState<RepointPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    api.repointCandidates(device.id).then((r) => {
      if (!live) return;
      setCandidates(r.candidates);
      setTo(r.candidates[0]?.id ?? null);
    }, (e) => live && setError(errText(e)));
    return () => { live = false; };
  }, [device.id]);

  useEffect(() => {
    if (to == null) return;
    let live = true;
    setPlan(null);
    api.planRepoint(device.id, to).then((p) => { if (live) { setPlan(p); setError(null); } }, (e) => live && setError(errText(e)));
    return () => { live = false; };
  }, [device.id, to]);

  const apply = async () => {
    if (to == null) return;
    setBusy(true);
    // The card is where it's decided; show it.
    shell.openApprovals();
    try {
      const o = await api.repointProgramming(device.id, to);
      if (o.status === "applied") {
        toast.success(`Re-pointed: ${plural(o.changes.length, "line")} now use “${plan?.to_name}”`);
        onClose();
      } else {
        toast.message(o.message);
      }
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg swap repoint" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title"><GitBranch size={16} strokeWidth={1.8} />Re-point programming from “{device.name}”</Dialog.Title>
          <p className="dlg-desc">
            Every line that acts on “{device.name}” moves to the device you pick: its commands, its If and While tests and its
            variables. Only devices of the same type are offered, so each line still fits. Nothing changes until you approve.
          </p>
          {candidates == null && !error && <p className="ac-line dim"><Spinner />Finding devices of the same type…</p>}
          {candidates != null && !candidates.length && (
            <p className="ac-line dim">No other device in this project runs the same driver or proxy as “{device.name}”.</p>
          )}
          {candidates != null && candidates.length > 0 && (
            <label className="repoint-to">
              <span>Move to</span>
              <select className="dlg-input" value={to ?? ""} onChange={(e) => setTo(Number(e.target.value))} aria-label="Device the lines move to">
                {candidates.map((c) => (
                  <option key={c.id} value={c.id}>{c.name}{c.room ? ` · ${c.room}` : ""} ({c.same_driver ? c.driver : `same ${c.driver}`})</option>
                ))}
              </select>
            </label>
          )}
          {error && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{error}</p>}
          {to != null && !plan && !error && <p className="ac-line dim"><Spinner />Reading the programming…</p>}
          {plan && <Preview plan={plan} />}
          <div className="dlg-row">
            <button className="act" onClick={onClose}>Cancel</button>
            <button className="act primary" disabled={busy || !plan?.moved} onClick={apply}>
              {busy ? <><Spinner />Waiting for approval…</> : <><Check size={14} strokeWidth={1.8} />Propose {plural(plan?.moved ?? 0, "change")}</>}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Preview({ plan }: { plan: RepointPlan }) {
  return (
    <>
      <div className="swap-pair">
        <span>{plan.from_name}</span><ArrowRight size={14} strokeWidth={1.8} /><span>{plan.to_name}</span>
        <span className="dim repoint-count">{plural(plan.moved, "line")} move{plan.skipped ? ` · ${plan.skipped} stay` : ""}</span>
      </div>
      {plan.lines.length > 0 && (
        <div className="repoint-table" role="table" aria-label="Lines that change">
          <div className="repoint-row head" role="row">
            <span role="columnheader">Event</span><span role="columnheader">Now</span><span role="columnheader">Becomes</span>
          </div>
          {plan.lines.map((l) => (
            <div key={`${l.device}:${l.event}:${l.id}`} className={cx("repoint-row", l.skipped && "left")} role="row">
              <span role="cell" className="repoint-event"><b>{l.owner}</b><span className="dim">{l.event_name}</span></span>
              <span role="cell" className="repoint-line">{l.part && <span className="dim">AND/OR part: </span>}{l.before}</span>
              <span role="cell" className="repoint-line">
                {l.after != null ? l.after : <span className="repoint-why"><span className="swap-conf bad">stays</span>{l.skipped}</span>}
              </span>
            </div>
          ))}
        </div>
      )}
      {plan.notes.length > 0 && (
        <ul className="swap-notes">{plan.notes.map((n) => <li key={n}><Info size={12} strokeWidth={1.8} />{n}</li>)}</ul>
      )}
    </>
  );
}
