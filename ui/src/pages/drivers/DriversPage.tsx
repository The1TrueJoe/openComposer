/** The Drivers page: the driver library (browse the online sources, download into the library;
 *  `LibraryTab`) and driver development: the user's driver projects (folders on this computer), each built,
 *  pushed to the controller, tested on a device and, for an Open C4 Drivers driver, sent back
 *  as a pull request. New projects come from Finite Labs' template, run with the user's own
 *  copier. Every call is the MCP tool of the same name, so an assistant can do all of it too. */

import { FolderOpen, FolderPlus, Hammer, Plus, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { devApi, errText, type DevTools, type DriverProject } from "../../api";
import { Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Switch, Tabs } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickDir } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { BuildTab, planText } from "./BuildTab";
import { BenchTab } from "./BenchTab";
import { LibraryTab } from "./LibraryTab";
import { NewDriverDialog } from "./NewDriverDialog";
import { SourceTab } from "./SourceTab";
import { TestsTab } from "./TestsTab";

type Tab = "build" | "bench" | "tests" | "source";
type PageTab = "projects" | "library";

export function DriversPage({ shell }: { shell: Shell }) {
  const [tab, setTab] = useState<PageTab>("projects");
  return (
    <div className="page">
      <Tabs className="page-tabs" value={tab} onChange={setTab}
            tabs={[{ id: "projects", label: "Driver projects" }, { id: "library", label: "Library" }]} />
      <div className="page-fill">{tab === "library" ? <LibraryTab /> : <Projects shell={shell} />}</div>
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
