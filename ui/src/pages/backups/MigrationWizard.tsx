import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, ArrowRight, Check, Circle, Info, Minus, MoveRight, Printer, Undo2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type MigrationArgs, type MigrationOutcome, type MigrationPlanResult, type MigrationResult, type PortMove } from "../../api";
import { useDialog } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, plural, useBackendEvent } from "../../lib/ui";
import { PrintCopy, ReportView } from "../reports/ReportView";

/** Controller models a project can move to, by driver file. Used when the target can't say
 *  which it is (a Virtual Director has none). */
const MODELS = [
  ["control4_core5.c4i", "CORE 5"], ["control4_core3.c4i", "CORE 3"], ["control4_core1.c4i", "CORE 1"], ["control4_corelite.c4i", "CORE Lite"],
  ["control4_ea5.c4i", "EA-5"], ["control4_ea3.c4i", "EA-3"], ["control4_ea1.c4i", "EA-1"], ["control4_ca10.c4i", "CA-10"], ["control4_ca1.c4i", "CA-1"],
] as const;

const STATUS: Record<PortMove["status"], [string, string]> = {
  same: ["same", "on"], moved: ["moved", "accent"], check: ["check", "warn"], reassign: ["reassign", "bad"],
};

type Stage = "choose" | "plan" | "run" | "done";

/** Move a project to another controller, for an upgrade or a replacement: pick the source and
 *  the target, read the plan (nothing is written), then one approval covers the whole move.
 *  Progress shows step by step; the summary prints, and "Undo the move" loads the target's
 *  backup taken first. */
