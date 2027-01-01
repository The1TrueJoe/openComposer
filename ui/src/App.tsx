import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PageBoundary } from "./components/PageBoundary";
import { Toaster, toast } from "sonner";
import { api, errText, inTauri, type AddDriverArgs, type AppStatus, type Approval, type DirectorInfo, type Op, type Outcome, type ServiceStatus, type UiContext } from "./api";
import { ApprovalsBell, ApprovalsDrawer } from "./components/ApprovalsDrawer";
import { Rail, TopBar, resolveMenus, useRailCompact, type CommandState } from "./components/AppShell";
import { BugButton, BugReportDialog } from "./components/BugReport";
import type { AgentBarHandle } from "./components/AgentBar";
import type { PaletteEntry, PaletteMode } from "./components/CommandPalette";
import { CrashOffer } from "./components/CrashReport";
import { Dialogs } from "./components/Dialogs";
import { ConnectScreen } from "./components/connect";
import { McpAuthPrompt } from "./components/McpAuth";
import { UpdateToasts, useLaunchUpdate, useWhatsNew } from "./components/updates";
import { DirectorPicker, Failure, Loading, Logo, StatusBar } from "./components/shell";
import { placeLabel, resolvePlace, samePlace, type Place } from "./lib/nav";
import { trackJob, useJobs } from "./lib/jobs";
import { resetDriverIcons } from "./lib/driverIcons";
import { INSPECTOR_TABS, type FocusItem, type InspectorTab, type ProgramFocus, type Shell, type View } from "./lib/shell";
import { fieldClick, type FieldClick } from "./lib/field";
import { cx, isMac, NO_PASTE, pasteHere, typing, useBackendEvent, useFollow } from "./lib/ui";
import { COMMAND, COMMANDS, commandFor, formatCombo, keysOf, type CommandId } from "./lib/keymap";
import { redoTarget, undoTarget } from "./lib/history";
import { useResolvedMode } from "./lib/appearance";
import { begin, booted } from "./lib/perf";
import { useKeepScroll, useRememberSelection } from "./lib/place";
import { prefetch, prefetchPages } from "./lib/prefetch";
import { setScope } from "./lib/query";

// One chunk per tab: only one is on screen, and the agent's markdown and the settings forms
// don't need to be parsed before the project tree can draw.
const HomePage = lazy(() => import("./pages/home/HomePage").then((m) => ({ default: m.HomePage })));
// The agent bar shows only inside a project, never on the connect screen.
const AgentBar = lazy(() => import("./components/AgentBar").then((m) => ({ default: m.AgentBar })));
// F1's sheet: it reads every list of keys, the item commands' action facts included.
const ShortcutsSheet = lazy(() => import("./components/Shortcuts").then((m) => ({ default: m.ShortcutsSheet })));
// A text field's right-click menu: its code loads on the first right-click that wants it.
const FieldMenu = lazy(() => import("./components/FieldMenu").then((m) => ({ default: m.FieldMenu })));
const DesignPage = lazy(() => import("./pages/design/DesignPage").then((m) => ({ default: m.DesignPage })));
const CamerasPage = lazy(() => import("./pages/cameras/CamerasPage").then((m) => ({ default: m.CamerasPage })));
const NetworkPage = lazy(() => import("./pages/network/NetworkPage").then((m) => ({ default: m.NetworkPage })));
const SystemPage = lazy(() => import("./pages/system/SystemPage").then((m) => ({ default: m.SystemPage })));
const ProgrammingPage = lazy(() => import("./pages/programming/ProgrammingPage").then((m) => ({ default: m.ProgrammingPage })));
const DriversPage = lazy(() => import("./pages/drivers/DriversPage").then((m) => ({ default: m.DriversPage })));
const AgentPage = lazy(() => import("./pages/agent/AgentPage").then((m) => ({ default: m.AgentPage })));
const BackupsPage = lazy(() => import("./pages/backups/BackupsPage").then((m) => ({ default: m.BackupsPage })));
const ReportsPage = lazy(() => import("./pages/reports/ReportsPage").then((m) => ({ default: m.ReportsPage })));
const HistoryPage = lazy(() => import("./pages/history/HistoryPage").then((m) => ({ default: m.HistoryPage })));
const UpdateDialog = lazy(() => import("./components/UpdateWindows").then((m) => ({ default: m.UpdateDialog })));
const WhatsNewDialog = lazy(() => import("./components/UpdateWindows").then((m) => ({ default: m.WhatsNewDialog })));
// Not needed to draw the first screen; rendered at once, so its chunk arrives right after it.
const CommandPalette = lazy(() => import("./components/CommandPalette").then((m) => ({ default: m.CommandPalette })));
const SettingsPage = lazy(() => import("./pages/settings/SettingsPage").then((m) => ({ default: m.SettingsPage })));

