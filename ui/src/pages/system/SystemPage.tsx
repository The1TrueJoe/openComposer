import { Activity, Clock, Cpu, HardDrive, Pause, Play, Power, RefreshCw, Server } from "lucide-react";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { useSysAction } from "./act";
import { api, type Events, type SysInfo } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Spinner, Tabs } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useFollow, useLoad } from "../../lib/ui";
import { TABS as NAV_TABS } from "../../lib/nav";
import { usePageTab } from "../../lib/pageTab";
import { OsUpdates } from "./OsUpdates";
import { LIVE_EVERY_MS, useLive } from "./live";
import { Doctor } from "./Doctor";
import { ProjectCheck } from "./ProjectCheck";
import { Logs } from "./Logs";
import { NetInfo } from "./NetInfo";
import { Overview } from "./Overview";
import { Processes } from "./Processes";
import { Services } from "./Services";
import { Kernel, Software } from "./Software";
import { FilesTab } from "./Files";
// xterm is only needed once the Terminal tab is opened.
const TerminalTab = lazy(() => import("./Terminal").then((m) => ({ default: m.TerminalTab })));

const IDS = ["overview", "processes", "maintenance", "services", "logs", "network", "software", "kernel", "doctor", "project", "update", "files", "terminal"] as const;
type Tab = (typeof IDS)[number];
// The order and names are lib/nav's, which the menus and the palette also read.
const TABS: { id: Tab; label: string }[] = NAV_TABS.system!.filter((t) => (IDS as readonly string[]).includes(t.id)).map((t) => ({ id: t.id as Tab, label: t.label }));

/** The controller itself: how it's doing (memory, load, disks, processes), its services, its
 *  logs as they're written, its network and software. Read from the controller's system
 *  manager with the Director's certificate, so it works on any controller openComposer can
 *  connect to, no SSH needed. Changes (a service, the clock, a restart) are approved like any. */
export function SystemPage({ shell }: { shell: Shell }) {
  return <SiteSystem key={shell.director?.id} shell={shell} />;
}

