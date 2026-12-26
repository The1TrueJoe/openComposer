/** The update windows: "a new version is available" at launch, "What's new" after an update,
 *  and Settings' Updates card. Loaded on demand: they carry the markdown renderer. */

import * as Dialog from "@radix-ui/react-dialog";
import { CircleCheck, CircleX, Copy, Download, ExternalLink, FolderOpen, RefreshCw, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type ReleaseNotes, type UpdateStatus, type WhatsNew } from "../api";
import type { Shell } from "../lib/shell";
import { ago, dateTime, useBackendEvent } from "../lib/ui";
import { updateOffer, type Progress } from "../lib/updateOffer";
import { Spinner, Switch } from "./controls";
import { useDialog } from "./Dialogs";
import { Markdown } from "./Markdown";
import { CHANGELOG_URL, isDev, mb, noteOffered, releaseDay, releaseUrl, restartToUpdate } from "./updates";

/** The launch's "a new version is available": the notes and where the download is. With
 *  automatic checks on it is already downloading in the background: Later or Skip until it's
 *  ready, then Restart to update installs it with no wait. Without a background download
 *  (checks off, or it failed) the button downloads it first. */
export function UpdateDialog({ status, installOnQuit, onDone }: { status: UpdateStatus; installOnQuit: boolean; onDone: () => void }) {
  const [latest, setLatest] = useState(status);
  const [live, setLive] = useState<Progress | null>(null);
  useBackendEvent("update", setLatest);
  useBackendEvent("update-progress", setLive);
  const shown = latest.available ? latest : status;
  const avail = shown.available!;
  const offer = updateOffer(shown, live);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const released = releaseDay(avail.date);

  // Seen ready here: no "ready to install" toast for it after Later.
  useEffect(() => { if (offer.kind === "ready") noteOffered(avail.version, true); }, [offer.kind, avail.version]);

  const install = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.installUpdate(); // restarts on success
    } catch (e) {
      setError(errText(e));
      setBusy(false);
    }
  };
  const skip = () => {
    void api.skipUpdate(avail.version).catch(() => {});
    onDone();
  };
  const downloading = offer.kind === "downloading" && !(offer.total && offer.downloaded >= offer.total) ? offer : null;
  const bar = (pct: number | null) => (
    <div className="upd-bar"><i className={pct == null ? "indeterminate" : ""} style={pct == null ? undefined : { width: `${pct}%` }} /></div>
  );
  const amount = (o: { downloaded: number; total: number | null }) => (o.total ? `${mb(o.downloaded)} of ${mb(o.total)}` : mb(o.downloaded));

  return (
    <Dialog.Root open onOpenChange={(open) => { if (!open && !busy) onDone(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg upd" onEscapeKeyDown={(e) => busy && e.preventDefault()}
          onPointerDownOutside={(e) => e.preventDefault()} onInteractOutside={(e) => e.preventDefault()}>
          <header className="upd-head">
            <span className="upd-badge" aria-hidden><Download size={18} strokeWidth={1.9} /></span>
            <div>
              <Dialog.Title className="dlg-title">openComposer {avail.version} is available</Dialog.Title>
              <Dialog.Description className="dlg-desc">
                You have {shown.current}{released ? ` · released ${released}` : ""}
                {shown.channel === "dev" ? " · dev channel" : ""}
              </Dialog.Description>
            </div>
          </header>
          <div className="upd-body">
            {avail.notes
              ? <Markdown className="upd-notes" text={avail.notes} breaks={false} />
              : <p className="dim small">This build has no release notes.</p>}
          </div>
          <a className="upd-link" href={releaseUrl(avail.version)}>Release page on GitHub<ExternalLink size={12} strokeWidth={1.9} aria-hidden /></a>
          {error && <p className="upd-error" role="alert"><CircleX size={14} strokeWidth={1.8} />{error}</p>}
          {busy ? (
            <div className="upd-progress" role="status">
              {bar(downloading ? downloading.pct : offer.kind === "download" ? null : 100)}
              <span className="dim small">
                {downloading ? `Downloading ${amount(downloading)}` : "Installing… openComposer restarts when it's done."}
              </span>
            </div>
          ) : (
            <>
              {offer.kind === "downloading" && (
                <div className="upd-progress" role="status">
                  {bar(offer.pct)}
                  <span className="dim small">Downloading {avail.version} in the background · {amount(offer)}</span>
                </div>
              )}
              {offer.kind === "ready" && (
                <p className="upd-ready small" role="status">
                  <CircleCheck size={14} strokeWidth={1.8} className="ok" />
                  {installOnQuit ? "Downloaded. Restart now, or it installs when you quit." : "Downloaded and ready to install."}
                </p>
              )}
              <footer className="upd-foot">
                <button className="link dim small" onClick={skip}>Skip this version</button>
                <span className="grow" />
                {offer.kind === "downloading" ? (
                  <button className="act primary" onClick={onDone} autoFocus>Later</button>
                ) : (
                  <>
                    <button className="act" onClick={onDone}>Later</button>
                    <button className="act primary" onClick={() => void install()} autoFocus>
                      {offer.kind === "ready"
                        ? <><RefreshCw size={14} strokeWidth={1.9} />Restart to update</>
                        : <><Download size={14} strokeWidth={1.9} />{error ? "Try again" : "Update and restart"}</>}
                    </button>
                  </>
                )}
              </footer>
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function releaseHeading(r: ReleaseNotes, to: string): string {
  if (r.version.toLowerCase() === "unreleased") return isDev(to) ? "In this dev build" : "Unreleased";
  const day = releaseDay(r.date);
  return day ? `${r.version} · ${day}` : r.version;
}

/** After an update landed: what changed, once (App fetches it with useWhatsNew). */
export function WhatsNewDialog({ news, onClose: close }: { news: WhatsNew; onClose: () => void }) {
  const several = news.releases.length > 1;
  return (
    <Dialog.Root open onOpenChange={(open) => { if (!open) close(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg upd">
          <header className="upd-head">
            <span className="upd-badge" aria-hidden><Sparkles size={18} strokeWidth={1.9} /></span>
            <div>
              <Dialog.Title className="dlg-title">What's new in openComposer {news.to}</Dialog.Title>
              <Dialog.Description className="dlg-desc">Updated from {news.from}</Dialog.Description>
            </div>
          </header>
          <div className="upd-body">
            {news.releases.map((r) => (
              <section key={r.version} className="upd-release">
                {(several || isDev(news.to)) && <h4>{releaseHeading(r, news.to)}</h4>}
                <Markdown className="upd-notes" text={r.notes} breaks={false} />
              </section>
            ))}
          </div>
          <footer className="upd-foot">
            <a className="upd-link" href={isDev(news.to) ? releaseUrl(news.to) : CHANGELOG_URL}>
              {isDev(news.to) ? "Dev release on GitHub" : "All release notes"}<ExternalLink size={12} strokeWidth={1.9} aria-hidden />
            </a>
            <span className="grow" />
            <button className="act primary" onClick={close} autoFocus>Got it</button>
          </footer>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function UpdatesCard({ shell }: { shell: Shell }) {
  const [s, setS] = useState<UpdateStatus | null>(null);
  const [live, setLive] = useState<Progress | null>(null);
  useEffect(() => { api.updateStatus().then(setS, () => {}); }, []);
  useBackendEvent("update", setS);
  useBackendEvent("update-progress", setLive);
  const { confirm } = useDialog();
  const auto = shell.status.config.updates?.auto_check ?? true;
  const onQuit = shell.status.config.updates?.install_on_quit ?? true;
  const skipped = shell.status.config.updates?.skipped ?? null;
  const pending = shell.approvals.filter((a) => a.status === "pending").length;
  const offer = updateOffer(s, live);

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
        openComposer looks for a newer build of the channel it came from and, with automatic checks on, downloads it in the background. Updates are signed, and nothing installs until you restart or quit.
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
              : offer.kind === "ready" ? <><CircleCheck size={14} strokeWidth={1.8} className="ok" /><span><b className="mono">{offer.version}</b> is downloaded and ready to install</span></>
              : offer.kind === "downloading" ? <><Spinner /><span>Downloading <span className="mono">{offer.version}</span>{s.installing ? "" : " in the background"}
                  <span className="dim small"> · {offer.total ? `${mb(offer.downloaded)} of ${mb(offer.total)}` : mb(offer.downloaded)}</span></span></>
              : s.available ? <><Download size={14} strokeWidth={1.8} className="ok" /><span><b className="mono">{s.available.version}</b> is available</span></>
              : s.checked_at ? <><CircleCheck size={14} strokeWidth={1.8} className="ok" /><span>Up to date</span></>
              : <span className="dim">Not checked yet</span>}
            {s.checked_at && !s.checking && <span className="dim small" title={dateTime(s.checked_at)}>checked {ago(s.checked_at)}</span>}
          </span>
          {offer.kind === "download" && offer.failed && !s.installing && (
            <>
              <span className="k" />
              <span className="dim small">Couldn't download it in the background, so Restart to update downloads it first. {offer.failed}</span>
            </>
          )}
          {s.supported && (
            <>
              <span className="k" />
              <span className="row">
                {(offer.kind === "ready" || offer.kind === "download") && (
                  <button className="act small primary" disabled={s.installing}
                    onClick={() => void restartToUpdate(offer.version, offer.kind === "ready", pending, confirm)}>
                    <Download size={13} strokeWidth={1.8} />{s.installing ? "Installing…" : "Restart to update"}
                  </button>
                )}
                {offer.kind !== "none" && skipped !== offer.version && !s.installing && (
                  <button className="act small" onClick={() => api.skipUpdate(offer.version).catch((e) => toast.error(errText(e)))}>Skip this version</button>
                )}
                <button className="act small" disabled={s.checking || s.installing} onClick={() => void check()}>
                  <RefreshCw size={13} strokeWidth={1.8} />Check now
                </button>
              </span>
              <span className="k">Automatic</span>
              <label className="inline-switch">
                <Switch checked={auto} onCheckedChange={(v) => api.setAutoUpdate(v).catch((e) => toast.error(errText(e)))} label="Check for updates automatically" />
                {auto ? "Check at launch and every 6 hours, and download new versions in the background" : "Only when you click Check now"}
              </label>
              <span className="k">On quit</span>
              <label className="inline-switch">
                <Switch checked={onQuit} onCheckedChange={(v) => api.setInstallOnQuit(v).catch((e) => toast.error(errText(e)))} label="Install downloaded updates when I quit" />
                Install downloaded updates when I quit
              </label>
            </>
          )}
          {s.available && (
            <>
              <span className="k upd-k">What's new</span>
              <div className="upd-card-notes">
                {s.available.notes ? <Markdown className="upd-notes" text={s.available.notes} breaks={false} /> : <span className="dim small">No release notes for this build.</span>}
                <span className="row small">
                  <a className="upd-link" href={releaseUrl(s.available.version)}>Release page<ExternalLink size={12} strokeWidth={1.9} aria-hidden /></a>
                  {skipped === s.available.version && (
                    <><span className="dim">Skipped</span>
                      <button className="link small" onClick={() => api.skipUpdate(null).catch((e) => toast.error(errText(e)))}>Offer it again</button></>
                  )}
                </span>
              </div>
            </>
          )}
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
