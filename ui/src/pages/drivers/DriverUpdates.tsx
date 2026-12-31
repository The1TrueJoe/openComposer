/** Drivers › Updates: every driver the project's devices run, checked against Control4's
 *  database and the Open C4 Drivers registry. Update all, or the ticked ones: the batch is shown
 *  first (versions, devices, what is flagged), then goes on one approval card, and each driver's
 *  result is reported (the controller's Driver Update agent applies them). */

import { CheckCheck, ExternalLink, RefreshCw, Download } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type DriverUpdate, type DriverUpdateCheck } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select, Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { ServiceNote } from "../../components/ServiceStatus";
import type { Shell } from "../../lib/shell";
import { ago, cx, useAsked } from "../../lib/ui";
import { toast } from "sonner";
import { BatchUpdate } from "./BatchUpdate";

const SOURCE = { control4: "Control4", openc4drivers: "Open C4 Drivers" } as const;

export function DriverUpdates({ shell }: { shell: Shell }) {
  const [check, setCheck] = useState<DriverUpdateCheck | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  // The drivers a batch was started with, while its dialog is up.
  const [batch, setBatch] = useState<{ filename: string; from: string }[] | null>(null);

  const run = async () => {
    setChecking(true);
    setError(null);
    try {
      const c = await api.checkDriverUpdates();
      setCheck(c);
      setPicked(new Set(c.updates.filter((u) => u.in_place).map((u) => u.filename)));
    } catch (e) {
      setError(errText(e));
    } finally {
      setChecking(false);
    }
  };
  // Check once when the tab opens, and again for another Director.
  useEffect(() => { void run(); }, [shell.director?.id]);

  const chosen = useMemo(() => (check?.updates ?? []).filter((u) => u.in_place && picked.has(u.filename)), [check, picked]);
  const why = shell.writable ? undefined : `${shell.director?.name ?? "This Director"} is read-only`;

  const inPlace = useMemo(() => (check?.updates ?? []).filter((u) => u.in_place), [check]);
  const pick = (list: DriverUpdate[]) => setBatch(list.map((u) => ({ filename: u.filename, from: u.from })));

  const toggle = (u: DriverUpdate) => setPicked((p) => {
    const n = new Set(p);
    if (n.has(u.filename)) n.delete(u.filename); else n.add(u.filename);
    return n;
  });

  const failed = check ? (Object.entries(check.sources) as [keyof typeof SOURCE, { error?: string }][]).filter(([, v]) => v.error) : [];

  return (
    <div className="panel">
      <Schedule shell={shell} />
      <div className="filters">
        <span className="dim small grow">
          {check ? `${check.checked} drivers checked: ${check.updates.length} with a newer version, ${check.up_to_date.length} up to date${check.unknown ? `, ${check.unknown} not in either database` : ""}.` : "Looks in Control4's driver database and the Open C4 Drivers registry."}
        </span>
        <button className="act" disabled={checking} onClick={run}>{checking ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Check again</button>
        <Tip text={why}>
          <span><button className="act" disabled={!!why || !!batch || !chosen.length} onClick={() => pick(chosen)}>
            <Download size={14} strokeWidth={1.8} />Update selected{chosen.length ? ` (${chosen.length})` : ""}
          </button></span>
        </Tip>
        <Tip text={why}>
          <span><button className="act primary" disabled={!!why || !!batch || !inPlace.length} onClick={() => pick(inPlace)}>
            <CheckCheck size={14} strokeWidth={1.8} />Update all{inPlace.length ? ` (${inPlace.length})` : ""}
          </button></span>
        </Tip>
      </div>
      <div className="panel-body">
        <ServiceNote area="drivers" again={error ?? check} />
        {error && <Failure error={error} retry={run} />}
        {!check && !error && <Loading what="Checking for driver updates" />}
        {failed.map(([k, v]) => <p key={k} className="hint pad warn">{SOURCE[k]}: {v.error}</p>)}
        {check && !check.updates.length && <p className="empty pad">Every driver is up to date.</p>}
        {check && check.updates.length > 0 && (
          <table className="grid-table sticky">
            <thead><tr><th style={{ width: 28 }} /><th>Driver</th><th>Installed</th><th>Newest</th><th>From</th><th>Devices</th></tr></thead>
            <tbody>
              {check.updates.map((u) => (
                <tr key={u.filename} className={cx(u.in_place && "pick", !u.in_place && "dimmed", picked.has(u.filename) && u.in_place && "on")}
                    onClick={() => u.in_place && toggle(u)}>
                  <td>
                    <Tip text={u.in_place ? undefined : "A .c4i driver can't be updated in place: add the new version and use Swap driver"}>
                      <input type="checkbox" aria-label={`Update ${u.name}`} checked={u.in_place && picked.has(u.filename)} disabled={!u.in_place}
                             onChange={() => toggle(u)} onClick={(e) => e.stopPropagation()} />
                    </Tip>
                  </td>
                  <td><b>{u.name}</b> <span className="dim mono small">{u.filename}</span></td>
                  <td className="mono">{u.current ?? "n/a"}</td>
                  <td className="mono">{u.latest}{u.release && <span className="dim"> ({u.release})</span>}</td>
                  <td>
                    {SOURCE[u.source]}
                    {u.notes_url && (
                      <button className="act small quiet" aria-label="Release notes" onClick={(e) => { e.stopPropagation(); void api.openUrl(u.notes_url!).catch(() => undefined); }}>
                        <ExternalLink size={11} strokeWidth={1.8} />
                      </button>
                    )}
                  </td>
                  <td>{u.devices.length}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {check && check.ambiguous.length > 0 && (
          <p className="hint pad dim small">Not checked in the registry, where more than one driver uses the name: <span className="mono">{check.ambiguous.join(", ")}</span>.</p>
        )}
        <p className="hint pad dim small">Updates go through the controller's Driver Update agent, as Composer's Update Driver does: it checks each file first, the whole batch is shown before it goes for approval, and a restore point is saved before anything changes.</p>
      </div>
      {batch && <BatchUpdate picks={batch} onClose={() => setBatch(null)} onDone={() => void run()} />}
    </div>
  );
}

const EVERY = [
  { value: "24", label: "every day" },
  { value: "168", label: "every week" },
  { value: "720", label: "every 30 days" },
];

/** Checking on a schedule: each connected Director's drivers, in Control4's database and the
 *  Open C4 Drivers registry, proposed in one approval (applied at once on a Director set to
 *  apply writes). */
function Schedule({ shell }: { shell: Shell }) {
  const saved = shell.status.config.driver_updates ?? { auto: false, every_hours: 24 };
  const [auto, askAuto] = useAsked(saved.auto);
  const [hours, askHours] = useAsked(saved.every_hours);
  const cfg = { ...saved, auto, every_hours: hours };
  const set = (a: boolean, h = hours) => {
    const save = () => api.setDriverAutoUpdate(a, h);
    const p = a !== auto ? askAuto(a, save) : askHours(h, save);
    void p.catch((e) => toast.error(errText(e)));
  };
  const every = EVERY.some((e) => e.value === String(cfg.every_hours)) ? EVERY : [...EVERY, { value: String(cfg.every_hours), label: `every ${cfg.every_hours} hours` }];
  return (
    <div className="filters du-schedule">
      <label className="inline-switch"><Switch checked={cfg.auto} onCheckedChange={(v) => set(v)} label="Check for driver updates on a schedule" />Check every connected Director on a schedule</label>
      <Select value={String(cfg.every_hours)} onValueChange={(v) => set(cfg.auto, Number(v))} options={every} label="How often" disabled={!cfg.auto} />
      {cfg.last_run && <span className="dim small">Last checked {ago(cfg.last_run)}</span>}
      <span className="dim small spread">Found updates go into one approval; a Director set to apply writes at once applies them.</span>
    </div>
  );
}