function SiteSystem({ shell }: { shell: Shell }) {
  const [tab, setTab] = usePageTab<Tab>(shell, "system", IDS, "overview");
  const key = shell.director?.id;
  const overview = useLoad(() => api.systemOverview(), [key, shell.rev]);
  const live = useLive(key);
  // Disks, sockets, packages and the kernel log: one larger read, asked when a tab needs it.
  const [info, setInfo] = useState<{ data?: SysInfo; error?: string; loading: boolean }>({ loading: false });
  const loadInfo = useCallback(() => {
    setInfo((s) => ({ ...s, loading: true }));
    api.systemInfo().then((data) => setInfo({ data, loading: false }), (e) => setInfo((s) => ({ ...s, error: String(e), loading: false })));
  }, []);
  const needInfo = tab === "processes" || tab === "network" || tab === "software" || tab === "kernel";
  useEffect(() => { setInfo({ loading: false }); }, [key]);
  useEffect(() => {
    if (needInfo && !info.data && !info.loading && !info.error) loadInfo();
  }, [needInfo, info, loadInfo]);
  const act = useSysAction(shell);
  // Terminals stay open while other tabs are looked at; they close with the page.
  const [termSeen, setTermSeen] = useState(false);
  useEffect(() => { if (tab === "terminal") setTermSeen(true); }, [tab]);
  useEffect(() => { setTermSeen(false); }, [key]);

  if (!overview.data) {
    return <div className="page sys"><Tabs className="page-tabs" value={tab} onChange={setTab} tabs={TABS} />
      <div className="sys-body">{tab === "maintenance" ? <Maintenance key={key} shell={shell} /> : tab === "update" ? <OsUpdates shell={shell} /> : tab === "project" ? <ProjectCheck shell={shell} /> :
        overview.error ? <Failure error={overview.error} retry={overview.reload} /> : <Loading what="Reading controller" />}</div></div>;
  }
  const o = overview.data;
  const a = o.about;

  return (
    <div className="page sys">
      <header className="sys-hero">
        <div className="sys-hero-icon"><Server size={22} strokeWidth={1.6} /></div>
        <div className="sys-hero-title">
          <div className="sys-hero-name">
            <b>{a.hostname || a.common_name || "Controller"}</b>
            {a.model && <span className="sys-badge">{a.model}</span>}
            {a.director_host && <span className="sys-badge accent">Runs Director</span>}
          </div>
          <div className="sys-hero-sub">
            <span><HardDrive size={12} strokeWidth={1.8} />OS {a.system_version || "unknown"}</span>
            {a.mac && <span className="mono">{a.mac}</span>}
            {a.timezone && <span><Clock size={12} strokeWidth={1.8} />{a.date} {a.time} · {a.timezone}</span>}
          </div>
        </div>
        <span className="grow" />
        <div className="sys-hero-stats">
          <Stat icon={<Activity size={13} strokeWidth={1.8} />} label="Load" value={live.now?.load ? live.now.load.one.toFixed(2) : "–"} />
          <Stat icon={<Cpu size={13} strokeWidth={1.8} />} label="Memory" value={live.now ? `${Math.round((live.now.memory.used_kb / Math.max(1, live.now.memory.total_kb)) * 100)}%` : "–"} />
          <Stat label="Processes" value={live.now ? String(live.now.processes.length) : String(o.processes)} />
        </div>
        <div className="sys-hero-acts">
          <Tip text={live.paused ? "Resume live readings" : `Live: read every ${LIVE_EVERY_MS / 1000} s while this page is open`}>
            <button className={cx("sys-live", live.paused && "paused", live.error && "bad")} onClick={() => live.setPaused(!live.paused)} aria-pressed={!live.paused}>
              <i />{live.paused ? <><Play size={11} strokeWidth={2} />Paused</> : <><Pause size={11} strokeWidth={2} />Live</>}
            </button>
          </Tip>
          <Tip text="Read everything again">
            <button className="icon-btn" aria-label="Read everything again" onClick={() => { overview.reload(); live.refresh(); if (info.data) loadInfo(); }}>
              {overview.loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}
            </button>
          </Tip>
          {shell.writable && (
            <>
              <button className="act small" onClick={() => void act({ action: "sync_time" }).then(() => overview.reload())}><Clock size={13} strokeWidth={1.8} />Sync clock</button>
              <button className="act small danger" onClick={() => { setTab("maintenance"); void act({ action: "reboot" }, {
                title: "Restart the controller?",
                description: "Everything on it stops for a few minutes: the project, music, remotes and touch screens. openComposer reconnects when it's back.",
                label: "Restart",
              }); }}><Power size={13} strokeWidth={1.8} />Restart</button>
            </>
          )}
        </div>
      </header>
      <Tabs className="page-tabs" value={tab} onChange={setTab} tabs={TABS} />
      <div className={cx("sys-body", (tab === "logs" || tab === "kernel" || tab === "processes" || tab === "software" || tab === "files" || tab === "terminal") && "fill")}>
        {tab === "overview" && <Overview o={o} live={live} shell={shell} onChanged={overview.reload} go={setTab} />}
        {tab === "processes" && <Processes live={live} info={info.data} />}
        {tab === "maintenance" && <Maintenance key={key} shell={shell} />}
        {tab === "services" && <Services shell={shell} live={live} initial={o.services} />}
        {tab === "logs" && <Logs shell={shell} />}
        {needInfo && tab !== "processes" && !info.data && (info.error ? <Failure error={info.error} retry={loadInfo} /> : <Loading what="Reading the controller's details" />)}
        {tab === "network" && info.data && <NetInfo info={info.data} about={a} />}
        {tab === "software" && info.data && <Software info={info.data} />}
        {tab === "kernel" && info.data && <Kernel text={info.data.kernel} />}
        {tab === "doctor" && <Doctor shell={shell} />}
        {tab === "update" && <OsUpdates shell={shell} />}
        {tab === "project" && <ProjectCheck shell={shell} />}
        {tab === "files" && <FilesTab shell={shell} />}
        {termSeen && <div className="sys-tab-fill" hidden={tab !== "terminal"}><Suspense fallback={<Loading />}><TerminalTab key={key} shell={shell} /></Suspense></div>}
      </div>
    </div>
  );
}

