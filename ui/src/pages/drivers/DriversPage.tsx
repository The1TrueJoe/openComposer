/** The Drivers page: everything about drivers in one place. My drivers (installed on the
 *  controller and in the library on this computer), Search (across those, Control4's database
 *  and the Open C4 Drivers registry, with "Add to room…", the same as Design's Items), the
 *  Library (browse the online sources, download into the library; `LibraryTab`), Updates
 *  (`DriverUpdates`, with the schedule), and Develop: the user's driver projects (folders on
 *  this computer), each built, pushed to the controller, tested on a device and, for an Open
 *  C4 Drivers driver, sent back as a pull request. New projects come from Finite Labs'
 *  template, run with the user's own copier. Every call is the MCP tool of the same name, so an
 *  assistant can do all of it too. */

import { FileUp, FolderOpen, FolderPlus, Hammer, Plus, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, devApi, errText, type DevTools, type DriverProject } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Switch, Tabs } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickDir } from "../../lib/files";
import { TABS } from "../../lib/nav";
import { usePageTab } from "../../lib/pageTab";
import { indexTree, ofKind } from "../../lib/project";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { DriverSearch, type Query } from "../design/DriverSearch";
import { importDriverFiles, pickDriverFiles, useAddDriver, useDriverSources } from "../design/driverSources";
import { MyDrivers } from "../design/MyDrivers";
import { BuildTab, planText } from "./BuildTab";
import { BenchTab } from "./BenchTab";
import { DriverUpdates } from "./DriverUpdates";
import { LibraryTab } from "./LibraryTab";
import { NewDriverDialog } from "./NewDriverDialog";
import { SourceTab } from "./SourceTab";
import { TestsTab } from "./TestsTab";

type Tab = "build" | "bench" | "tests" | "source";
const PAGE_TABS = ["mine", "search", "library", "updates", "develop"] as const;
type PageTab = (typeof PAGE_TABS)[number];

export function DriversPage({ shell }: { shell: Shell }) {
  const [tab, setTab] = usePageTab<PageTab>(shell, "drivers", PAGE_TABS, "mine");
  return (
    <div className="page">
      <Tabs className="page-tabs" value={tab} onChange={setTab}
            tabs={TABS.drivers!.map((t) => ({ id: t.id as PageTab, label: t.label }))} />
      <div className="page-fill">
        {tab === "library" ? <LibraryTab />
          : tab === "updates" ? <DriverUpdates shell={shell} />
          : tab === "develop" ? <Projects shell={shell} />
          : <AtHand key={tab} shell={shell} search={tab === "search"} />}
      </div>
    </div>
  );
}

/** My drivers and Search: the same lists Design's Items pane shows, on a whole page. Adding
 *  asks for the room, then shows the new device in Design. */
function AtHand({ shell, search }: { shell: Shell; search: boolean }) {
  const [libRev, setLibRev] = useState(0);
  const { controller, local } = useDriverSources(shell, libRev);
  const tree = useLoad(() => api.tree(), [shell.rev, shell.director?.id]);
  const rooms = useMemo(() => ofKind(indexTree(tree.data?.tree ?? null), "room").map((r) => ({ id: r.node.id, name: r.node.name, location: r.location })), [tree.data]);
  const onAdded = useCallback((id: number) => { shell.select(id); shell.go("design"); }, [shell]);
  const { add, element } = useAddDriver(shell, rooms, null, onAdded);
  const [picked, setPicked] = useState<string | null>(null);
  const [query, setQuery] = useState<Query>({ text: "", type: null });
  const importFiles = async (expect?: string) => {
    const done = await importDriverFiles(await pickDriverFiles(expect));
    if (done.changed) { setLibRev((n) => n + 1); setPicked(done.rooms[0] ?? null); }
  };
  return (
    <div className="panel drivers-at-hand">
      <div className="filters">
        <span className="dim small grow">{search
          ? "Search the controller's drivers, the library on this computer, Control4's online database and the Open C4 Drivers registry."
          : "The drivers on the controller and in the library on this computer, by category. Double-click one to add it to a room."}</span>
        <Tip text="Copy driver files (.c4z, .c4i) into the library on this computer">
          <button className="act" onClick={() => void importFiles()}><FileUp size={14} strokeWidth={1.8} />Import driver files…</button>
        </Tip>
      </div>
      <div className="add-pane">
        {search
          ? <DriverSearch shell={shell} local={local} controllerError={controller.error} query={query} onQuery={setQuery}
                          picked={picked} onPick={setPicked} room={null} add={add} focus={0} onImport={(f) => importFiles(f)} />
          : <MyDrivers shell={shell} local={local} controllerError={controller.error} loading={controller.loading && !controller.data}
                       picked={picked} onPick={setPicked} room={null} add={add} />}
      </div>
      {element}
    </div>
  );
}

