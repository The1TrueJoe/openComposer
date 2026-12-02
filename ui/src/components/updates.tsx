/** Self-update in the window: a toast when a newer build turns up, and Settings' Updates card.
 *  Checking and installing live in app/src/updates.rs; nothing installs without a click. */

import { CircleCheck, CircleX, Copy, Download, FolderOpen, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, on, type UpdateStatus } from "../api";
import type { Shell } from "../lib/shell";
import { ago, dateTime, useBackendEvent } from "../lib/ui";
import { Spinner, Switch } from "./controls";

const mb = (n: number) => `${(n / 1_000_000).toFixed(1)} MB`;

/** Download and install with progress in one toast. On success the app restarts, so only a
 *  failure ever comes back. */
export async function installUpdate(version: string) {
  const id = "update-install";
  toast.loading(`Downloading openComposer ${version}…`, { id, duration: Infinity });
  const off = await on("update-progress", (p) => {
    const done = p.total && p.downloaded >= p.total;
    toast.loading(done ? `Installing openComposer ${version}…` : `Downloading openComposer ${version}…`, {
      id, duration: Infinity,
      description: done ? "openComposer restarts when it's done." : p.total ? `${mb(p.downloaded)} of ${mb(p.total)}` : mb(p.downloaded),
    });
  });
  try {
    await api.installUpdate();
  } catch (e) {
    toast.error("The update wasn't installed", { id, description: errText(e), duration: 10_000 });
  } finally {
    off();
  }
}

/** Mounted once in App: offers each newly found version once per run. */
export function UpdateToasts() {
  const offered = useRef<string | null>(null);
  // A one-time "you're now on vX" after an update landed (app/src/updates.rs note_version).
  useBackendEvent("update-installed", ({ to }) => {
    toast.success(`Updated to openComposer ${to}`, { description: "You're on the latest version.", duration: 8000 });
  });
  useBackendEvent("update", (s) => {
    const v = s.available?.version;
    if (!v || s.installing || offered.current === v) return;
    offered.current = v;
    toast.message(`openComposer ${v} is available`, {
      id: "update-available", duration: Infinity,
      description: "Restarting drops changes waiting for approval and stops running agent replies.",
      action: { label: "Restart to update", onClick: () => void installUpdate(v) },
    });
  });
  return null;
}

export function UpdatesCard({ shell }: { shell: Shell }) {
  const [s, setS] = useState<UpdateStatus | null>(null);
  useEffect(() => { api.updateStatus().then(setS, () => {}); }, []);
  useBackendEvent("update", setS);
  const auto = shell.status.config.updates?.auto_check ?? true;

  const check = () => api.checkForUpdate().then(setS, (e) => toast.error(errText(e)));

  const copyLogs = async () => {
    let text: string;
    try {
      text = await api.getLogs();
    } catch (e) {
      toast.error("Couldn't read the logs", { description: errText(e) });
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      toast.success("Logs copied — paste them to whoever's helping");
    } catch {
      await api.openLogsDir().catch(() => {});
      toast.message("Opened the logs folder", { description: "Couldn't copy automatically — attach the newest file." });
    }
  };

  return (
    <section className="card" id="updates">
      <h3>Updates &amp; diagnostics</h3>
      <p className="hint flush">
        openComposer looks for a newer build of the channel it came from. Updates are signed; nothing installs until you restart.
      </p>
      {s && (
        <div className="kv">
          <span className="k">Version</span>
          <span className="row"><span className="mono">{s.current}</span>
            <span className="dim small">{s.channel === "dev" ? "dev channel — every build of main" : "releases"}</span></span>
          <span className="k">Status</span>
          <span className="row">
            {!s.supported ? <span className="dim">Development build: update by rebuilding.</span>
              : s.checking ? <><Spinner /><span className="dim">Checking…</span></>
              : s.error ? <><CircleX size={14} strokeWidth={1.8} className="err" /><span className="err">{s.error}</span></>
              : s.available ? <><Download size={14} strokeWidth={1.8} className="ok" /><span><b className="mono">{s.available.version}</b> is available</span></>
              : s.checked_at ? <><CircleCheck size={14} strokeWidth={1.8} className="ok" /><span>Up to date</span></>
              : <span className="dim">Not checked yet</span>}
            {s.checked_at && !s.checking && <span className="dim small" title={dateTime(s.checked_at)}>checked {ago(s.checked_at)}</span>}
          </span>
          {s.supported && (
            <>
              <span className="k" />
              <span className="row">
                {s.available && (
                  <button className="act small primary" disabled={s.installing} onClick={() => void installUpdate(s.available!.version)}>
                    <Download size={13} strokeWidth={1.8} />{s.installing ? "Installing…" : "Restart to update"}
                  </button>
                )}
                <button className="act small" disabled={s.checking || s.installing} onClick={() => void check()}>
                  <RefreshCw size={13} strokeWidth={1.8} />Check now
                </button>
              </span>
              <span className="k">Automatic</span>
              <label className="inline-switch">
                <Switch checked={auto} onCheckedChange={(v) => api.setAutoUpdate(v).catch((e) => toast.error(errText(e)))} label="Check for updates automatically" />
                {auto ? "Check at launch and every 6 hours" : "Only when you click Check now"}
              </label>
            </>
          )}
          {s.available?.notes && <><span className="k">Notes</span><span className="dim small">{s.available.notes}</span></>}
        </div>
      )}
      <div className="kv" style={{ marginTop: "0.5rem" }}>
        <span className="k">Logs</span>
        <span className="row">
          <button className="act small" onClick={() => void copyLogs()}><Copy size={13} strokeWidth={1.8} />Copy logs</button>
          <button className="act small" onClick={() => void api.openLogsDir().catch((e) => toast.error(errText(e)))}>
            <FolderOpen size={13} strokeWidth={1.8} />Open logs folder
          </button>
          <span className="dim small">to hand back for support</span>
        </span>
      </div>
    </section>
  );
}