/** Where the help pages are. */
const DOCS = "https://the1truejoe.github.io/openComposer/docs/";
/** A command fired by both its key and the Mac's menu bar (which may both see one press) runs once. */
const TWICE_MS = 150;

const UI_SOURCE = "You (openComposer)";

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const mode = useResolvedMode();
  const [error, setError] = useState<string | null>(null);
  // Where the window is, and where it has been: Back and Forward walk this list.
  const [trail, setTrail] = useState<{ list: Place[]; at: number }>({ list: [{ view: "home" }], at: 0 });
  const place = trail.list[trail.at];
  const view = place.view;
  const go = useCallback((v: View, tab?: string | null) => {
    const to = resolvePlace(v, tab) ?? { view: v };
    setTrail((t) => {
      if (samePlace(t.list[t.at], to)) return t;
      const list = [...t.list.slice(0, t.at + 1), to].slice(-50);
      return { list, at: list.length - 1 };
    });
  }, []);
  const step = useCallback((d: -1 | 1) => setTrail((t) => {
    const at = Math.min(t.list.length - 1, Math.max(0, t.at + d));
    return at === t.at ? t : { ...t, at };
  }), []);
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
    const inspector = !!c.tab && (INSPECTOR_TABS as readonly string[]).includes(c.tab);
    if (c.item != null) {
      setSelected(c.item);
      go("design");
    } else if (c.view) {
      // A page and one of its tabs; an old page name goes where it moved (lib/nav).
      const p = resolvePlace(c.view, inspector ? null : c.tab);
      if (p) go(p.view, p.tab);
    }
    if (inspector) setInspectorTab(c.tab as InspectorTab);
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
  const openChat = useCallback((id: string) => { setChat(id); go("agent"); }, [go]);
  const [programFocus, setProgramFocus] = useState<ProgramFocus | null>(null);
  const program = useCallback((f: ProgramFocus) => { setProgramFocus(f); go("programming", "editor"); }, [go]);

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
      go, place,
      selected, select: setSelected, inspectorTab, setInspectorTab, shownTab, reportShownTab, reportFocus: setFocus, chat, openChat, programFocus, program,
    };
  }, [status, info, rev, approvals, propose, addDriver, settle, refreshStatus, go, place, selected, inspectorTab, shownTab, chat, openChat, programFocus, program]);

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

  // What each command in lib/keymap does now. `enabled`: its keys and menu items work;
  // `hidden`: the palette leaves it out (Undo with nothing to undo still answers its key, with a note).
  const undoT = undoTarget(approvals, activeId);
  const redoT = redoTarget(approvals, activeId);
  const connected = !!shell?.connected;
  const [compact, toggleRail] = useRailCompact();
  // Whether a text field has the focus: Cut, Paste and Delete act on it.
  // Until the field menu's code is here, this catches the right-click that asks for it.
  const [fieldFirst, setFieldFirst] = useState<FieldClick | null>(null);
  useEffect(() => {
    if (fieldFirst) return;
    const on = (e: MouseEvent) => {
      const c = fieldClick(e);
      if (!c) return;
      e.preventDefault();
      setFieldFirst(c);
    };
    document.addEventListener("contextmenu", on);
    return () => document.removeEventListener("contextmenu", on);
  }, [fieldFirst]);
  const [editing, setEditing] = useState(false);
  useEffect(() => {
    const check = () => {
      const t = document.activeElement as HTMLElement | null;
      setEditing(!!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable));
    };
    document.addEventListener("focusin", check);
    document.addEventListener("focusout", check);
    return () => { document.removeEventListener("focusin", check); document.removeEventListener("focusout", check); };
  }, []);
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
    // The Edit menu clicked in the window: the field that had the focus still has it.
    const edit = (cmd: string) => () => void document.execCommand(cmd);
    const open = (url: string) => () => void api.openUrl(url).catch((e) => toast.error(errText(e)));
    const h: Partial<Record<CommandId, CommandState>> = {
      palette: { enabled: true, run: () => setPalette((p) => ({ open: !(p.open && p.mode === "all"), mode: "all" })) },
      // The Agent page is the conversation itself, with its own box: the bar steps aside there.
      ask: { enabled: entered && view !== "agent", run: () => bar.current?.toggle() },
      find: { enabled: entered, run: () => setPalette((p) => ({ open: !(p.open && p.mode === "project"), mode: "project" })) },
      shortcuts: { enabled: true, run: () => setSheet((o) => !o) },
      settings: { enabled: entered, run: () => go("settings") },
      bug: { enabled: true, run: () => setBug(true) },
      feature: { enabled: true, run: open("https://github.com/The1TrueJoe/openComposer/issues/new?template=feature_request.yml") },
      logs: { enabled: true, run: () => void api.openLogsDir().catch((e) => toast.error(errText(e))) },
      docs: { enabled: true, run: open(DOCS) },
      switch: { enabled: entered, run: () => setEntered(false) },
      setup: { enabled: true, run: () => shell?.runSetup() },
      back: { enabled: entered && trail.at > 0, run: () => step(-1) },
      forward: { enabled: entered && trail.at < trail.list.length - 1, run: () => step(1) },
      rail: { enabled: entered, run: toggleRail },
      fullscreen: {
        enabled: true, run: () => {
          if (inTauri) {
            void import("@tauri-apps/api/window").then(async ({ getCurrentWindow }) => {
              const w = getCurrentWindow();
              await w.setFullscreen(!(await w.isFullscreen()));
            }).catch((e) => toast.error(errText(e)));
          } else if (document.fullscreenElement) void document.exitFullscreen();
          else void document.documentElement.requestFullscreen().catch(() => {});
        },
      },
      undo: { enabled: entered && !!undoT && !!shell?.writable, hidden: !undoT || !shell?.writable, run: undoLike(undoT, "Nothing to undo.") },
      redo: { enabled: entered && !!redoT && !!shell?.writable, hidden: !redoT || !shell?.writable, run: undoLike(redoT, "Nothing to redo.") },
      cut: { enabled: editing, hidden: true, run: edit("cut") },
      copy: { enabled: true, hidden: true, run: edit("copy") },
      paste: {
        enabled: editing, hidden: true, run: () => {
          void pasteHere().catch(() => toast.message(NO_PASTE));
        },
      },
      delete: { enabled: editing, hidden: true, run: edit("delete") },
      selectAll: { enabled: true, hidden: true, run: edit("selectAll") },
      backup: {
        enabled: entered && connected, hidden: !connected, run: onProject("back up", () => {
          toast.promise(trackJob("Backing up the project", api.backupNow(false)), {
            loading: "Backing up the project…",
            success: (b) => (b.note ? `Saved ${b.file} (project only): ${b.note}` : `Saved ${b.file}`),
            error: (e) => errText(e),
          });
        }),
      },
      refresh: {
        enabled: entered && connected, hidden: !connected, run: onProject("refresh", () => {
          toast.promise(trackJob("Reading the project", api.refreshProject()).then((r) => { setRev((x) => x + 1); return r; }), {
            loading: "Reading the project again…",
            success: (r) => `Read ${r.items} items of ${r.project}`,
            error: (e) => errText(e),
          });
        }),
      },
      approvals: { enabled: true, run: () => setDrawer(true) },
    };
    for (const c of COMMANDS) {
      if (c.id.startsWith("page:")) h[c.id] = { enabled: entered, run: () => go(c.id.slice(5) as View) };
      else if (c.id.startsWith("place:")) {
        const [v, tab] = c.id.slice(6).split("/");
        h[c.id] = { enabled: entered, run: () => go(v as View, tab) };
      }
    }
    return h as Record<CommandId, CommandState>;
  }, [entered, view, connected, undoT, redoT, shell, settle, go, step, trail, toggleRail, editing]);

  // A command from a key or a menu. The Mac's menu bar takes its accelerators before the page
  // sees them, but a key may still reach both: whichever comes second within a moment is dropped.
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;
  const lastRun = useRef(new Map<string, number>());
  const runCommand = useCallback((id: CommandId, from: "key" | "menu") => {
    const now = performance.now();
    if (now - (lastRun.current.get(id) ?? -Infinity) < TWICE_MS) return;
    lastRun.current.set(id, now);
    if (id !== "palette" && id !== "find") setPalette((p) => (p.open ? { ...p, open: false } : p));
    // The Mac's Cmd+Z goes to the menu bar first: in a text field it is the field's own undo.
    const t = document.activeElement as HTMLElement | null;
    const field = !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable);
    if (from === "menu" && field && (id === "undo" || id === "redo")) return void document.execCommand(id);
    const h = handlersRef.current[id];
    if (h?.enabled) h.run();
  }, []);

  // The palette's last row: the bar opens with the question sent, and takes focus once the
  // palette has closed (before that, the palette keeps focus inside itself).
  const askAgent = useCallback((t: string) => bar.current?.ask(t), []);
  const focusBar = useCallback(() => bar.current?.focus(), []);

  // One listener for every shortcut. The browser's own meaning of a key we use (Cmd+R reloads,
  // Cmd+S saves the page) is always suppressed, even when the command can't run right now.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      const c = commandFor(e, isMac);
      if (!c || (!c.inFields && typing(e))) return;
      e.preventDefault();
      if (e.repeat) return;
      runCommand(c.id, "key");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [runCommand]);

  // What the palette offers besides the project: commands that can run now, and connecting.
  const directors = status?.config.directors;
  const connectedIds = status?.connected;
  const connectTo = useCallback((d: { id: string; name: string }) => {
    toast.promise((async () => {
      await api.connect(d.id);
      await api.setActiveDirector(d.id);
      refreshStatus();
      setEntered(true);
      go("home");
      setRev((r) => r + 1);
    })(), { loading: `Connecting to ${d.name}…`, success: `Connected to ${d.name}`, error: (e) => errText(e) });
  }, [refreshStatus, go]);
  const actions = useMemo<PaletteEntry[]>(() => {
    const out: PaletteEntry[] = [];
    for (const c of COMMANDS) {
      const h = handlers[c.id];
      if (c.id === "palette" || !h.enabled || h.hidden) continue;
      const k = keysOf(c, isMac)[0];
      out.push({
        key: `cmd:${c.id}`, group: c.group === "Pages" ? "Pages" : c.group === "Places" ? "Places" : c.group === "Settings" ? "Settings" : "Actions",
        title: c.title, words: c.keywords, shortcut: k ? formatCombo(k, isMac) : undefined, run: h.run,
      });
    }
    for (const d of directors ?? []) {
      if (d.id === activeId && connectedIds?.includes(d.id) && entered) continue;
      out.push({ key: `connect:${d.id}`, group: "Actions", title: `Connect to ${d.name}`, sub: d.host, words: "controller director", run: () => connectTo(d) });
    }
    return out;
  }, [handlers, directors, connectedIds, activeId, entered, connectTo]);

  // The application menus: the Mac's own menu bar inside the app, drawn in the window elsewhere.
  const nativeMenus = inTauri && isMac;
  const menuDirectors = useMemo(() => (directors ?? []).map((d) => ({ id: d.id, name: d.name, active: d.id === activeId && !!connectedIds?.includes(d.id) })), [directors, activeId, connectedIds]);
  const menus = useMemo(() => resolveMenus(handlers, menuDirectors, nativeMenus), [handlers, menuDirectors, nativeMenus]);
  useEffect(() => {
    if (!nativeMenus) return;
    // A burst of state changes (connecting, say) rebuilds the bar once.
    const t = setTimeout(() => void api.setAppMenu(menus).catch(() => {}), 60);
    return () => clearTimeout(t);
  }, [menus, nativeMenus]);
  const onMenu = useCallback((id: string) => {
    if (id.startsWith("director:")) {
      const d = directors?.find((x) => x.id === id.slice(9));
      if (d) connectTo(d);
    } else if (COMMAND.has(id as CommandId)) runCommand(id as CommandId, "menu");
  }, [directors, connectTo, runCommand]);
  useBackendEvent("menu", onMenu);

  // The open project's name, for the switcher in the top row.
  const [project, setProject] = useState<string | null>(null);
  useEffect(() => {
    setProject(null);
    if (!entered || !connected) return;
    let live = true;
    api.tree().then((t) => { if (live) setProject(t.project || t.tree?.name || null); }, () => {});
    return () => { live = false; };
  }, [entered, connected, activeId]);

  // Snap One's status for the status bar, while it is turned on (the backend caches it). Nothing
  // pushes it yet, so it is read when the bar appears and again after the event socket reconnects.
  const serviceOn = status?.config.service_status ?? true;
  const [service, setService] = useState<ServiceStatus | null>(null);
  useFollow(() => {
    if (!serviceOn) return void setService(null);
    api.serviceStatus().then(setService, () => setService(null));
  }, String(serviceOn), []);

  // Background work for the status bar: the window's own jobs and the driver library's downloads.
  const jobs = useJobs();
  const [download, setDownload] = useState<{ id: string; label: string; detail: string } | null>(null);
  useBackendEvent("driver-downloads", (j) => setDownload(j.running
    ? { id: j.id, label: j.label, detail: `${j.counts.done + j.counts.skipped + j.counts.failed} of ${j.counts.total}` } : null));
  const running = useMemo(() => [...jobs, ...(download ? [download] : [])], [jobs, download]);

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
      <div className={cx("app", nativeMenus && "native-menus")}>
        <TopBar menus={nativeMenus ? null : menus} onRun={(id) => (id.startsWith("director:") ? onMenu(id) : runCommand(id as CommandId, "menu"))}
          state={handlers} brand={<Logo />}
          switcher={entered && <DirectorPicker status={shell.status} info={info} project={project} onManage={() => go("settings", "directors")} onSwitch={() => setEntered(false)} />}
          right={<><BugButton onClick={() => setBug(true)} /><ApprovalsBell pending={pending} onClick={() => setDrawer(true)} /></>} />

        <div className="body">
          {/* No project is open on the connect screen, so there are no pages to switch to. */}
          {entered && <Rail view={view} onGo={(v) => go(v)} compact={compact} onToggle={toggleRail} badges={{ home: pending || undefined }} onHover={(v) => void prefetch(v)} />}
          <div className="main">
            <div className="work">
              {!entered ? (
                <ConnectScreen status={shell.status} info={info} onChanged={refreshStatus}
                  firstRun={!shell.status.config.setup_done && shell.status.config.directors.length === 0}
                  onEnter={() => { setEntered(true); go("home"); setRev((r) => r + 1); }} />
              ) : (
                <PageBoundary key={view}>
                <Suspense fallback={<Loading />}>
                  {view === "home" ? <HomePage shell={shell} />
                    : view === "design" ? <DesignPage shell={shell} />
                    : view === "cameras" ? <CamerasPage shell={shell} />
                    : view === "network" ? <NetworkPage shell={shell} />
                    : view === "system" ? <SystemPage shell={shell} />
                    : view === "programming" ? <ProgrammingPage shell={shell} />
                    : view === "drivers" ? <DriversPage shell={shell} />
                    : view === "agent" ? <AgentPage shell={shell} />
                    : view === "backups" ? <BackupsPage shell={shell} />
                    : view === "reports" ? <ReportsPage shell={shell} />
                    : view === "history" ? <HistoryPage shell={shell} />
                    : <SettingsPage shell={shell} />}
                </Suspense>
                </PageBoundary>
              )}
            </div>
            {entered && <Suspense fallback={null}><AgentBar ref={bar} shell={shell} page={placeLabel(place)}
              focus={view === "design" ? focus : null} actions={actions} hidden={view === "agent"} /></Suspense>}
          </div>
        </div>

        <StatusBar status={shell.status} info={shell.info} pending={pending} onApprovals={() => setDrawer(true)} jobs={running}
          service={service} onService={() => go("settings", "service-status")} />
        <ApprovalsDrawer approvals={approvals} open={drawer} onOpenChange={setDrawer} />
        <McpAuthPrompt />
        <UpdateToasts skipped={shell.status.config.updates?.skipped ?? null} pending={pending}
          installOnQuit={shell.status.config.updates?.install_on_quit ?? true} />
        {whatsNew.news && <Suspense fallback={null}><WhatsNewDialog news={whatsNew.news} onClose={whatsNew.dismiss} /></Suspense>}
          <BugReportDialog open={bug} onOpenChange={setBug} />
          <Suspense fallback={null}>
            <CommandPalette open={palette.open} mode={palette.mode} onOpenChange={(open) => setPalette((p) => ({ ...p, open }))}
              onAsk={entered ? askAgent : undefined} onAskClosed={focusBar}
              actions={actions} shell={entered ? shell : null} project={entered} />
          </Suspense>
          {sheet && <Suspense fallback={null}><ShortcutsSheet open onOpenChange={setSheet} /></Suspense>}
          {fieldFirst && <Suspense fallback={null}><FieldMenu first={fieldFirst} /></Suspense>}
          <CrashOffer />
          <Toaster theme={mode} richColors position="bottom-right" closeButton />
      </div>
    </Dialogs>
  );
}