function Projects({ shell }: { shell: Shell }) {
  const list = useLoad(() => devApi.projects(), [shell.director?.id, shell.rev]);
  const tools = useLoad(() => devApi.tools(), []);
  const [sel, setSel] = useState<string | null>(null);
  const [making, setMaking] = useState(false);
  const projects = list.data?.projects ?? [];
  const current = projects.find((p) => p.path === sel) ?? projects[0] ?? null;

  const add = async () => {
    const path = await pickDir("Choose a driver folder");
    if (!path) return;
    try {
      await devApi.addProject(path);
      setSel(path);
      list.reload();
    } catch (e) {
      toast.error(errText(e));
    }
  };

  return (
    <Panes id="drivers">
      <SidePane id="driver-projects" side="left" title="Driver projects" defaultSize={280} minSize={220} maxSize={440}
        actions={<button className="icon-btn" aria-label="Refresh" onClick={list.reload}><RefreshCw size={14} strokeWidth={1.8} /></button>}>
        <div className="panel-body">
          <div className="dd-list" role="listbox" aria-label="Driver projects">
            {projects.map((p) => (
              <button key={p.path} role="option" aria-selected={current?.path === p.path}
                className={cx("dd-item", current?.path === p.path && "sel")} onClick={() => setSel(p.path)}>
                <b>{p.name}</b>
                <small>{p.registry ? `Open C4 Drivers: ${p.registry.upstream}` : planText(p.build)}</small>
                {p.watching.on && <small className="dd-watch">Watching for saves</small>}
              </button>
            ))}
            {!projects.length && !list.loading && <p className="dim small pad">No driver projects yet.</p>}
          </div>
          <div className="dd-list-acts">
            <button className="act primary" onClick={() => setMaking(true)}><Plus size={14} strokeWidth={1.8} />New driver…</button>
            <button className="act" onClick={add}><FolderPlus size={14} strokeWidth={1.8} />Add folder…</button>
          </div>
        </div>
      </SidePane>
      <Grip />
      <MainPane id="driver-project">
        {list.error && !list.data ? <div className="pad"><Failure error={list.error} retry={list.reload} /></div>
          : !list.data ? <Loading what="Reading your driver projects" />
          : current ? <Project key={current.path} p={current} connected={list.data.connected} reload={list.reload} />
          : <Intro tools={tools.data} onNew={() => setMaking(true)} onAdd={add} />}
      </MainPane>
      {making && (
        <NewDriverDialog tools={tools.data} onClose={() => setMaking(false)}
          onMade={(path) => { setMaking(false); setSel(path); list.reload(); }} />
      )}
    </Panes>
  );
}

function Intro({ tools, onNew, onAdd }: { tools?: DevTools; onNew: () => void; onAdd: () => void }) {
  return (
    <div className="placeholder dd-intro">
      <Hammer size={24} strokeWidth={1.5} />
      <p>Write a driver here: build it, put it on the controller, and test it on a device.</p>
      <p className="dim small">
        New drivers start from the <a href={tools?.template.url ?? "https://github.com/finitelabs/control4-driver-template"}>Control4 driver template</a> by{" "}
        <a href={tools?.template.author_url ?? "https://github.com/finitelabs"}>Finite Labs</a>. It is AGPL-3.0, and so is a driver made from it.
      </p>
      <div className="dd-row">
        <button className="act primary" onClick={onNew}><Plus size={14} strokeWidth={1.8} />New driver…</button>
        <button className="act" onClick={onAdd}><FolderOpen size={14} strokeWidth={1.8} />Add a folder you have…</button>
      </div>
    </div>
  );
}

function Project({ p, connected, reload }: { p: DriverProject; connected: boolean; reload: () => void }) {
  const [tab, setTab] = useState<Tab>("build");
  const tabs: { id: Tab; label: string }[] = [
    { id: "build", label: "Build" },
    { id: "bench", label: "Test bench" },
    { id: "tests", label: p.tests ? `Tests (${p.tests})` : "Tests" },
    ...(p.registry ? [{ id: "source" as Tab, label: "Pull request" }] : []),
  ];
  const [watching, setWatching] = useState(p.watching.on);
  useEffect(() => setWatching(p.watching.on), [p.watching.on]);

  const watch = useCallback(async (on: boolean) => {
    setWatching(on);
    try {
      const r = await devApi.watch(p.path, on);
      if (on && r.note) toast.success("Watching for saves", { description: r.note });
      reload();
    } catch (e) {
      setWatching(!on);
      toast.error(errText(e));
    }
  }, [p.path, reload]);

  return (
    <div className="panel dd-project">
      <header className="dd-head">
        <div className="dd-title">
          <b>{p.name}</b>
          <span className="dim small mono">{p.path}</span>
        </div>
        <span className="grow" />
        <label className="inline-switch">
          <Switch checked={watching} disabled={!connected} onCheckedChange={watch} label="Rebuild and push on save" />
          Rebuild and push on save
        </label>
        <button className="act quiet" onClick={async () => {
          try { await devApi.removeProject(p.path); reload(); } catch (e) { toast.error(errText(e)); }
        }}>Remove from list</button>
      </header>
      {!p.exists && <p className="dd-warn">This folder isn't there any more.</p>}
      <Tabs tabs={tabs} value={tab} onChange={setTab} />
      <div className="panel-body dd-body">
        {tab === "build" ? <BuildTab p={p} connected={connected} reload={reload} />
          : tab === "bench" ? <BenchTab p={p} connected={connected} />
          : tab === "tests" ? <TestsTab p={p} connected={connected} reload={reload} />
          : <SourceTab p={p} />}
      </div>
    </div>
  );
}
