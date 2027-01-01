/** Home: the first page after connecting. What needs attention on this system, each with the
 *  one click that fixes it or opens where it is fixed: the Doctor's problems (devices offline,
 *  Zigbee, the clock, storage, certificates…), the last backup, changes waiting for approval,
 *  driver and system updates, and Snap One's service status. Reads only; a fix that changes
 *  something goes through an approval as everywhere else. */

import { RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type DoctorCheck, type OsUpdates, type ServiceStatus } from "../../api";
import { Spinner } from "../../components/controls";
import { Failure } from "../../components/shell";
import { followFix } from "../../lib/fix";
import { trackJob } from "../../lib/jobs";
import type { Shell } from "../../lib/shell";
import { ago, cx, plural, useBackendEvent, useLoad } from "../../lib/ui";
// With the page, not the first load: nothing else uses it.
import "../../styles/home.css";

/** Checks shown in their own row below, not again in the attention list. */
const OWN_ROW = new Set(["backups", "approvals", "driver_updates", "app_version"]);
const RANK = { fail: 0, warn: 1, skip: 2, pass: 3 } as const;

export function HomePage({ shell }: { shell: Shell }) {
  const key = shell.director?.id;
  // Through useLoad so coming back draws the last result at once and checks again quietly.
  const doctor = useLoad(() => api.doctor(), [key]);
  const [asked, setAsked] = useState(false);
  useEffect(() => { if (!doctor.loading) setAsked(false); }, [doctor.loading]);
  const run = () => { setAsked(true); doctor.reload(); };
  // A spinner only when someone is waiting: the first run, or "Check again".
  const checking = doctor.loading && (asked || !doctor.data);

  const backups = useLoad(() => api.listBackups().then((r) => r.backups), [key]);
  const [fresh, setFresh] = useState<typeof backups.data>(undefined);
  useBackendEvent("backups", setFresh);
  const list = fresh ?? backups.data;
  const project = doctor.data?.project ?? null;
  const newest = list?.filter((b) => !project || b.project === project).sort((a, b) => b.created.localeCompare(a.created))[0];

  const os = useLoad(() => (shell.connected ? api.osUpdates() : Promise.resolve(null)), [key, shell.connected]);
  const serviceOn = shell.status.config.service_status ?? true;
  const service = useLoad(() => (serviceOn ? api.serviceStatus() : Promise.resolve(null)), [serviceOn]);

  const checks = doctor.data?.checks ?? [];
  const attention = checks.filter((c) => (c.status === "fail" || c.status === "warn") && !OWN_ROW.has(c.id)).sort((a, b) => RANK[a.status] - RANK[b.status]);
  const check = (id: string) => checks.find((c) => c.id === id);
  const pending = shell.approvals.filter((a) => a.status === "pending" && a.director_id === key);
  const passed = checks.filter((c) => c.status === "pass").length;

  const [saving, setSaving] = useState(false);
  const backupNow = async () => {
    setSaving(true);
    try {
      const b = await trackJob("Backing up the project", api.backupNow(false));
      toast.success(`Saved ${b.file}`, { description: b.note ?? undefined });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="page home">
      <div className="home-scroll">
        <header className="home-head">
          <div>
            <h2>{project ?? shell.director?.name ?? "This system"}</h2>
            <p className="dim">
              {shell.director?.name}{shell.info && ` · OS ${shell.info.version}`}{!shell.connected && " · not connected"}
              {doctor.data && ` · checked ${ago(doctor.data.ran_at)}`}
            </p>
          </div>
          <span className="grow" />
          <button className="act" onClick={run} disabled={checking}>{checking ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Check again</button>
        </header>

        <section className="home-sec" aria-labelledby="home-attention">
          <h3 id="home-attention">Needs attention</h3>
          {doctor.error && <Failure error={doctor.error} retry={run} />}
          {doctor.loading && !doctor.data && <p className="dim home-wait"><Spinner />Running the checks…</p>}
          {doctor.data && !attention.length && <p className="home-clear">Nothing needs attention. {plural(passed, "check")} passed.</p>}
          {attention.length > 0 && (
            <ul className="home-list">
              {attention.map((c) => <Attention key={c.id} c={c} onFix={() => followFix(shell, c.fix)} />)}
            </ul>
          )}
        </section>

        <section className="home-sec" aria-labelledby="home-status">
          <h3 id="home-status">At a glance</h3>
          <ul className="home-list">
            <Row label="Last backup" mark={check("backups")?.status ?? (newest ? "pass" : backups.data ? "fail" : undefined)}
              text={newest ? `${ago(newest.created)}, ${newest.file.replace(/\.c4p$/i, "")}` : backups.data ? "No backup of this project on this computer." : "Reading the backups…"}
              action={<button className="act small" disabled={!shell.connected || saving} onClick={backupNow}>{saving && <Spinner />}Back up now</button>}
              more={<button className="act small quiet" onClick={() => shell.go("backups")}>Backups</button>} />
            <Row label="Changes waiting" mark={pending.length ? "warn" : "pass"}
              text={pending.length ? `${plural(pending.length, "change")} waiting for approval` : "No changes waiting for approval."}
              action={pending.length ? <button className="act small" onClick={shell.openApprovals}>Review</button> : undefined}
              more={<button className="act small quiet" onClick={() => shell.go("history", "changes")}>History</button>} />
            <Row label="Driver updates" mark={check("driver_updates")?.status}
              text={check("driver_updates")?.summary ?? (checking ? "Checking…" : "Not checked.")}
              action={<button className="act small" onClick={() => shell.go("drivers", "updates")}>{check("driver_updates")?.status === "warn" ? "Update drivers" : "Driver updates"}</button>} />
            <OsRow os={os.data} error={os.error} loading={os.loading} connected={shell.connected} onOpen={() => shell.go("system", "update")} />
            {serviceOn && <ServiceRow s={service.data ?? null} onSettings={() => shell.go("settings", "service-status")} />}
            {check("app_version") && check("app_version")!.status !== "pass" && (
              <Row label="openComposer" mark={check("app_version")!.status} text={check("app_version")!.summary}
                action={<button className="act small" onClick={() => shell.go("settings", "updates")}>App updates</button>} />
            )}
          </ul>
        </section>

        <p className="hint home-foot">
          Every check only reads. <button className="link" onClick={() => shell.go("system", "doctor")}>All checks in System › Doctor</button>
          {" · "}<button className="link" onClick={shell.runSetup}>Run setup again</button>
        </p>
      </div>
    </div>
  );
}

function Attention({ c, onFix }: { c: DoctorCheck; onFix: () => void }) {
  const shown = c.detail.slice(0, 4);
  return (
    <li className="home-row">
      <span className={cx("doc-mark", c.status)} aria-label={c.status === "fail" ? "Problem" : "Warning"} />
      <div className="home-text">
        <b>{c.title}</b>
        <p>{c.summary}</p>
        {shown.length > 0 && (
          <ul className="home-detail">
            {shown.map((d, i) => <li key={i}>{d}</li>)}
            {c.detail.length > shown.length && <li className="dim">and {c.detail.length - shown.length} more</li>}
          </ul>
        )}
      </div>
      {c.fix && <button className="act small" onClick={onFix}>{c.fix.label}</button>}
    </li>
  );
}

function Row({ label, mark, text, action, more }: {
  label: string; mark?: string; text: React.ReactNode; action?: React.ReactNode; more?: React.ReactNode;
}) {
  return (
    <li className="home-row">
      <span className={cx("doc-mark", mark)} aria-hidden />
      <div className="home-text"><b>{label}</b><p>{text}</p></div>
      <span className="home-acts">{more}{action}</span>
    </li>
  );
}

function OsRow({ os, error, loading, connected, onOpen }: { os?: OsUpdates | null; error?: string; loading: boolean; connected: boolean; onOpen: () => void }) {
  const offered = (os?.available ?? []).filter((r) => r.updates.length > 0);
  const text = !connected ? "Connect to the controller to check."
    : error ? `Couldn't check: ${error}`
    : loading && !os ? "Checking…"
    : offered.length ? `${offered[0].release.replace(/-res$/, "")} is offered (now ${os!.controller.version}), for ${plural(offered[0].updates.length, "device")}.`
    : `Up to date (OS ${os?.controller.version ?? "unknown"}).`;
  return (
    <Row label="System update" mark={!connected || error ? "skip" : loading && !os ? undefined : offered.length ? "warn" : "pass"} text={text}
      action={<button className="act small" onClick={onOpen}>{offered.length ? "Review the update" : "System update"}</button>} />
  );
}

function ServiceRow({ s, onSettings }: { s: ServiceStatus | null; onSettings: () => void }) {
  const sum = s?.available ? s.summary : undefined;
  const trouble = !!sum && (sum.components.length > 0 || sum.incidents.length > 0);
  const text = !s ? "Reading Snap One's status page…" : !sum ? "Snap One's status page couldn't be read."
    : trouble ? [sum.description, ...sum.components.map((c) => `${c.name}: ${c.status_text}`)].join(". ") : "All clear.";
  return (
    <Row label="Snap One services" mark={!sum ? "skip" : trouble ? "warn" : "pass"} text={text}
      more={<button className="act small quiet" onClick={onSettings}>Settings</button>}
      action={s ? <button className="act small" onClick={() => void api.openUrl(sum?.url ?? s.page).catch(() => {})}>Status page</button> : undefined} />
  );
}
