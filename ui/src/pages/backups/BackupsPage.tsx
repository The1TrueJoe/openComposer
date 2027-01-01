import { ArrowRight, Archive, FileDown, GitCompareArrows, HardDriveUpload, MoveRight, Upload } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type BackupInfo, type BackupResult, type LogSource } from "../../api";
import { ContextMenu, opensMenu, useContextMenu, type MenuItem } from "../../components/ContextMenu";
import { itemMenuItems, type Runs } from "../../components/itemMenu";
import { tally } from "../../lib/diff";
import { DiffView } from "../../components/DiffView";
import { Tip, useDialog } from "../../components/Dialogs";
import { Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Select, Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickSavePath } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { bytes, copy, cx, useBackendEvent, useLoad } from "../../lib/ui";
import { MigrationWizard } from "./MigrationWizard";

/** What a backup holds beyond the project and drivers, in a few words. */
function extrasLabel(x: BackupInfo["extras"] | undefined): string[] {
  if (!x) return [];
  return [
    x.media_database && "media database",
    x.identity_database && "identity database",
    x.images > 0 && `${x.images} images`,
    x.announcements > 0 && `${x.announcements} announcements`,
    x.wallpapers > 0 && `${x.wallpapers} wallpapers`,
  ].filter((v): v is string => !!v);
}

/** The .c4p library (backups you took and the restore points taken before every approved
 *  change) and a semantic compare between any two projects, live or saved. Driver updates are
 *  on Drivers › Updates and the system update on System › System update. */
