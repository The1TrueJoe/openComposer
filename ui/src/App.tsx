import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PageBoundary } from "./components/PageBoundary";
import { Toaster, toast } from "sonner";
import { api, errText, type AddDriverArgs, type AppStatus, type Approval, type DirectorInfo, type Op, type Outcome, type UiContext } from "./api";
import { ApprovalsBell, ApprovalsDrawer } from "./components/ApprovalsDrawer";
import { BugButton, BugReportDialog } from "./components/BugReport";
import type { AgentBarHandle } from "./components/AgentBar";
import { CommandPalette, type PaletteEntry, type PaletteMode } from "./components/CommandPalette";
import { CrashOffer } from "./components/CrashReport";
import { ShortcutsSheet } from "./components/Shortcuts";
import { Dialogs } from "./components/Dialogs";
import { ConnectScreen } from "./components/connect";
import { McpAuthPrompt } from "./components/McpAuth";
import { UpdateToasts, useLaunchUpdate, useWhatsNew } from "./components/updates";
import { DirectorPicker, Failure, Loading, Logo, StatusBar } from "./components/shell";
import { resetDriverIcons } from "./lib/driverIcons";
import { INSPECTOR_TABS, type FocusItem, type InspectorTab, type ProgramFocus, type Shell, type View } from "./lib/shell";
import { isMac, typing, useBackendEvent } from "./lib/ui";
import { COMMANDS, commandFor, formatCombo, keysOf, type CommandId } from "./lib/keymap";
import { redoTarget, undoTarget } from "./lib/history";
import { Search } from "lucide-react";
import { useResolvedMode } from "./lib/appearance";
import { begin, booted } from "./lib/perf";
import { useKeepScroll, useRememberSelection } from "./lib/place";
import { prefetch, prefetchPages } from "./lib/prefetch";
import { setScope } from "./lib/query";

// One chunk per tab: only one is on screen, and the agent's markdown and the settings forms
// don't need to be parsed before the project tree can draw.
// The agent bar shows only inside a project, never on the connect screen.
const AgentBar = lazy(() => import("./components/AgentBar").then((m) => ({ default: m.AgentBar })));
const DesignPage = lazy(() => import("./pages/design/DesignPage").then((m) => ({ default: m.DesignPage })));
const CamerasPage = lazy(() => import("./pages/cameras/CamerasPage").then((m) => ({ default: m.CamerasPage })));
const NetworkPage = lazy(() => import("./pages/network/NetworkPage").then((m) => ({ default: m.NetworkPage })));
const SystemPage = lazy(() => import("./pages/system/SystemPage").then((m) => ({ default: m.SystemPage })));
const ProgrammingPage = lazy(() => import("./pages/programming/ProgrammingPage").then((m) => ({ default: m.ProgrammingPage })));
const DriversPage = lazy(() => import("./pages/drivers/DriversPage").then((m) => ({ default: m.DriversPage })));
const AgentPage = lazy(() => import("./pages/agent/AgentPage").then((m) => ({ default: m.AgentPage })));
const BackupsPage = lazy(() => import("./pages/backups/BackupsPage").then((m) => ({ default: m.BackupsPage })));
const ReportsPage = lazy(() => import("./pages/reports/ReportsPage").then((m) => ({ default: m.ReportsPage })));
const ActivityPage = lazy(() => import("./pages/activity/ActivityPage").then((m) => ({ default: m.ActivityPage })));
const UpdateDialog = lazy(() => import("./components/UpdateWindows").then((m) => ({ default: m.UpdateDialog })));
const WhatsNewDialog = lazy(() => import("./components/UpdateWindows").then((m) => ({ default: m.WhatsNewDialog })));
const SettingsPage = lazy(() => import("./pages/settings/SettingsPage").then((m) => ({ default: m.SettingsPage })));

const VIEWS: { id: View; label: string }[] = [
  { id: "design", label: "Design" },
  { id: "cameras", label: "Cameras" },
  { id: "network", label: "Network" },
  { id: "system", label: "System" },
  { id: "programming", label: "Programming" },
  { id: "drivers", label: "Drivers" },
  { id: "agent", label: "Agent" },
  { id: "backups", label: "Backups" },
  { id: "reports", label: "Reports" },
  { id: "activity", label: "Activity" },
  { id: "settings", label: "Settings" },
];

