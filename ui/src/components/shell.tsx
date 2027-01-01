/** The app's chrome around the pages: the Director picker in the top bar, the status bar,
 *  and the panel a page shows when it can't load. The connect screen is in connect.tsx. */

import * as Popover from "@radix-ui/react-popover";
import { Check, ChevronDown, Lock, Plug, PlugZap, RefreshCw, Settings2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, isMock, type AppStatus, type DirectorInfo, type ServiceStatus } from "../api";
import { cx, useBackendEvent } from "../lib/ui";
import { Spinner } from "./controls";
import { Tip } from "./Dialogs";

/** The only mode indicator: a small lock on read-only Directors. Approve-each-write is the
 *  normal case and needs no badge. */
export function ReadOnlyLock({ name, size = 12 }: { name?: string; size?: number }) {
  return (
    <Tip text={`${name ?? "This Director"} is read-only: openComposer won't change its project or control its devices. Change it in Settings › Directors.`}>
      <span className="ro-lock" aria-label="Read-only"><Lock size={size} strokeWidth={1.9} /></span>
    </Tip>
  );
}

export function Logo() {
  return (
    <span className="brand">
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden>
        <circle cx="12" cy="12" r="9" fill="none" stroke="var(--accent)" strokeWidth="2.2" />
        <path d="M8 12h8M12 8v8" stroke="var(--text)" strokeWidth="2.2" strokeLinecap="round" />
      </svg>
      <span>open<b>Composer</b></span>
    </span>
  );
}