export function BackupsPage({ shell }: { shell: Shell }) {
  const lib = useLoad(() => api.listBackups().then((r) => r.backups), []);
  const [list, setList] = useState<BackupInfo[] | null>(null);
  const backups = list ?? lib.data ?? [];
  useBackendEvent("backups", setList);

  const [saving, setSaving] = useState(false);
  // What the last "Back up now" left out, kept on screen: a toast is gone before anyone acts on it.
  const [lastSaved, setLastSaved] = useState<BackupResult | null>(null);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("live");
  const [runtime, setRuntime] = useState(false);
  const [result, setResult] = useState<Awaited<ReturnType<typeof api.compare>> | null>(null);
  const [comparing, setComparing] = useState(false);
  const [compareError, setCompareError] = useState<string | null>(null);
  const { confirm } = useDialog();
  // The project move wizard, with the project it starts from.
  const [moving, setMoving] = useState<string | null>(null);

  const sources = useMemo(() => [
    { value: "live", label: `Live: ${shell.director?.name ?? "active Director"}` },
    ...shell.status.config.directors.filter((d) => d.id !== shell.director?.id).map((d) => ({ value: `live:${d.id}`, label: `Live: ${d.name}` })),
    ...backups.map((b) => ({ value: `backup:${b.file}`, label: b.file.replace(/\.c4p$/i, "") })),
  ], [backups, shell.director, shell.status.config.directors]);

  // Composer's full backup has the controller save its Z-Wave memory first (untested here).
  const [zwaveMemory, setZwaveMemory] = useState(false);
  const backupNow = async () => {
    setSaving(true);
    try {
      const b = await api.backupNow(zwaveMemory);
      setLastSaved(b);
      // The library itself updates from the `backups` event the save emits.
      if (b.note) {
        toast.warning(`Saved ${b.file} (project only)`, { description: b.note, duration: 12_000 });
      } else if (b.extras_notes.length) {
        toast.warning(`Saved ${b.file}`, { description: b.extras_notes.join("; "), duration: 12_000 });
      } else if (b.drivers_missing.length) {
        toast.warning(`Saved ${b.file} with ${b.drivers} driver files`, {
          description: `Couldn't download ${b.drivers_missing.length}: ${b.drivers_missing.join(", ")}`, duration: 12_000,
        });
      } else {
        toast.success(`Saved ${b.file}`, { description: b.drivers ? `With all ${b.drivers} driver files` : undefined });
      }
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setSaving(false);
    }
  };

  // The controller's logs, as Composer's Tools › Device Logs › Download saves them. Logs kept in
  // RAM are gone after a reboot, so this is the way to keep them.
  const [fetchingLogs, setFetchingLogs] = useState(false);
  // Other controllers and touch screens can give their logs too, through the controller.
  const [logMenu, setLogMenu] = useState<{ x: number; y: number; sources: LogSource[] } | null>(null);
  const chooseLogs = async (e: React.MouseEvent) => {
    const at = { x: e.clientX, y: e.clientY };
    const sources = await api.logSources().then((r) => r.sources, () => [] as LogSource[]);
    if (sources.filter((s) => !s.controller).length === 0) return downloadLogs();
    setLogMenu({ ...at, sources });
  };
  const downloadLogs = async (src?: LogSource) => {
    const who = (src && !src.controller ? src.name : shell.director?.name ?? "Controller").replace(/[\\/:*?"<>|]+/g, "_");
    const path = await pickSavePath(src && !src.controller ? `Save ${src.name}'s logs` : "Save controller logs", `${who} logs ${new Date().toISOString().slice(0, 10)}.zip`, ["zip"]);
    if (!path) return;
    setFetchingLogs(true);
    try {
      const r = await api.downloadLogs(path, src && !src.controller ? src.device : undefined);
      toast.success(`Saved ${r.device ? `${r.device}'s` : "the controller's"} logs (${bytes(r.kb * 1024)}, ${r.files} files)`, { description: r.path, duration: 12_000 });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setFetchingLogs(false);
    }
  };

  const compare = async (f = from, t = to) => {
    if (!f || !t) return;
    setComparing(true);
    setCompareError(null);
    try {
      setResult(await api.compare(f, t, runtime));
    } catch (e) {
      setCompareError(errText(e));
    } finally {
      setComparing(false);
    }
  };

  const load = async (b: BackupInfo) => {
    const ok = await confirm({
      title: `Load ${b.file} into ${shell.director?.name ?? "the Director"}?`,
      description: "This replaces the whole project, like Composer's Load Project. You'll review the diff on an approval card first, and a restore point is saved before anything is written.",
      confirmLabel: "Propose", danger: true,
    });
    if (!ok) return;
    try {
      const o = await api.loadBackup(b.file, `Restore ${b.project} from ${b.created}.`);
      if (o.status === "applied") toast.success("Project loaded");
      else toast.message(o.message);
      if (o.not_restored?.length) {
        toast.warning(`Not put back: ${o.not_restored.join(", ")}`, { description: o.not_restored_note, duration: 12_000 });
      }
    } catch (e) {
      toast.error(errText(e));
    }
  };

  // A backup's right-click menu: the row's buttons, and its file name (lib/itemCommands).
  const rowMenu = useContextMenu<BackupInfo>();
  const rowRuns = (b: BackupInfo): Runs => ({
    "backup:compare": () => { setFrom(`backup:${b.file}`); setTo("live"); void compare(`backup:${b.file}`, "live"); },
    "backup:copyName": () => void copy(b.file),
    "backup:move": () => setMoving(`backup:${b.file}`),
    "backup:load": () => void load(b),
  });

  const logItems: MenuItem[] = (logMenu?.sources ?? []).map((src) => ({
    label: src.controller ? `${src.name} (this controller)` : `${src.name}${src.room ? ` · ${src.room}` : ""}${src.online ? "" : " · offline"}`,
    disabled: !src.online,
    onSelect: () => void downloadLogs(src),
  }));

  return (
    <>
    {moving && <MigrationWizard shell={shell} sources={sources} source={moving} onClose={() => setMoving(null)} />}
    <Panes id="backups">
      {logMenu && <ContextMenu x={logMenu.x} y={logMenu.y} items={logItems} onClose={() => setLogMenu(null)} />}
      {rowMenu.open && <ContextMenu x={rowMenu.open.x} y={rowMenu.open.y} items={itemMenuItems("backup", { writable: shell.writable }, rowRuns(rowMenu.open.target))} onClose={rowMenu.close} />}
      <SidePane id="library" side="left" title="Library" defaultSize={380} minSize={280} maxSize={620}
                actions={<>
                  <Tip text="The controller builds a zip of its logs, or a touch screen's, as Composer's Device Logs download does; it takes about 20 seconds">
                    <button className="act small" disabled={fetchingLogs} onClick={chooseLogs}>
                      {fetchingLogs ? <Spinner /> : <FileDown size={13} strokeWidth={1.8} />}Download logs…</button>
                  </Tip>
                  <Tip text="Move this project, or a backup, onto another controller: an upgrade or a replacement">
                    <button className="act small" onClick={() => setMoving("live")}><MoveRight size={13} strokeWidth={1.8} />Move to a controller…</button>
                  </Tip>
                  <Tip text="Have the controller save its Z-Wave memory first, as Composer's full backup does. It stays on the controller; one approval. Untested.">
                    <label className="inline-switch"><Switch checked={zwaveMemory} onCheckedChange={setZwaveMemory} label="Save Z-Wave memory" />Z-Wave</label>
                  </Tip>
                  <button className="act small primary" disabled={saving} onClick={backupNow}>
                    {saving ? <Spinner /> : <HardDriveUpload size={13} strokeWidth={1.8} />}Back up now</button>
                </>}>
        <div className="panel-body">
          {!lib.data && (lib.error ? <Failure error={lib.error} retry={lib.reload} /> : <Loading />)}
          {lastSaved && (lastSaved.note || lastSaved.drivers_missing.length > 0 || lastSaved.extras_notes.length > 0) && (
            <div className="backup-warn">
              <b>{lastSaved.file}</b>
              {lastSaved.note
                ? <span>Project only, no driver files: {lastSaved.note}</span>
                : lastSaved.drivers_missing.length > 0 && <span>{lastSaved.drivers} driver files included; couldn't download {lastSaved.drivers_missing.length}:
                    {" "}<span className="mono">{lastSaved.drivers_missing.join(", ")}</span></span>}
              {lastSaved.extras_notes.map((n) => <span key={n}>{n}</span>)}
              <button className="act small quiet" onClick={() => setLastSaved(null)}>Dismiss</button>
            </div>
          )}
          {lib.data && !backups.length && <p className="empty pad">No backups yet. “Back up now” saves the live project as a .c4p here.</p>}
          {backups.map((b) => (
            <div key={b.file} className={cx("backup", (from === `backup:${b.file}` || to === `backup:${b.file}`) && "sel")}
                 onContextMenu={(e) => rowMenu.show(e, b)} onKeyDown={(e) => { if (opensMenu(e)) { e.preventDefault(); rowMenu.showAt(e.currentTarget, b); } }}>
              <div className="backup-top">
                <Archive size={14} strokeWidth={1.8} className="dim" />
                <b title={b.path}>{b.file.replace(/\.c4p$/i, "")}</b>
                {/before change/i.test(b.file) && <span className="tag accent">restore point</span>}
              </div>
              <div className="backup-meta">
                <span>{b.project}</span><span>{b.created}</span><span>{bytes(b.size)}</span>
                {b.drivers > 0 && <span>{b.drivers} drivers</span>}
              </div>
              {extrasLabel(b.extras).length > 0 && <div className="backup-meta dim">With {extrasLabel(b.extras).join(", ")}</div>}
              <div className="backup-meta dim">{b.source}{b.director && ` · ${b.director}`}</div>
              <div className="row">
                <button className="act small" onClick={() => { setFrom(`backup:${b.file}`); setTo("live"); void compare(`backup:${b.file}`, "live"); }}>
                  <GitCompareArrows size={13} strokeWidth={1.8} />Compare with live</button>
                <Tip text={shell.writable ? undefined : "This Director is read-only"}>
                  <span><button className="act small danger" disabled={!shell.writable} onClick={() => load(b)}><Upload size={13} strokeWidth={1.8} />Load into Director…</button></span>
                </Tip>
                <button className="act small" onClick={() => setMoving(`backup:${b.file}`)}><MoveRight size={13} strokeWidth={1.8} />Move to a controller…</button>
              </div>
            </div>
          ))}
        </div>
      </SidePane>
      <Grip />
      <MainPane id="compare">
        <div className="page">
        <div className="page-fill">
        <div className="panel">
          <div className="panel-head"><span className="panel-title">Compare</span></div>
          <div className="filters">
            <Select value={from} onValueChange={setFrom} options={sources} label="From" placeholder="From…" />
            <ArrowRight size={14} strokeWidth={1.8} className="dim" />
            <Select value={to} onValueChange={setTo} options={sources} label="To" placeholder="To…" />
            <label className="inline-switch"><Switch checked={runtime} onCheckedChange={setRuntime} label="Include runtime changes" />Runtime changes</label>
            <button className="act primary" disabled={!from || !to || comparing} onClick={() => compare()}>
              {comparing ? <Spinner /> : <GitCompareArrows size={14} strokeWidth={1.8} />}Compare
            </button>
          </div>
          <div className="panel-body pad">
            {compareError && <Failure error={compareError} retry={() => compare()} />}
            {!result && !compareError && !comparing && (
              <p className="hint flush">Pick two projects (the live one on a Director, or any backup) to see what differs in Composer's terms: rooms, devices, properties, connections, network identities, variables and programming. “Runtime changes” adds things that move on their own (variable values, online status).</p>
            )}
            {comparing && !result && <Loading what="Comparing" />}
            {result && (
              <>
                <div className="compare-head"><b>{result.from}</b><ArrowRight size={14} strokeWidth={1.8} /><b>{result.to}</b></div>
                <Investigation key={result.from + result.to} result={result} />
              </>
            )}
          </div>
        </div>
        </div>
        </div>
      </MainPane>
    </Panes>
    </>
  );
}

function Investigation({ result }: { result: Awaited<ReturnType<typeof api.compare>> }) {
  const [kind, setKind] = useState("");
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();
  const index = useMemo(() => {
    const values = (v: unknown): string => v && typeof v === "object" ? Object.values(v).map(values).join(" ") : String(v ?? "");
    return result.diff.changes.map(c => values(c).toLowerCase());
  }, [result]);
  const changes = useMemo(() => result.diff.changes.filter((c, i) =>
    (!kind || c.kind === kind) && (!needle || index[i].includes(needle))
  ), [result, index, kind, needle]);
  return <>
    {!!result.diff.changes.length && <div className="sys-toolbar">
      <input className="input" aria-label="Search changes" placeholder="Room, device or value" value={query} onChange={e => setQuery(e.target.value)} />
      <select className="act small" aria-label="Change type" value={kind} onChange={e => setKind(e.target.value)}>
        <option value="">All changes ({result.diff.changes.length})</option>
        {Object.entries(result.investigation?.counts ?? {}).map(([k, n]) =>
          <option key={k} value={k}>{k.replaceAll("_", " ")} ({n})</option>)}
      </select>
    </div>}
    {!!result.investigation?.possible_matches.length && <details>
      <summary>Possible matches with new device IDs ({result.investigation.possible_matches.length})</summary>
      {result.investigation.possible_matches.map(m => <p key={m.from}>{[...m.location, m.name].join(" › ")} · #{m.from} → #{m.to}</p>)}
    </details>}
    <DiffView diff={{ changes, summary: tally(changes) }} empty={kind || needle ? "No changes match this filter." : "These two projects are the same."} />
  </>;
}
