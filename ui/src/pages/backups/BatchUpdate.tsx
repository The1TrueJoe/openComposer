/** A batch driver update, start to end: the whole list first (each driver's current and new
 *  version, the devices it moves, and what is flagged: a Director restart, a newer OS needed, a
 *  forced overwrite), then one approval card for the batch with a restore point before it, then
 *  per driver what went and what didn't. Risky rows start unticked. */

import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, Download, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, type BatchReportRow, type BatchRow, type UpdateDriversOutcome, type UpdateDriversPreview } from "../../api";
import { Spinner } from "../../components/controls";
import { ServiceNote } from "../../components/ServiceStatus";
import { cx } from "../../lib/ui";

/** How long to wait, after the approval, for devices to report the new versions. */
const WAIT_SECS = 120;

const STATUS: Record<BatchReportRow["status"], string> = {
  updated: "Updated", waiting: "Waiting", failed: "Failed", not_sent: "Not sent", skipped: "Skipped",
};

export function BatchUpdate({ picks, onClose, onDone }: {
  picks: { filename: string; from: string }[];
  onClose: () => void;
  onDone: () => void;
}) {
  const [preview, setPreview] = useState<UpdateDriversPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [on, setOn] = useState<Set<string>>(new Set());
  const [sending, setSending] = useState(false);
  const [result, setResult] = useState<UpdateDriversOutcome | null>(null);
  // Whether the dialog is still up when the batch finishes (it can be closed while it waits).
  const open = useRef(true);

  useEffect(() => {
    api.previewDriverUpdates(picks).then((p) => {
      setPreview(p);
      setOn(new Set(p.drivers.filter((r) => !r.flags.some((f) => f.risky)).map((r) => r.filename)));
    }, (e) => setError(errText(e)));
  }, []);

  const chosen = useMemo(() => (preview?.drivers ?? []).filter((r) => on.has(r.filename)), [preview, on]);
  const toggle = (r: BatchRow) => setOn((s) => {
    const n = new Set(s);
    if (n.has(r.filename)) n.delete(r.filename); else n.add(r.filename);
    return n;
  });

  const send = async () => {
    setSending(true);
    try {
      const o = await api.updateDrivers(chosen.map((r) => ({ filename: r.filename, from: r.from })), undefined, WAIT_SECS);
      setResult(o);
      onDone();
      // Closed while waiting: say how it went here instead.
      if (!open.current) summarize(o);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setSending(false);
    }
  };

  const close = () => {
    open.current = false;
    onClose();
  };

  return (
    <Dialog.Root open onOpenChange={(o) => !o && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg batch" aria-describedby={undefined}>
          <div className="dd-new-head">
            <Dialog.Title className="dlg-title">{result ? "Driver update results" : `Update ${picks.length} driver${picks.length === 1 ? "" : "s"}`}</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <ServiceNote area="drivers" again={error} />
          {error && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{error}</p>}
          {!preview && !error && <p className="dlg-desc"><Spinner /> Fetching each new file and asking the controller's Driver Update agent about it. Nothing changes yet.</p>}
          {preview && !result && <Review preview={preview} on={on} toggle={toggle} />}
          {result && <Report result={result} />}
          {preview && !result && (
            <>
              <p className="dlg-desc">
                {sending
                  ? "Approve the batch on its card. A restore point is saved before anything changes; then this waits up to two minutes for the devices to report their new versions."
                  : "The ticked drivers go on one approval card. A restore point is saved before anything changes, and a driver that fails doesn't stop the rest."}
              </p>
              <div className="dlg-row">
                <button className="act" onClick={close}>{sending ? "Close, keep going" : "Cancel"}</button>
                <button className="act primary" disabled={!chosen.length || sending} onClick={send}>
                  {sending ? <Spinner /> : <Download size={14} strokeWidth={1.8} />}Send {chosen.length} for approval
                </button>
              </div>
            </>
          )}
          {result && <div className="dlg-row"><button className="act primary" onClick={close}>Done</button></div>}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Review({ preview, on, toggle }: { preview: UpdateDriversPreview; on: Set<string>; toggle: (r: BatchRow) => void }) {
  const rows = preview.drivers;
  return (
    <>
      <p className="dlg-desc">
        {rows.length} can be updated{preview.risky ? `; ${preview.risky} flagged risky and left unticked` : ""}
        {preview.restart ? ". Some need a Director restart, so every device drops off for a minute or so" : ""}.
      </p>
      {rows.length > 0 && (
        <div className="batch-body">
          <table className="grid-table sticky">
            <thead><tr><th style={{ width: 28 }} /><th>Driver</th><th>Now</th><th>New</th><th>Devices</th><th>Look at</th></tr></thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.filename} className={cx("pick", on.has(r.filename) && "on")} onClick={() => toggle(r)}>
                  <td><input type="checkbox" aria-label={`Update ${r.name}`} checked={on.has(r.filename)} onChange={() => toggle(r)} onClick={(e) => e.stopPropagation()} /></td>
                  <td><b>{r.name}</b><div className="dim mono small">{r.filename}</div><div className="dim small">{r.source}</div></td>
                  <td className="mono">{r.current ?? "n/a"}</td>
                  <td className="mono">{r.new_version || "n/a"}</td>
                  <td>
                    {r.devices.length}
                    {r.devices.length > 0 && (
                      <div className="batch-devices">{r.devices.slice(0, 4).map((d) => d.room ? `${d.name} (${d.room})` : d.name).join(", ")}{r.devices.length > 4 ? `, and ${r.devices.length - 4} more` : ""}</div>
                    )}
                  </td>
                  <td>
                    {r.flags.length ? (
                      <div className="batch-flags">
                        {r.flags.map((f) => <span key={f.kind} className={cx(f.risky && "risky")}>{f.risky ? "Risky: " : ""}{f.message}</span>)}
                      </div>
                    ) : <span className="dim small">Nothing</span>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {preview.skipped.length > 0 && (
        <div className="batch-flags">
          <b className="small">Left out</b>
          {preview.skipped.map((s) => <span key={s.filename} className="dim"><span className="mono">{s.filename}</span>: {s.message}</span>)}
        </div>
      )}
    </>
  );
}

function Report({ result }: { result: UpdateDriversOutcome }) {
  const rows = result.report ?? [];
  return (
    <>
      <p className="dlg-desc">{result.message}{result.restore_point ? " A restore point was saved first." : ""}</p>
      {rows.length > 0 && (
        <div className="batch-body">
          <table className="grid-table sticky">
            <thead><tr><th>Driver</th><th>Version</th><th>Result</th></tr></thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.filename}>
                  <td><b>{r.name ?? r.filename}</b><div className="dim mono small">{r.filename}</div></td>
                  <td className="mono">{r.to_version ? `${r.from_version ?? "?"} to ${r.to_version}` : "n/a"}</td>
                  <td><span className={cx("batch-status", r.status)}>{STATUS[r.status]}</span> <span className="dim small">{r.message}</span></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {result.note && <p className="dlg-desc">{result.note}</p>}
    </>
  );
}

/** The outcome as toasts, for a batch whose dialog was closed while it ran. */
function summarize(o: UpdateDriversOutcome) {
  const rows = o.report ?? [];
  const n = (s: BatchReportRow["status"]) => rows.filter((r) => r.status === s).length;
  const text = `${n("updated")} updated, ${n("waiting")} still waiting, ${n("failed")} failed, ${n("skipped")} skipped`;
  if (n("failed")) toast.warning("Driver updates finished with failures", { description: text, duration: 12_000 });
  else if (o.status === "applied") toast.success("Driver updates sent", { description: text });
  else toast.message(o.message);
}