function Stat({ icon, label, value }: { icon?: React.ReactNode; label: string; value: string }) {
  return (
    <div className="sys-stat">
      <span className="sys-stat-label">{icon}{label}</span>
      <b>{value}</b>
    </div>
  );
}

function Maintenance({ shell }: { shell: Shell }) {
  const act = useSysAction(shell);
  const dialog = useDialog();
  const [busy, setBusy] = useState(false);
  const inventory = useLoad(() => api.maintenance(), [shell.director?.id]);
  const [progress, setProgress] = useState<Awaited<ReturnType<typeof api.recovery>>>([]);
  const [error, setError] = useState("");
  // The backend follows a restart (a controller coming back can't say so) and says `recovery`
  // when its state changes.
  const site = shell.director?.id;
  const asked = useRef(0);
  useFollow(() => {
    const n = ++asked.current;
    api.recovery().then(
      (next) => { if (n === asked.current) { setProgress(next); setError(""); } },
      (e) => { if (n === asked.current) setError(String(e)); },
    );
  }, site ?? "", [["recovery", (e: Events["recovery"]) => e.director === site]]);
  const rows = inventory.data?.controllers ?? [];
  const ready = rows.filter(r => r.reboot && !progress.some(p => p.device === r.device && p.active));
  const locked = busy || !shell.writable || progress.some(p => p.active && !rows.some(r => r.device === p.device));
  const restart = async (targets: typeof rows) => {
    const site = shell.director;
    if (!site) return;
    if (!await dialog.confirm({ title: site.name + " · Reboot secondary controllers?", danger: true, confirmLabel: "Reboot",
      description: targets.map(t => t.name + " (" + t.address + ")").join(", ") + ". Connected equipment will be unavailable for several minutes. The primary stays on. A failure stops the remaining requests." })) return;
    setBusy(true);
    try { await shell.settle(api.propose(targets.flatMap(t => t.reboot ? [t.reboot] : []), "Restart selected secondary controllers.", site.id)); }
    finally { setBusy(false); }
  };
  const primary = async (full: boolean) => {
    setBusy(true);
    try {
      if (full) await act({ action: "reboot" }, { title: "Reboot the primary controller?", description: "Automation, music and controls stop for several minutes.", label: "Reboot" });
      else await act({ action: "restart_service", service: "director" }, { title: "Restart Director?", description: "Automation and controls stop until Director reconnects. The controller stays powered on.", label: "Restart Director" });
    } finally { setBusy(false); }
  };
  return <>
    <h3 className="h">Primary controller</h3>
    <div className="sys-toolbar">
      <button className="act" disabled={locked} onClick={() => void primary(false)}>Restart Director</button>
      <button className="act danger" disabled={locked} onClick={() => void primary(true)}>Reboot controller</button>
    </div>
    <h3 className="h">Secondary controllers</h3>
    {inventory.loading && <Spinner />}
    {inventory.error && <Failure error={inventory.error} retry={inventory.reload} />}
    {inventory.data && !rows.length && <p>No secondary controllers in this project.</p>}
    {!!rows.length && <>
      <table className="grid-table"><thead><tr><th>Controller</th><th>Address</th><th>Action</th></tr></thead>
        <tbody>{rows.map(r => <tr key={r.device}><td>{r.name}</td><td>{r.address}</td><td>{r.reboot ?
          <button className="act small" disabled={locked || !ready.includes(r)} onClick={() => void restart([r])}>Reboot</button>
          : "Check the controller’s network identity"}</td></tr>)}</tbody></table>
      {ready.length > 1 && <button className="act danger" disabled={locked} onClick={() => void restart(ready)}>Reboot all eligible secondaries ({ready.length})</button>}
    </>}
    <h3 className="h">Recent reboots</h3>
    {error && <p className="warn">{error}</p>}
    {!progress.length && !error && <p className="hint">Reboot progress appears here for 30 minutes. The system manager can return before automation is ready.</p>}
    <div aria-live="polite">{progress.map(p => <p key={p.device}>{p.active && <Spinner />} <b>{p.device === 0 ? "Primary controller" : rows.find(r => r.device === p.device)?.name ?? "Controller #" + p.device}</b> · {p.status}</p>)}</div>
  </>;
}
