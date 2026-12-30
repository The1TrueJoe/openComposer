import { ExternalLink, FileText, Printer, Stethoscope } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type DoctorCheck, type DoctorResult, type DoctorStatus } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickSavePath } from "../../lib/files";
import type { Shell, View } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";
import { PrintCopy, ReportView } from "../reports/ReportView";

const WORD: Record<DoctorStatus, string> = { pass: "Pass", warn: "Warning", fail: "Problem", skip: "Not checked" };
const VIEWS: View[] = ["design", "network", "system", "programming", "agent", "backups", "reports", "activity", "settings"];
const fileSafe = (s: string) => s.replace(/[\\/:*?"<>|]+/g, "_").trim();

/** Every health check in one go, each with what it found and where to fix it. Reads only. */
export function Doctor({ shell }: { shell: Shell }) {
  const [res, setRes] = useState<DoctorResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setRes(await api.doctor());
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { void run(); }, [shell.director?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => { document.title = "openComposer"; }, []);

  const fix = (c: DoctorCheck) => {
    const f = c.fix;
    if (!f) return;
    if (f.url) void api.openUrl(f.url);
    else if (f.view === "approvals") shell.openApprovals();
    else if (f.view && (VIEWS as string[]).includes(f.view)) shell.go(f.view as View);
  };
  const save = async () => {
    if (!res) return;
    const path = await pickSavePath("Save the doctor report", `${fileSafe(`${res.report.subject} doctor`)}.md`, ["md", "json"]);
    if (!path) return;
    try {
      await api.doctorExport(path, path.toLowerCase().endsWith(".json") ? "json" : "markdown");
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

  const counts = (s: DoctorStatus) => res?.checks.filter((c) => c.status === s).length ?? 0;

  return (
    <div className="doc">
      <div className="filters flush">
        <button className="act primary" onClick={run} disabled={busy}>{busy ? <Spinner /> : <Stethoscope size={14} strokeWidth={1.8} />}Run checks</button>
        {res && (
          <span className="small">
            <b className={cx("doc-word", res.overall)}>{WORD[res.overall]}</b>
            {" "}{counts("pass")} passed, {plural(counts("warn"), "warning")}, {plural(counts("fail"), "problem")}{counts("skip") ? `, ${counts("skip")} not checked` : ""} · {new Date(res.ran_at).toLocaleTimeString()}
          </span>
        )}
        <span className="grow" />
        <button className="act" disabled={!res} onClick={save}><FileText size={14} strokeWidth={1.8} />Save report…</button>
        <Tip text="Opens the print dialog: choose a printer, or Save as PDF">
          <button className="act" disabled={!res} onClick={print}><Printer size={14} strokeWidth={1.8} />Print…</button>
        </Tip>
      </div>
      <p className="hint flush">Each check only reads. Nothing is changed until you follow a fix and approve it there.</p>
      <DriverMemory key={shell.director?.id} />
      {error && !res && <Failure error={error} retry={run} />}
      {!res && !error && <Loading what="Running the checks" />}
      {res && (
        <ul className="doc-list">
          {res.checks.map((c) => (
            <li key={c.id} className="doc-check">
              <span className={cx("doc-mark", c.status)} aria-hidden />
              <div className="doc-text">
                <div className="doc-title"><b>{c.title}</b><span className={cx("doc-word", c.status)}>{WORD[c.status]}</span></div>
                <p>{c.summary}</p>
                {c.detail.length > 0 && <ul className="doc-detail">{c.detail.map((d, i) => <li key={i}>{d}</li>)}</ul>}
              </div>
              {c.fix && (
                <button className="act small" onClick={() => fix(c)}>{c.fix.url && <ExternalLink size={12} strokeWidth={1.8} />}{c.fix.label}</button>
              )}
            </li>
          ))}
        </ul>
      )}
      {res && <PrintCopy><ReportView report={res.report} /></PrintCopy>}
    </div>
  );
}

function DriverMemory() {
  const [data, setData] = useState<Awaited<ReturnType<typeof api.driverMemory>>>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [size, setSize] = useState(false);
  const run = async () => {
    setBusy(true);
    setError("");
    setData(undefined);
    try { setData(await api.driverMemory()); }
    catch (e) { setError(errText(e)); }
    finally { setBusy(false); }
  };
  const mb = (bytes: number) => (bytes / 1048576).toFixed(2) + " MiB";
  return <section>
    <button className="act" disabled={busy} onClick={run}>{busy ? "Reading controller logs…" : "Analyze driver memory"}</button>
    <p className="hint">Collects a log snapshot on demand. Three populated days of rising daily lows averaging at least 128 KiB/day suggest growth. A rising trend alone cannot prove a leak.</p>
    {error && <Failure error={error} retry={run} />}
    {data && <>
      <b>{data.drivers.filter(d => d.growing).length} of {data.drivers.length} drivers show sustained growth</b>
      <table className="grid-table"><thead><tr><th>Driver</th><th><button className="act small" onClick={() => setSize(true)}>Last sample</button></th>
        <th>Daily lows</th><th><button className="act small" onClick={() => setSize(false)}>Growth/day</button></th><th>Assessment</th></tr></thead>
        <tbody>{[...data.drivers].sort((a,b) => size ? b.bytes - a.bytes : 0).map(d => <tr key={d.id}>
          <td>{d.name} · #{d.id}</td><td title={new Date(d.last * 1000).toLocaleString()}>{mb(d.bytes)}<div className="small dim">{new Date(d.last * 1000).toLocaleString()}</div></td>
          <td><svg width="98" height="24" role="img" aria-label={d.baseline.map(mb).join(", ")}>
            {d.baseline.map((v,i) => { const h = Math.max(1, 24 * v / Math.max(1,...d.baseline));
              return <rect key={i} x={i*7} y={24-h} width="5" height={h} fill="currentColor"><title>{mb(v)}</title></rect>; })}
          </svg></td>
          <td>{d.daily == null ? "Unknown" : mb(d.daily)}</td><td className={d.growing ? "warn" : ""}>{d.growing ? "Sustained growth" : d.daily == null ? "Short history" : "No sustained growth"}</td>
        </tr>)}</tbody></table>
    </>}
  </section>;
}