export function MigrationWizard({ shell, sources, source: initialSource, onClose }: {
  shell: Shell;
  sources: { value: string; label: string }[];
  source?: string;
  onClose: () => void;
}) {
  const [stage, setStage] = useState<Stage>("choose");
  const [source, setSource] = useState(initialSource ?? "live");
  const [target, setTarget] = useState("");
  const [model, setModel] = useState("");
  const [modelFile, setModelFile] = useState("");
  const [ports, setPorts] = useState<Record<number, number | null>>({});
  const [confirmName, setConfirmName] = useState("");
  const [result, setResult] = useState<MigrationResult | null>(null);
  const directors = shell.status.config.directors;
  const sourceDirector = source === "live" ? shell.director?.id : source.startsWith("live:") ? source.slice(5) : null;
  const targets = directors.filter((d) => d.id !== sourceDirector).map((d) => ({ value: d.id, label: `${d.name} (${d.host})` }));
  const args: MigrationArgs = useMemo(() => ({
    source, target, ports, target_model: model || null, model_file: modelFile.trim() || null,
  }), [source, target, ports, model, modelFile]);

  return (
    <Dialog.Root open onOpenChange={(o) => !o && stage !== "run" && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg swap migrate" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title"><MoveRight size={16} strokeWidth={1.8} />Move a project to another controller</Dialog.Title>
          {stage === "choose" && (
            <>
              <p className="dlg-desc">
                For a controller upgrade or a replacement. You'll see the whole plan first: the OS check, where every
                wired port goes, what gets uploaded, and what has to be done by hand. Nothing is written until you approve it.
              </p>
              <div className="mig-pick">
                <label>Project<Select value={source} onValueChange={setSource} options={sources} label="Project to move" /></label>
                <ArrowRight size={14} strokeWidth={1.8} className="dim" />
                <label>Move it to<Select value={target} onValueChange={setTarget} options={targets} label="Controller to move it to" placeholder="Choose a Director…" /></label>
              </div>
              {!targets.length && <p className="dim">Add the new controller in Directors first (Network lists the controllers found on the network).</p>}
              <div className="dlg-row">
                <button className="act" onClick={onClose}>Cancel</button>
                <button className="act primary" disabled={!target} onClick={() => setStage("plan")}>Plan the move</button>
              </div>
            </>
          )}
          {stage === "plan" && (
            <PlanStep
              shell={shell} args={args} confirmName={confirmName} setConfirmName={setConfirmName}
              model={model} setModel={setModel} modelFile={modelFile} setModelFile={setModelFile}
              setPort={(from, to) => setPorts((p) => ({ ...p, [from]: to }))}
              onBack={() => setStage("choose")}
              onApply={() => setStage("run")}
            />
          )}
          {stage === "run" && (
            <RunStep shell={shell} args={{ ...args, confirm: confirmName || null }}
              onDone={(r) => { setResult(r); setStage("done"); }} onFailed={() => setStage("plan")} />
          )}
          {stage === "done" && result && <DoneStep shell={shell} result={result} onClose={onClose} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function PlanStep({ shell, args, confirmName, setConfirmName, model, setModel, modelFile, setModelFile, setPort, onBack, onApply }: {
  shell: Shell;
  args: MigrationArgs;
  confirmName: string;
  setConfirmName: (v: string) => void;
  model: string;
  setModel: (v: string) => void;
  modelFile: string;
  setModelFile: (v: string) => void;
  setPort: (from: number, to: number | null) => void;
  onBack: () => void;
  onApply: () => void;
}) {
  const [r, setR] = useState<MigrationPlanResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let live = true;
    setLoading(true);
    // Typing a file path re-plans only once it settles.
    const t = setTimeout(() => {
      api.planMigration(args).then((x) => { if (live) { setR(x); setError(null); } }, (e) => live && setError(errText(e))).finally(() => live && setLoading(false));
    }, 250);
    return () => { live = false; clearTimeout(t); };
  }, [args]);

  if (error) return (<><p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{error}</p><div className="dlg-row"><button className="act" onClick={onBack}>Back</button></div></>);
  if (!r) return <p className="ac-line dim"><Spinner />Reading both controllers…</p>;
  const plan = r.plan;
  const saved = shell.status.config.directors.find((d) => d.id === args.target);
  const readOnly = saved?.mode === "read_only";
  const confirmed = !plan.confirm_name || confirmName.trim() === plan.confirm_name;
  const left = plan.ports.filter((p) => p.status === "reassign").length;
  const uploads = plan.drivers.filter((d) => d.state !== "on_target");
  const channels = plan.channels.reduce((n, c) => n + c.channels.length, 0);

  return (
    <>
      <div className="swap-pair">
        <span>{plan.source_project}</span><span className="dim">{plan.source_label}</span>
        <ArrowRight size={14} strokeWidth={1.8} />
        <span>{plan.target.name}</span>{loading && <Spinner />}
      </div>

      {plan.refused && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{plan.refused}</p>}

      <section className="swap-sec">
        <h4>OS <span className="dim">{plan.os.from || "unknown"} → {plan.os.to || "unknown"}{plan.os.verdict === "same" ? " · same version" : plan.os.verdict === "upgrade" ? " · upgrade" : ""}</span></h4>
        {plan.os.notes.length > 0 && <ul className="swap-notes">{plan.os.notes.map((n) => <li key={n}><Info size={12} strokeWidth={1.8} />{n}</li>)}</ul>}
      </section>

      {plan.warnings.length > 0 && (
        <section className="swap-sec warn">
          <ul className="swap-notes">{plan.warnings.map((w) => <li key={w}><AlertTriangle size={12} strokeWidth={1.8} />{w}</li>)}</ul>
        </section>
      )}

      <section className="swap-sec">
        <h4>Controller</h4>
        {plan.controller
          ? <p className="mig-line">{plan.controller.name}: <b>{plan.controller.from_model}</b> becomes <b>{plan.controller.to_model}</b>
              <span className="dim"> · ports from {r.models_from.old ?? "the old driver"} and {r.models_from.new ?? "the new driver"}</span></p>
          : <p className="mig-line dim">The project keeps its controller model{plan.target.model ? "" : " until you choose the new one"}.</p>}
        {(!plan.target.model || !plan.controller || model) && (
          <div className="mig-model">
            <label>New controller model
              <Select value={model} onValueChange={setModel} label="New controller model" placeholder="Choose the model…"
                options={MODELS.map(([value, label]) => ({ value, label: `${label} (${value})` }))} />
            </label>
            <label>Its driver file on this computer, if the controller can't hand it over
              <input className="dlg-input" value={modelFile} onChange={(e) => setModelFile(e.target.value)} placeholder="/path/to/control4_ea5.c4i" spellCheck={false} />
            </label>
          </div>
        )}
      </section>

      {plan.ports.length > 0 && (
        <section className="swap-sec">
          <h4>Ports <span className="dim">{plan.ports.length - left} move{left ? ` · ${left} to reassign` : ""}</span></h4>
          <div className="swap-map">
            {plan.ports.map((m) => <PortRow key={`${m.kind}:${m.from_id}`} m={m} onChoose={(to) => setPort(m.from_id, to)} />)}
          </div>
        </section>
      )}

      {plan.rebinds.length > 0 && (
        <section className="swap-sec">
          <h4>Identities and addresses</h4>
          <ul className="swap-list">
            {plan.rebinds.map((b, i) => <li key={i}>{b.name}, {b.what}: <span className="mono">{b.to}</span>{!b.automatic && <span className="dim"> (to do)</span>}</li>)}
          </ul>
        </section>
      )}

      {(uploads.length > 0 || channels > 0) && (
        <section className="swap-sec">
          <h4>Copied over</h4>
          <ul className="swap-list">
            {uploads.map((d) => <li key={d.filename}><span className="mono">{d.filename}</span> ({plural(d.devices, "device")}): {d.state === "upload" ? `uploaded from ${d.from}` : <b className="warn">no copy found</b>}</li>)}
            {plan.channels.map((c) => <li key={c.device}>{c.name}: {plural(c.channels.length, "channel")}</li>)}
          </ul>
        </section>
      )}

      <section className="swap-sec">
        <h4>Still to do by hand</h4>
        <ul className="mig-checks">
          {plan.checklist.map((c) => (
            <li key={c.key}><b>{c.title}</b>{c.untested && <span className="tag warn">untested</span>}<span>{c.detail}</span><span className="dim">{c.todo}</span></li>
          ))}
        </ul>
      </section>

      <section className="swap-sec">
        <h4>Steps</h4>
        <ol className="swap-list">{plan.steps.map((s) => <li key={s.kind}>{s.title}</li>)}</ol>
      </section>

      {readOnly && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{saved?.name} is read-only in openComposer; switch it to approve each write in Directors to move a project onto it.</p>}
      {plan.confirm_name && !plan.refused && (
        <label className="mig-confirm">Type <b>{plan.confirm_name}</b> to replace its project (it's backed up first)
          <input className="dlg-input" value={confirmName} onChange={(e) => setConfirmName(e.target.value)} autoComplete="off" spellCheck={false} />
        </label>
      )}

      <div className="dlg-row">
        <button className="act" onClick={onBack}>Back</button>
        <button className="act danger" disabled={loading || !!plan.refused || readOnly || !confirmed} onClick={onApply}>
          <Check size={14} strokeWidth={1.8} />Move the project…
        </button>
      </div>
    </>
  );
}

function PortRow({ m, onChoose }: { m: PortMove; onChoose: (to: number | null) => void }) {
  const [label, tone] = STATUS[m.status];
  return (
    <div className={cx("swap-row", !m.to_id && "left")}>
      <div className="swap-from">
        <span className="swap-name">{m.kind} · {m.from_name}</span>
        <span className="dim">{m.links.join(", ")}</span>
      </div>
      <ArrowRight size={13} strokeWidth={1.8} className="dim" />
      <div className="swap-to">
        <select value={m.to_id ?? ""} onChange={(e) => onChoose(e.target.value === "" ? null : Number(e.target.value))} aria-label={`New port for ${m.from_name}`}>
          <option value="">Leave on the old controller</option>
          {m.options.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
        </select>
        <span className="swap-why">
          <span className={cx("swap-conf", tone)}>{label}</span>
          <span className="dim">{m.suggestion && !m.to_id ? `suggested: ${m.suggestion.name}` : m.reason}</span>
        </span>
      </div>
      {!m.to_id && <X size={13} strokeWidth={1.8} className="swap-x" aria-hidden />}
    </div>
  );
}

const ICON = { pending: Circle, running: null, done: Check, failed: X, skipped: Minus } as const;

function RunStep({ shell, args, onDone, onFailed }: { shell: Shell; args: MigrationArgs; onDone: (r: MigrationResult) => void; onFailed: () => void }) {
  const [outcome, setOutcome] = useState<MigrationOutcome | null>(null);
  useBackendEvent("migration", (p) => { if (p.director === args.target) setOutcome(p.outcome); });
  useEffect(() => {
    let live = true;
    // The card that approves the whole move is where it's decided; show it.
    shell.openApprovals();
    api.applyMigration(args).then((r) => live && onDone(r), (e) => { if (live) { toast.error(errText(e)); onFailed(); } });
    return () => { live = false; };
    // Runs once: the move must not start twice.
  }, []);
  return (
    <>
      <p className="dlg-desc">Approve the move on its card. Then each step runs in turn; the move stops at the first one that fails.</p>
      {!outcome ? <p className="ac-line dim"><Spinner />Backing up the new controller first…</p> : <Steps outcome={outcome} />}
    </>
  );
}

function Steps({ outcome }: { outcome: MigrationOutcome }) {
  return (
    <ol className="mig-steps">
      {outcome.steps.map((s) => {
        const Icon = ICON[s.status];
        return (
          <li key={s.kind} className={s.status}>
            {Icon ? <Icon size={13} strokeWidth={2} /> : <Spinner />}
            <span>{s.title}</span>
            {s.detail && <span className="dim">{s.detail}</span>}
          </li>
        );
      })}
    </ol>
  );
}

function DoneStep({ shell, result, onClose }: { shell: Shell; result: MigrationResult; onClose: () => void }) {
  const { confirm } = useDialog();
  const [undoing, setUndoing] = useState(false);
  const o = result.outcome;
  const failed = o.steps.find((s) => s.status === "failed");
  const print = async () => {
    document.title = `${result.report.subject} ${result.report.title}`;
    try {
      await api.printWindow();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      document.title = "openComposer";
    }
  };
  const undo = async () => {
    const u = result.undo;
    if (!u) return;
    const ok = await confirm({
      title: `Undo the move on ${result.plan.target.name}?`,
      description: `This loads ${u.backup}, the backup taken before the move, back onto ${result.plan.target.name}. You'll review it on an approval card first.`,
      confirmLabel: "Propose", danger: true,
    });
    if (!ok) return;
    setUndoing(true);
    shell.openApprovals();
    try {
      const r = await api.loadBackup(u.backup, "Undo the project move.", u.director);
      if (r.status === "applied") toast.success("Moved back: the new controller has its old project again");
      else toast.message(r.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setUndoing(false);
    }
  };
  return (
    <>
      {failed
        ? <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />Stopped at “{failed.title}”: {failed.detail}</p>
        : <p className="mig-line"><Check size={14} strokeWidth={1.8} className="on" /> The project is on {result.plan.target.name}. Work through “Still to do” below.</p>}
      <Steps outcome={o} />
      <div className="report-sheet paper-tones mig-report"><ReportView report={result.report} /></div>
      <PrintCopy><ReportView report={result.report} /></PrintCopy>
      <div className="dlg-row">
        {result.undo && <button className="act danger" disabled={undoing} onClick={undo}>{undoing ? <Spinner /> : <Undo2 size={14} strokeWidth={1.8} />}Undo the move…</button>}
        <span className="grow" />
        <button className="act" onClick={print}><Printer size={14} strokeWidth={1.8} />Print or save as PDF…</button>
        <button className="act primary" onClick={onClose}>Close</button>
      </div>
    </>
  );
}
