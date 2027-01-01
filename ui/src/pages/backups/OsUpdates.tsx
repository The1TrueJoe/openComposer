/** Backups › System update: every device the controller's Update Manager agent updates
 *  (controllers, touch screens, remotes) with its version and state, the releases Control4's
 *  catalogs offer, the agent's pre-flight check, and starting or cancelling an update in one
 *  approval. Touch screen and remote firmware comes with the system update. While an update
 *  runs this follows the agent's progress. */

import { Download, RefreshCw, ShieldCheck, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type Events, type OsDeviceKind, type OsUpdateCheck, type OsUpdateDevice, type OsUpdates, type OsUpdateStatus } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { ServiceNote } from "../../components/ServiceStatus";
import type { Shell } from "../../lib/shell";
import { bytes, cx, feedHas, useFollow } from "../../lib/ui";

const KIND: Record<OsDeviceKind, string> = { controller: "Controller", touch_screen: "Touch screen", remote: "Remote", other: "Other" };
const ORDER: OsDeviceKind[] = ["controller", "touch_screen", "remote", "other"];
const STATE = { unknown: "Unknown", idle: "Idle", updating: "Updating", pending: "Update waiting to start" } as const;
const BUSY = new Set(["Downloading", "Updating", "Connecting", "Retrying", "Rebooting"]);

function Progress({ d }: { d: OsUpdateDevice }) {
  if (d.percent == null && !d.step) return <span className="dim">n/a</span>;
  return (
    <span className="os-progress">
      {d.percent != null && <span className="os-bar" role="progressbar" aria-valuenow={d.percent} aria-valuemin={0} aria-valuemax={100} aria-label={`${d.name} progress`}><span style={{ width: `${d.percent}%` }} /></span>}
      <span className="dim small">{d.percent != null ? `${d.percent}%` : ""}{d.step ? ` ${d.step.state} ${d.step.package}` : ""}</span>
    </span>
  );
}

