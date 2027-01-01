import { ClipboardCheck, FileText, Printer } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type DoctorStatus, type HandoverCheck, type HandoverFinding, type HandoverResult } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickSavePath } from "../../lib/files";
import { INSPECTOR_TABS, type InspectorTab, type Shell, type View } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";
import { PrintCopy, ReportView } from "../reports/ReportView";

const WORD: Record<DoctorStatus, string> = { pass: "Pass", warn: "Warning", fail: "Problem", skip: "Not checked" };
const VIEWS: View[] = ["design", "network", "system", "programming", "drivers", "backups", "reports", "settings"];
const fileSafe = (s: string) => s.replace(/[\\/:*?"<>|]+/g, "_").trim();
/** Findings shown under a check before "Show all". */
const SHOWN = 8;

/** Open where a finding is fixed: the item in Design, the event in Programming, or a page. */
export function followJump(shell: Shell, f: HandoverFinding) {
  const j = f.jump;
  if (!j) return;
  if (j.event) {
    shell.program(j.event);
  } else if (j.item != null) {
    shell.select(j.item);
    if (j.tab && (INSPECTOR_TABS as readonly string[]).includes(j.tab)) shell.setInspectorTab(j.tab as InspectorTab);
    shell.go("design");
  } else if ((VIEWS as string[]).includes(j.view)) {
    shell.go(j.view as View);
  }
}

/** What is left to finish in the project before it is handed over, each finding with where to
 *  fix it. The project, not the controller: that is Doctor's. Reads only; a fix is approved. */
export function ProjectCheck({ shell }: { shell: Shell }) {
  const [res, setRes] = useState<HandoverResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setRes(await api.handoverCheck());
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  // Again whenever the project changes (a fix approved here or anywhere else).
  useEffect(() => { void run(); }, [shell.director?.id, shell.rev]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => { document.title = "openComposer"; }, []);

  const save = async () => {
    if (!res) return;
    const path = await pickSavePath("Save the project check", `${fileSafe(`${res.report.subject} handover check`)}.md`, ["md", "csv", "json"]);
    if (!path) return;
    const lower = path.toLowerCase();
    try {
      await api.handoverExport(path, lower.endsWith(".json") ? "json" : lower.endsWith(".csv") ? "csv" : "markdown");
      toast.success("Saved the report", { description: path });
    } catch (e) {
      toast.error(errText(e));
    }
  };
  const print = async () => {
    if (!res) return;
    document.title = `${res.report.subject} ${res.report.title}`;
    try {
      await api.printWindow();
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const found = res?.checks.reduce((n, c) => n + c.findings.length, 0) ?? 0;
  const passed = res?.checks.filter((c) => c.status === "pass").length ?? 0;

  return (
    <div className="doc">
      <div className="filters flush">
        <button className="act primary" onClick={run} disabled={busy}>{busy ? <Spinner /> : <ClipboardCheck size={14} strokeWidth={1.8} />}Check the project</button>
        {res && (
          <span className="small">
            <b className={cx("doc-word", res.overall)}>{WORD[res.overall]}</b>
            {" "}{found ? `${plural(found, "thing")} to finish` : "Nothing to finish"} · {passed} of {res.checks.length} checks passed · {new Date(res.ran_at).toLocaleTimeString()}
          </span>
        )}
        <span className="grow" />
        <button className="act" disabled={!res} onClick={save}><FileText size={14} strokeWidth={1.8} />Save report…</button>
        <Tip text="Opens the print dialog: choose a printer, or Save as PDF">
          <button className="act" disabled={!res} onClick={print}><Printer size={14} strokeWidth={1.8} />Print…</button>
        </Tip>
      </div>
      <p className="hint flush">What is left to finish in the project before you hand it over. The controller's own health is in Doctor. Nothing changes until you approve a fix.</p>
      {error && !res && <Failure error={error} retry={run} />}
      {!res && !error && <Loading what="Checking the project" />}
      {res && (
        <ul className="doc-list">
          {res.checks.map((c) => <CheckRow key={c.id} c={c} shell={shell} />)}
        </ul>
      )}
      {res && <PrintCopy><ReportView report={res.report} /></PrintCopy>}
    </div>
  );
}

function CheckRow({ c, shell }: { c: HandoverCheck; shell: Shell }) {
  const [all, setAll] = useState(false);
  const shown = all ? c.findings : c.findings.slice(0, SHOWN);
  const fix = async (f: HandoverFinding) => {
    if (f.op) await shell.propose([f.op], f.text);
  };
  return (
    <li className="doc-check">
      <span className={cx("doc-mark", c.status)} aria-hidden />
      <div className="doc-text">
        <div className="doc-title"><b>{c.title}</b><span className={cx("doc-word", c.status)}>{WORD[c.status]}</span></div>
        <p>{c.summary}</p>
        {!c.findings.length && c.detail.length > 0 && <ul className="doc-detail">{c.detail.map((d, i) => <li key={i}>{d}</li>)}</ul>}
        {c.findings.length > 0 && (
          <ul className="hc-findings">
            {shown.map((f) => (
              <li key={f.key}>
                <span className="hc-text">{f.text}</span>
                {f.op && <button className="act small" disabled={!shell.writable} onClick={() => void fix(f)}>Delete…</button>}
                {f.jump && <button className="act small" onClick={() => followJump(shell, f)}>{f.jump.label}</button>}
              </li>
            ))}
          </ul>
        )}
        {c.findings.length > SHOWN && (
          <button className="link small" onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${c.findings.length}`}</button>
        )}
      </div>
    </li>
  );
}