export function DirectorPicker({ status, info, project, onManage, onSwitch }: {
  status: AppStatus; info: Map<string, DirectorInfo>;
  /** The open project's name, shown before the controller's. */
  project?: string | null;
  onManage: () => void; onSwitch: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const { directors, active_director } = status.config;
  const active = directors.find((d) => d.id === active_director) ?? null;
  const isOn = (id: string) => status.connected.includes(id);

  const run = async (id: string, f: () => Promise<unknown>) => {
    setBusy(id);
    try {
      await f();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <button className={cx("dpick", active && !isOn(active.id) && "off")} aria-label={`Project and controller: ${[project, active?.name].filter(Boolean).join(", ") || "none"}`}>
          {project && project !== active?.name && <><span className="dpick-project">{project}</span><span className="dim" aria-hidden>›</span></>}
          <span className="dpick-name">{active?.name ?? "No Director"}</span>
          {active && info.get(active.id) && <span className="dim">{info.get(active.id)!.version}</span>}
          {active && !isOn(active.id) && <span className="dim">· offline</span>}
          {active?.mode === "read_only" && <ReadOnlyLock name={active.name} />}
          <ChevronDown size={13} strokeWidth={1.8} />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="pop dpick-pop" align="center" sideOffset={6}>
          <div className="group">Directors</div>
          {!directors.length && <p className="empty pad">None set up yet.</p>}
          {directors.map((d) => (
            <div key={d.id} className={cx("dpick-row", d.id === active_director && "on")}>
              <button className="dpick-choose" onClick={() => run(d.id, () => api.setActiveDirector(d.id))}>
                <span className="dpick-check">{d.id === active_director && <Check size={13} strokeWidth={1.8} />}</span>
                <span className="dpick-text">
                  <b>{d.name}</b>
                  <span className="dim mono">{d.host}{info.get(d.id) ? ` · ${info.get(d.id)!.version}` : ""}{isOn(d.id) ? "" : " · not connected"}</span>
                </span>
                {d.mode === "read_only" && <ReadOnlyLock name={d.name} />}
              </button>
              {busy === d.id ? <Spinner /> : isOn(d.id)
                ? <button className="act small" onClick={() => run(d.id, () => api.disconnect(d.id))}><PlugZap size={13} strokeWidth={1.8} />Disconnect</button>
                : <button className="act small" onClick={() => run(d.id, () => api.connect(d.id))}><Plug size={13} strokeWidth={1.8} />Connect</button>}
            </div>
          ))}
          <button className="pop-link" onClick={() => { setOpen(false); onSwitch(); }}><Plug size={13} strokeWidth={1.8} />Switch Director…</button>
          <button className="pop-link" onClick={() => { setOpen(false); onManage(); }}><Settings2 size={13} strokeWidth={1.8} />Manage Directors…</button>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** The thin bar at the foot of the window: the connection and its OS version, changes waiting
 *  for approval, work running in the background, and Snap One's service status when it says
 *  something is wrong. */
export function StatusBar({ status, info, pending, onApprovals, jobs, service, onService }: {
  status: AppStatus;
  info: DirectorInfo | null;
  pending: number;
  onApprovals: () => void;
  jobs: { id: number | string; label: string; detail?: string }[];
  /** Snap One's status, if it is being read. */
  service: ServiceStatus | null;
  onService: () => void;
}) {
  const { identity } = status;
  // Browser mode: the event socket is down and what's shown may be behind; it catches up on its own.
  const [link, setLink] = useState<"live" | "reconnecting">("live");
  useBackendEvent("link", (e) => setLink(e.state));
  const active = status.config.directors.find((d) => d.id === status.config.active_director);
  const on = !!active && status.connected.includes(active.id);
  const sum = service?.available ? service.summary : undefined;
  const trouble = sum && (sum.components.length > 0 || sum.incidents.length > 0);
  return (
    <footer className="status">
      {active && (
        <span className="status-item">
          <span className={cx("status-dot", on ? "on" : "off")} aria-hidden />
          {active.name}{info && <span className="dim"> · OS {info.version}</span>}
          {!on && <span className="dim"> · not connected</span>}
          {active.mode === "read_only" && <ReadOnlyLock name={active.name} size={11} />}
        </span>
      )}
      {link === "reconnecting" && <span className="status-item warn" role="status"><span className="spin-dot" aria-hidden />Reconnecting</span>}
      {pending > 0 && (
        <button className="status-item status-link warn" onClick={onApprovals}>
          {pending === 1 ? "1 change waits for approval" : `${pending} changes wait for approval`}
        </button>
      )}
      {jobs.map((j) => (
        <span key={j.id} className="status-item"><Spinner />{j.label}{j.detail && <span className="dim"> {j.detail}</span>}</span>
      ))}
      {isMock && <span className="status-item warn" data-mock-notice>Mock backend: fixture data, nothing leaves this browser</span>}
      <span className="spread" />
      {sum && (
        <button className={cx("status-item status-link", trouble ? "warn" : "dim")} onClick={onService}
                title={trouble ? sum.description : "Snap One reports no trouble"}>
          Snap One: {trouble ? sum.description : "all clear"}
        </button>
      )}
      <span className="status-item">{identity.loaded ? identity.label : <span className="warn">No certificate</span>}</span>
      <span className="status-item dim">v{status.version}</span>
    </footer>
  );
}

/** A page that couldn't load: the backend's own sentence, and a way to try again. */
export function Failure({ error, retry }: { error: string; retry?: () => void }) {
  return (
    <div className="failure">
      <p className="err">{error}</p>
      {retry && <button className="act" onClick={retry}><RefreshCw size={14} strokeWidth={1.8} />Try again</button>}
    </div>
  );
}

/** A wait, centred in whatever pane it fills. */
/** Something on its way. After a beat (a quick answer never flashes it) the shape of a pane
 *  filling in, with what is being read under it; the boot screen keeps a spinner. */
export function Loading({ what = "Loading", spinner }: { what?: string; spinner?: boolean }) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    const t = window.setTimeout(() => setLate(true), 100);
    return () => clearTimeout(t);
  }, []);
  if (spinner) return <div className="loading" role="status"><Spinner size="lg" /><span>{what}…</span></div>;
  return (
    <div className="loading skeleton" role="status" aria-busy="true" aria-label={`${what}…`}>
      {late && <>
        <div className="sk-lines" aria-hidden><i style={{ width: "62%" }} /><i style={{ width: "88%" }} /><i style={{ width: "74%" }} /><i style={{ width: "46%" }} /></div>
        <span>{what}…</span>
      </>}
    </div>
  );
}