const UI_SOURCE = "You (openComposer)";

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const mode = useResolvedMode();
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View>("design");
  const [info, setInfo] = useState<Map<string, DirectorInfo>>(new Map());
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [drawer, setDrawer] = useState(false);
  const [bug, setBug] = useState(false);
  const [rev, setRev] = useState(0);
  // Every launch starts at the connect screen, like Composer's "Connect to Director".
  const [entered, setEntered] = useState(false);
  // Proposals made from this window: their card opens by itself, so no toast is needed.
  const ours = useRef(new Set<string>());
  // Design's selection lives here so an assistant's `ui-command` can move it from anywhere.
  const [selected, setSelected] = useState<number | null>(null);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("properties");
  const [shownTabReport, reportShownTab] = useState<InspectorTab | null>(null);
  const shownTab = shownTabReport ?? inspectorTab;
  const [focus, setFocus] = useState<FocusItem | null>(null);
  const [chat, setChat] = useState<string | null>(null);
  const [palette, setPalette] = useState<{ open: boolean; mode: PaletteMode }>({ open: false, mode: "all" });
  const [sheet, setSheet] = useState(false);
  const bar = useRef<AgentBarHandle>(null);

  const refreshStatus = useCallback(() => {
    api.status().then((s) => { setStatus(s); setError(null); }, (e) => setError(errText(e)));
  }, []);
  useEffect(() => {
    refreshStatus();
    api.approvals().then(setApprovals, () => {});
    // Sessions that were already up when this window opened sent their `director` event
    // before anyone was listening; ask them again for name and OS version (no reconnect).
    api.status().then((s) => {
      for (const id of s.connected) {
        api.connect(id).then((r) => setInfo((m) => new Map(m).set(id, r.info)), () => {});
      }
    }, () => {});
  }, [refreshStatus]);

  const activeId = status?.config.active_director ?? null;
  // Before any page asks: answers kept for another controller's project must not be reused.
  setScope(activeId);

  useBackendEvent("config", (config) => {
    setStatus((s) => s && { ...s, config });
    // The active Director changing means every page is now about a different project, and an
    // id selected in the old one means nothing in the new one.
    if (config.active_director !== activeId) {
      setRev((r) => r + 1);
      setSelected(null);
      resetDriverIcons();
    }
  });
  useBackendEvent("mcp", (mcp) => setStatus((s) => s && { ...s, mcp }));
  // Browser mode, back after the event socket dropped: what changed meanwhile was missed, so
  // read it once (status, approvals, every page's data), then follow events again.
  useBackendEvent("resync", () => {
    refreshStatus();
    api.approvals().then(setApprovals, () => {});
    setRev((r) => r + 1);
  });
  // The stored certificate finished unlocking (after any keychain prompt).
  useBackendEvent("identity", () => refreshStatus());
  useBackendEvent("director", (d) => {
    setStatus((s) => s && {
      ...s, connected: d.connected ? [...new Set([...s.connected, d.id])] : s.connected.filter((x) => x !== d.id),
    });
    if (d.info) setInfo((m) => new Map(m).set(d.id, d.info!));
  });
  useBackendEvent("project-changed", (p) => { if (p.director === activeId) setRev((r) => r + 1); });
  useBackendEvent("approval", (a) => {
    setApprovals((list) => {
      const i = list.findIndex((x) => x.id === a.id);
      return i < 0 ? [a, ...list] : list.map((x) => (x.id === a.id ? a : x));
    });
    // A change you just made in the UI: on an approve-mode director its card is the next thing
    // you want to see, but on an auto-apply (test) director it just applies — so don't pop the
    // approvals drawer for your own edit there.
    if (a.status === "pending" && a.source === UI_SOURCE) {
      ours.current.add(a.id);
      const dir = status?.config.directors.find((d) => d.id === a.director_id);
      if (dir?.mode !== "auto" && dir?.mode !== "bypass") setDrawer(true);
    }
  });
  useBackendEvent("attention", (n) => {
    if (n.kind !== "approval" || ours.current.has(n.id)) return;
    toast.message("A change needs your approval", {
      id: n.id, description: n.title ?? undefined, duration: 10_000,
      action: { label: "Review", onClick: () => setDrawer(true) },
    });
  });

  // An assistant (ui_show) pointing at something. Values it gets wrong are ignored, not obeyed
  // halfway: an unknown view or tab is skipped, the rest still applies.
  useBackendEvent("ui-command", (c) => {
    if (c.approvals) setDrawer(true);
    // Nothing to show on the connect screen; the project isn't open yet.
    if (!entered) return;
    if (c.item != null) {
      setSelected(c.item);
      setView("design");
    } else if (c.view && VIEWS.some((v) => v.id === c.view)) {
      setView(c.view as View);
    }
    if (c.tab && (INSPECTOR_TABS as readonly string[]).includes(c.tab)) setInspectorTab(c.tab as InspectorTab);
  });

  // Both resolve only once the card is decided; say how it ended wherever the user is now.
  const settle = useCallback(async (pending: Promise<Outcome>): Promise<Outcome | null> => {
    try {
      const o = await pending;
      if (o.status === "applied") toast.success(o.changes.length > 1 ? `Applied ${o.changes.length} changes` : `Applied: ${o.changes[0]}`);
      else if (o.status === "failed") toast.error(o.message);
      else toast.message(o.message);
      return o;
    } catch (e) {
      toast.error(errText(e));
      return null;
    }
  }, []);
  const propose = useCallback((ops: Op[], reason?: string) => settle(api.propose(ops, reason)), [settle]);
  const addDriver = useCallback((a: AddDriverArgs) => settle(api.addDriver(a)), [settle]);
  const openChat = useCallback((id: string) => { setChat(id); setView("agent"); }, []);
  const [programFocus, setProgramFocus] = useState<ProgramFocus | null>(null);
  const program = useCallback((f: ProgramFocus) => { setProgramFocus(f); setView("programming"); }, []);

  const pending = approvals.filter((a) => a.status === "pending").length;

  const shell = useMemo<Shell | null>(() => {
    if (!status) return null;
    const director = status.config.directors.find((d) => d.id === status.config.active_director) ?? null;
    return {
      status, director,
      info: director ? info.get(director.id) ?? null : null,
      connected: !!director && status.connected.includes(director.id),
      writable: director?.mode === "approve" || director?.mode === "auto" || director?.mode === "bypass",
      rev, approvals, propose, addDriver, settle, refreshStatus,
      openApprovals: () => setDrawer(true),
      runSetup: () => {
        void api.finishSetup(false).then(refreshStatus, (e) => toast.error(errText(e)));
        setEntered(false);
      },
      go: setView,
      selected, select: setSelected, inspectorTab, setInspectorTab, shownTab, reportShownTab, reportFocus: setFocus, chat, openChat, programFocus, program,
    };
  }, [status, info, rev, approvals, propose, addDriver, settle, refreshStatus, selected, inspectorTab, shownTab, chat, openChat, programFocus, program]);

  // Tell the backend what is on screen, so "this device" means something to an assistant.
  // Debounced: arrowing down the tree shouldn't be a call per row.
  const [dirId, dirName] = [shell?.director?.id, shell?.director?.name];
  const context = useMemo<UiContext>(() => {
    const design = entered && view === "design";
    return {
      view: entered ? view : "connect",
      director: dirId && dirName ? { id: dirId, name: dirName } : null,
      item: design ? focus : null,
      inspector_tab: design && focus ? shownTab : null,
    };
  }, [entered, view, dirId, dirName, focus, shownTab]);
  useEffect(() => {
    const t = setTimeout(() => void api.setUiContext(context).catch(() => {}), 250);
    return () => clearTimeout(t);
  }, [context]);

  // What each command in lib/keymap does now. `enabled`: its keys work; `hidden`: the palette
  // leaves it out (Undo with nothing to undo still answers its key, with a note).
  const undoT = undoTarget(approvals, activeId);
  const redoT = redoTarget(approvals, activeId);
  const connected = !!shell?.connected;
  const handlers = useMemo(() => {
    const onProject = (what: string, f: () => void) => () => {
      if (!connected) toast.message(`Connect to the controller to ${what}.`);
      else f();
    };
    const undoLike = (target: typeof undoT, none: string) => onProject("undo changes", () => {
      if (!target) return void toast.message(none);
      if (!shell?.writable) return void toast.message("This controller is read-only in openComposer: nothing to undo here.");
      void settle(api.undoChange(target.id));
    });
    const h: Record<CommandId, { run: () => void; enabled: boolean; hidden?: boolean }> = {
      palette: { enabled: true, run: () => setPalette((p) => ({ open: !(p.open && p.mode === "all"), mode: "all" })) },
      // The Agent page is the conversation itself, with its own box: the bar steps aside there.
      ask: { enabled: entered && view !== "agent", run: () => bar.current?.toggle() },
      find: { enabled: entered, run: () => setPalette((p) => ({ open: !(p.open && p.mode === "project"), mode: "project" })) },
      shortcuts: { enabled: true, run: () => setSheet((o) => !o) },
      settings: { enabled: entered, run: () => setView("settings") },
      bug: { enabled: true, run: () => setBug(true) },
      switch: { enabled: entered, run: () => setEntered(false) },
      undo: { enabled: entered, hidden: !undoT || !shell?.writable, run: undoLike(undoT, "Nothing to undo.") },
      redo: { enabled: entered, hidden: !redoT || !shell?.writable, run: undoLike(redoT, "Nothing to redo.") },
      backup: {
        enabled: entered, hidden: !connected, run: onProject("back up", () => {
          toast.promise(api.backupNow(false), {
            loading: "Backing up the project…",
            success: (b) => (b.note ? `Saved ${b.file} (project only): ${b.note}` : `Saved ${b.file}`),
            error: (e) => errText(e),
          });
        }),
      },
      refresh: {
        enabled: entered, hidden: !connected, run: onProject("refresh", () => {
          toast.promise(api.refreshProject().then((r) => { setRev((x) => x + 1); return r; }), {
            loading: "Reading the project again…",
            success: (r) => `Read ${r.items} items of ${r.project}`,
            error: (e) => errText(e),
          });
        }),
      },
      approvals: { enabled: true, run: () => setDrawer(true) },
      "page:design": { enabled: entered, run: () => setView("design") },
      "page:cameras": { enabled: entered, run: () => setView("cameras") },
      "page:network": { enabled: entered, run: () => setView("network") },
      "page:system": { enabled: entered, run: () => setView("system") },
      "page:programming": { enabled: entered, run: () => setView("programming") },
      "page:drivers": { enabled: entered, run: () => setView("drivers") },
      "page:agent": { enabled: entered, run: () => setView("agent") },
      "page:backups": { enabled: entered, run: () => setView("backups") },
      "page:reports": { enabled: entered, run: () => setView("reports") },
      "page:activity": { enabled: entered, run: () => setView("activity") },
      "page:settings": { enabled: entered, run: () => setView("settings") },
    };
    return h;
  }, [entered, view, connected, undoT, redoT, shell?.writable, settle]);

  // The palette's last row: the bar opens with the question sent, and takes focus once the
  // palette has closed (before that, the palette keeps focus inside itself).
  const askAgent = useCallback((t: string) => bar.current?.ask(t), []);
  const focusBar = useCallback(() => bar.current?.focus(), []);

  // One listener for every shortcut. The browser's own meaning of a key we use (Cmd+R reloads,
  // Cmd+S saves the page) is always suppressed, even when the command can't run right now.
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      const c = commandFor(e, isMac);
      if (!c || (!c.inFields && typing(e))) return;
      e.preventDefault();
      if (e.repeat) return;
      if (c.id !== "palette" && c.id !== "find") setPalette((p) => (p.open ? { ...p, open: false } : p));
      const h = handlersRef.current[c.id];
      if (h.enabled) h.run();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // What the palette offers besides the project: commands that can run now, and connecting.
  const directors = status?.config.directors;
  const connectedIds = status?.connected;
  const actions = useMemo<PaletteEntry[]>(() => {
    const out: PaletteEntry[] = [];
    for (const c of COMMANDS) {
      const h = handlers[c.id];
      if (c.id === "palette" || !h.enabled || h.hidden) continue;
      const k = keysOf(c, isMac)[0];
      out.push({
        key: `cmd:${c.id}`, group: c.group === "Pages" ? "Pages" : "Actions", title: c.title, words: c.keywords,
        shortcut: k ? formatCombo(k, isMac) : undefined, run: h.run,
      });
    }
    for (const d of directors ?? []) {
      if (d.id === activeId && connectedIds?.includes(d.id) && entered) continue;
      out.push({
        key: `connect:${d.id}`, group: "Actions", title: `Connect to ${d.name}`, sub: d.host, words: "controller director",
        run: () => {
          toast.promise((async () => {
            await api.connect(d.id);
            await api.setActiveDirector(d.id);
            refreshStatus();
            setEntered(true);
            setView("design");
            setRev((r) => r + 1);
          })(), { loading: `Connecting to ${d.name}…`, success: `Connected to ${d.name}`, error: (e) => errText(e) });
        },
      });
    }
    return out;
  }, [handlers, directors, connectedIds, activeId, entered, refreshStatus]);

  // Before anything else opens: a newer version is put to the person while nothing is
  // connected yet, so updating loses nothing.
  const launch = useLaunchUpdate(status?.config ?? null);
  const whatsNew = useWhatsNew();

  // Timings (lib/perf): the first real screen, opening a project, each page, each item shown.
  const drawn = !!shell && launch.phase === "ready";
  useEffect(() => { if (drawn) booted(); }, [drawn]);
  // Your place: each page's scroll while the window is open, the Design selection per controller.
  useKeepScroll(entered ? view : "");
  useRememberSelection(activeId, entered, selected, setSelected);
  const opened = useRef(false);
  useEffect(() => {
    if (!entered) { opened.current = false; return; }
    begin(`${opened.current ? "route" : "open"}:${view}`);
    opened.current = true;
  }, [entered, view]);
  useEffect(() => { if (entered && selected != null) begin("inspector"); }, [entered, selected]);
  // The other pages' code, while idle, so their first visit doesn't wait on a download.
  useEffect(() => { if (entered) prefetchPages(); }, [entered]);

  if (!shell || launch.phase !== "ready") {
    return (
      <div className="boot">
        {error ? <Failure error={error} retry={refreshStatus} />
          : launch.phase === "offer" && launch.found ? <Suspense fallback={null}><UpdateDialog status={launch.found} onDone={launch.done}
            installOnQuit={status?.config.updates?.install_on_quit ?? true} /></Suspense>
          : <Loading spinner what={shell ? "Checking for updates" : "Starting"} />}
      </div>
    );
  }

  return (
    <Dialogs>
      <div className="app">
        <div className="tabs">
          <Logo />
          {/* No project is open on the connect screen, so there are no pages to switch to. */}
          {entered && VIEWS.map((v) => (
            <button key={v.id} className={view === v.id ? "on" : ""} onClick={() => setView(v.id)} onPointerEnter={() => void prefetch(v.id)} onFocus={() => void prefetch(v.id)}>{v.label}</button>
          ))}
          <span className="grow" />
          <button className="bell" onClick={handlers.palette.run} title={`Search and commands (${formatCombo("Mod+K", isMac)})`} aria-label="Search and commands">
            <Search size={14} strokeWidth={1.8} /><span className="kbd-tab">{formatCombo("Mod+K", isMac)}</span>
          </button>
          {entered && <DirectorPicker status={shell.status} info={info} onManage={() => setView("settings")} onSwitch={() => setEntered(false)} />}
          <BugButton onClick={() => setBug(true)} />
          <ApprovalsBell pending={pending} onClick={() => setDrawer(true)} />
        </div>

        <div className="work">
          {!entered ? (
            <ConnectScreen status={shell.status} info={info} onChanged={refreshStatus}
              firstRun={!shell.status.config.setup_done && shell.status.config.directors.length === 0}
              onEnter={() => { setEntered(true); setView("design"); setRev((r) => r + 1); }} />
          ) : (
            <PageBoundary key={view}>
            <Suspense fallback={<Loading />}>
              {view === "design" ? <DesignPage shell={shell} />
                : view === "cameras" ? <CamerasPage shell={shell} />
                : view === "network" ? <NetworkPage shell={shell} />
                : view === "system" ? <SystemPage shell={shell} />
                : view === "programming" ? <ProgrammingPage shell={shell} />
                : view === "drivers" ? <DriversPage shell={shell} />
                : view === "agent" ? <AgentPage shell={shell} />
                : view === "backups" ? <BackupsPage shell={shell} />
                : view === "reports" ? <ReportsPage shell={shell} />
                : view === "activity" ? <ActivityPage />
                : <SettingsPage shell={shell} />}
            </Suspense>
            </PageBoundary>
          )}
        </div>

        {entered && <Suspense fallback={null}><AgentBar ref={bar} shell={shell} page={VIEWS.find((v) => v.id === view)?.label ?? "This page"}
          focus={view === "design" ? focus : null} actions={actions} hidden={view === "agent"} /></Suspense>}
        <StatusBar status={shell.status} info={shell.info} />
        <ApprovalsDrawer approvals={approvals} open={drawer} onOpenChange={setDrawer} />
        <McpAuthPrompt />
        <UpdateToasts skipped={shell.status.config.updates?.skipped ?? null} pending={pending}
          installOnQuit={shell.status.config.updates?.install_on_quit ?? true} />
        {whatsNew.news && <Suspense fallback={null}><WhatsNewDialog news={whatsNew.news} onClose={whatsNew.dismiss} /></Suspense>}
          <BugReportDialog open={bug} onOpenChange={setBug} />
          <CommandPalette open={palette.open} mode={palette.mode} onOpenChange={(open) => setPalette((p) => ({ ...p, open }))}
            onAsk={entered ? askAgent : undefined} onAskClosed={focusBar}
            actions={actions} shell={entered ? shell : null} project={entered} />
          <ShortcutsSheet open={sheet} onOpenChange={setSheet} />
          <CrashOffer />
          <Toaster theme={mode} richColors position="bottom-right" closeButton />
      </div>
    </Dialogs>
  );
}