export function OsUpdates({ shell }: { shell: Shell }) {
  const { confirm } = useDialog();
  const [status, setStatus] = useState<OsUpdateStatus | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [offer, setOffer] = useState<OsUpdates | null>(null);
  const [offerError, setOfferError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [release, setRelease] = useState("");
  const [check, setCheck] = useState<OsUpdateCheck | null>(null);
  const [busy, setBusy] = useState<"check" | "start" | "cancel" | null>(null);

  const load = async () => {
    setLoading(true);
    setStatusError(null);
    setOfferError(null);
    await Promise.all([
      api.osUpdateStatus(true).then(setStatus, (e) => setStatusError(errText(e))),
      api.osUpdates().then((o) => { setOffer(o); setRelease((r) => r || o.available[0]?.release || ""); }, (e) => setOfferError(errText(e))),
    ]);
    setLoading(false);
  };
  useEffect(() => { setRelease(""); setCheck(null); void load(); }, [shell.director?.id]);

  // While an update runs, read what the agent pushed each time it pushes (nothing is sent to it).
  const running = status?.state === "updating" || status?.state === "pending" || (status?.devices ?? []).some((d) => BUSY.has(d.state));
  const agent = status?.agent ?? null;
  useFollow(
    () => { if (running) void api.osUpdateStatus(false).then(setStatus, () => undefined); },
    running ? `${shell.director?.id}:${agent}` : "",
    [["event-feed", (e: Events["event-feed"]) => running && agent != null && feedHas(e, ["data"], (x) => x === agent)]],
  );

  const devices = useMemo(() => [...(status?.devices ?? [])].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || a.name.localeCompare(b.name)), [status]);
  const chosen = offer?.available.find((r) => r.release === release);
  const why = shell.writable ? undefined : `${shell.director?.name ?? "This Director"} is read-only`;

  const runCheck = async () => {
    if (!release) return;
    setBusy("check");
    setCheck(null);
    try {
      setCheck(await api.osUpdateCheck(release));
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };
  const start = async () => {
    if (!chosen) return;
    const ok = await confirm({
      title: `Update to ${chosen.release}?`,
      description: `${chosen.updates.length ? chosen.updates.join(", ") : "Devices not on it"} will download it, update and restart, touch screens and remotes included. Take a backup first. A device can't be taken back to its old version from here.`,
      confirmLabel: "Propose update", danger: true,
    });
    if (!ok) return;
    setBusy("start");
    try {
      const o = await api.startOsUpdate(chosen.release);
      if (o.status === "applied") toast.success("Update started", { description: o.note });
      else toast.message(o.message);
      void api.osUpdateStatus(false).then(setStatus, () => undefined);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };
  const cancel = async () => {
    setBusy("cancel");
    try {
      const o = await api.cancelOsUpdate();
      toast.message(o.status === "applied" ? "Asked the controller to cancel the waiting update" : o.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="panel">
      <div className="filters">
        <Select value={release} onValueChange={(r) => { setRelease(r); setCheck(null); }} label="Release" placeholder="Release…"
                options={(offer?.available ?? []).map((r) => ({ value: r.release, label: `${r.release.replace(/-res$/, "")} (${r.catalog})${r.updates.length ? "" : ", nothing to update"}` }))} />
        <span className="grow" />
        <button className="act" disabled={loading} onClick={() => void load()}>{loading ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Check again</button>
        <Tip text="Ask the controller whether it can move to this release and which drivers would block it. Changes nothing. Untested on a controller.">
          <span><button className="act" disabled={!release || busy !== null} onClick={() => void runCheck()}>{busy === "check" ? <Spinner /> : <ShieldCheck size={14} strokeWidth={1.8} />}Check release</button></span>
        </Tip>
        {status?.state === "pending" && (
          <Tip text={why ?? "Cancel the update waiting to start. Untested on a controller."}>
            <span><button className="act" disabled={!!why || busy !== null} onClick={() => void cancel()}>{busy === "cancel" ? <Spinner /> : <X size={14} strokeWidth={1.8} />}Cancel update</button></span>
          </Tip>
        )}
        <Tip text={why ?? (running ? "An update is already running" : undefined)}>
          <span><button className="act primary danger" disabled={!!why || running || !chosen?.updates.length || busy !== null} onClick={() => void start()}>
            {busy === "start" ? <Spinner /> : <Download size={14} strokeWidth={1.8} />}Update system…</button></span>
        </Tip>
      </div>
      <div className="panel-body">
        <ServiceNote area="updates" again={offerError ?? offer} />
        <p className="hint pad">{status?.firmware_note ?? "Touch screen and remote firmware comes with the system update: the controller updates every device that isn't on the release."}</p>
        {statusError && <Failure error={statusError} retry={() => void load()} />}
        {!status && !statusError && <Loading what="Asking the Update Manager" />}
        {status && (
          <div className="os-summary pad">
            <span>Update Manager: <b>{status.state ? STATE[status.state] : status.agent == null ? "not in this project" : "no answer"}</b></span>
            {status.downloaded && status.downloaded.total > 0 && <span>Packages fetched {status.downloaded.done} of {status.downloaded.total}</span>}
            {status.updated && status.updated.total > 0 && <span>Installed {status.updated.done} of {status.updated.total}</span>}
            {status.restarting && <span className="warn">The controller is restarting</span>}
            {status.finished && <span>The update finished</span>}
            {status.restriction && <span>Only releases with {status.restriction} are allowed</span>}
          </div>
        )}
        {status?.note && <p className="hint pad warn">{status.note}</p>}
        {status && devices.length > 0 && (
          <table className="grid-table sticky">
            <thead><tr><th>Device</th><th>Kind</th><th>Model</th><th>Version</th><th>State</th><th>Progress</th></tr></thead>
            <tbody>
              {devices.map((d) => (
                <tr key={d.id} className={cx(!d.online && "dimmed")}>
                  <td><b>{d.name}</b>{d.room && <span className="dim small"> · {d.room}</span>}{d.controller && <span className="tag accent">Director</span>}</td>
                  <td>{KIND[d.kind]}</td>
                  <td className="mono small">{d.model || "n/a"}</td>
                  <td className="mono small">{d.version.replace(/-res$/, "") || "n/a"}{chosen && d.version && d.version !== chosen.release && <span className="dim"> → {chosen.release.replace(/-res$/, "")}</span>}</td>
                  <td>{d.online ? d.state : "Offline"}{d.failed && <span className="warn small"> {d.failed}</span>}</td>
                  <td><Progress d={d} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {(status?.update_info ?? []).filter((u) => (u.count ?? 0) > 0).length > 0 && (
          <p className="hint pad dim small">This update fetches: {(status?.update_info ?? []).filter((u) => (u.count ?? 0) > 0).map((u) => `${u.model} (${u.count}, ${u.packages ?? "?"} packages${u.bytes ? `, ${bytes(u.bytes)}` : ""})`).join(", ")}.</p>
        )}
        {(status?.messages ?? []).length > 0 && (
          <ul className="hint pad small">{status?.messages?.map((m, i) => <li key={i}>{m}</li>)}</ul>
        )}
        {offerError && <p className="hint pad warn">Control4's update catalog: {offerError}</p>}
        {offer && offer.catalog_errors.map((e) => <p key={e} className="hint pad warn">{e}</p>)}
        {check && (
          <div className="pad">
            {!check.answered ? <p className="hint flush">{check.note}</p> : (
              <>
                <p className="hint flush"><b>{check.can_update ? `The system can move to ${check.release}.` : `The controller says the system can't move to ${check.release}.`}</b> {check.note}</p>
                <ul className="small">{(check.tests ?? []).map((t) => <li key={t.title} className={cx(!t.passed && "warn")}>{t.passed ? "Passed" : "Failed"}: {t.title}{t.message && `: ${t.message}`}</li>)}</ul>
                {(check.disallowed_drivers ?? []).length > 0 && (
                  <p className="hint flush warn">Drivers this release doesn't allow: {(check.disallowed_drivers ?? []).map((d) => `${d.name} (${d.driver}${d.room ? `, ${d.room}` : ""})`).join(", ")}</p>
                )}
              </>
            )}
          </div>
        )}
        <p className="hint pad dim small">Untested: the device list was read from a controller while idle; progress during an update hasn't been seen yet. A Virtual Director answers the Update Manager with nothing. Starting an update goes through an approval, and the controller fetches the release itself.</p>
      </div>
    </div>
  );
}
