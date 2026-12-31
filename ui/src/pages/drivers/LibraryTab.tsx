/** Drivers › Library: browse Control4's driver database and the Open C4 Drivers registry by
 *  manufacturer, category and model, and download one, several or every result into the driver
 *  library on this computer. Downloads run in the background (two at a time per source, paced),
 *  skip what the library already has at the listed version, and resume after a cancel or a
 *  restart. Nothing here touches a controller: installs take files from the library later. */

import { ChevronLeft, ChevronRight, Download, Play, RefreshCw, Square } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, type BrowseFilter, type BrowseResult, type BrowsedDriver, type DownloadJob, type DriverSource } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { ServiceNote } from "../../components/ServiceStatus";
import { cx, useBackendEvent } from "../../lib/ui";

const SOURCE: Record<DriverSource, string> = { control4: "Control4", openc4drivers: "Open C4 Drivers" };
const key = (d: BrowsedDriver) => `${d.source}:${d.filename.toLowerCase()}`;

export function LibraryTab() {
  const [text, setText] = useState("");
  const [manufacturer, setManufacturer] = useState("");
  const [category, setCategory] = useState("");
  const [model, setModel] = useState("");
  const [source, setSource] = useState<DriverSource | "all">("all");
  // Typed filters settle for a moment before asking, so each key isn't a query. A new filter
  // starts at its first page.
  const [filter, setFilter] = useState<BrowseFilter | null>(null);
  const [page, setPage] = useState(0);
  useEffect(() => {
    const t = setTimeout(() => {
      setFilter({ text: text.trim(), manufacturer: manufacturer.trim(), category, model: model.trim(), source });
      setPage(0);
    }, filter ? 400 : 0);
    return () => clearTimeout(t);
  }, [text, manufacturer, category, model, source]);

  const [res, setRes] = useState<BrowseResult | null>(null);
  const [facets, setFacets] = useState<BrowseResult["facets"]>();
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [picked, setPicked] = useState<Map<string, BrowsedDriver>>(new Map());
  const [job, setJob] = useState<DownloadJob | null>(null);
  const [starting, setStarting] = useState(false);
  const { confirm } = useDialog();

  const lastFilter = useRef<BrowseFilter | null>(null);
  const load = async (withFacets: boolean) => {
    if (!filter) return;
    setLoading(true);
    setError(null);
    try {
      const r = await api.browseDrivers(filter, page, withFacets);
      setRes(r);
      if (r.facets) setFacets(r.facets);
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  };
  // The filter lists change with the filter, not with the page.
  useEffect(() => {
    if (!filter) return;
    const changed = lastFilter.current !== filter;
    lastFilter.current = filter;
    void load(changed);
  }, [filter, page]);

  useEffect(() => { void api.driverDownloads().then((r) => setJob(r.job ?? null)).catch(() => undefined); }, []);
  useBackendEvent("driver-downloads", (j) => {
    setJob(j);
    // The library changed: show which results it now has.
    if (!j.running) void load(false);
  });

  const rows = res?.drivers ?? [];
  const allPicked = rows.length > 0 && rows.every((d) => picked.has(key(d)));
  const toggle = (d: BrowsedDriver) => setPicked((p) => {
    const n = new Map(p);
    if (n.has(key(d))) n.delete(key(d)); else n.set(key(d), d);
    return n;
  });
  const togglePage = () => setPicked((p) => {
    const n = new Map(p);
    for (const d of rows) if (allPicked) n.delete(key(d)); else n.set(key(d), d);
    return n;
  });

  const running = !!job?.running;
  const tooMany = !!res && res.total > res.max_per_run;

  const start = async (all: boolean) => {
    if (all && res) {
      const ok = await confirm({
        title: `Download all ${res.total} drivers?`,
        description: "They download in the background, a couple at a time from each source. Files the library already has at the listed version are skipped. You can cancel and resume.",
        confirmLabel: "Download all",
      });
      if (!ok) return;
    }
    setStarting(true);
    try {
      const j = all
        ? await api.downloadDrivers({ all: true, ...(filter ?? {}) })
        : await api.downloadDrivers({ drivers: [...picked.values()].map((d) => ({ source: d.source, filename: d.filename, id: d.id ?? "", name: d.name, version: d.version ?? null, md5: d.md5 ?? "" })) });
      setJob(j);
      if (!all) setPicked(new Map());
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setStarting(false);
    }
  };

  const act = async (what: "cancel" | "resume") => {
    try {
      const r = await api.driverDownloads(what);
      if (r.message) toast.message(r.message);
      const j = r.job ?? (r.id ? (r as DownloadJob) : null);
      if (j) setJob(j);
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const categoryOptions = useMemo(() => [
    { value: "", label: "Any category" },
    ...(facets?.categories ?? []).map((c) => ({ value: c.name, label: `${c.name} (${c.control4 + c.openc4drivers})` })),
  ], [facets]);
  const failedSources = res ? (Object.entries(res.sources) as [DriverSource, { error?: string }][]).filter(([, v]) => v.error) : [];
  const shownTo = res ? page * res.rows + Math.max(res.sources.control4?.shown ?? 0, res.sources.openc4drivers?.shown ?? 0) : 0;
  const more = !!res && ((res.sources.control4?.total ?? 0) > (page + 1) * res.rows || (res.sources.openc4drivers?.total ?? 0) > (page + 1) * res.rows);

  return (
    <div className="panel dl-lib">
      <div className="filters">
        <input className="grow" type="search" placeholder="Search name, maker or model" aria-label="Search" value={text} onChange={(e) => setText(e.target.value)} />
        <input list="dl-makers" placeholder="Any manufacturer" aria-label="Manufacturer" value={manufacturer} onChange={(e) => setManufacturer(e.target.value)} />
        <datalist id="dl-makers">{(facets?.manufacturers ?? []).map((m) => <option key={m.name} value={m.name}>{`${m.control4 + m.openc4drivers} drivers`}</option>)}</datalist>
        <Select value={category} onValueChange={setCategory} options={categoryOptions} label="Category" />
        <input placeholder="Model" aria-label="Model" value={model} onChange={(e) => setModel(e.target.value)} />
        <Select value={source} onValueChange={setSource} label="Source"
          options={[{ value: "all", label: "Both sources" }, { value: "control4", label: "Control4" }, { value: "openc4drivers", label: "Open C4 Drivers" }]} />
      </div>
      <div className="filters">
        <span className="dim small grow">
          {res ? `${res.total.toLocaleString()} drivers match` : "Searching both driver sources"}
          {res && res.total > 0 && `; showing ${page * res.rows + 1} to ${shownTo} of each source`}
          {loading && <> <Spinner /></>}
        </span>
        <button className="act" disabled={!picked.size || running || starting} onClick={() => start(false)}>
          <Download size={14} strokeWidth={1.8} />Download {picked.size || ""} selected
        </button>
        <Tip text={tooMany ? `One run takes at most ${res?.max_per_run.toLocaleString()} drivers: narrow it with a manufacturer, category or model` : undefined}>
          <span><button className="act primary" disabled={!res?.total || tooMany || running || starting} onClick={() => start(true)}>
            {starting ? <Spinner /> : <Download size={14} strokeWidth={1.8} />}Download all {res?.total ? res.total.toLocaleString() : ""}
          </button></span>
        </Tip>
      </div>
      {job && <JobBand job={job} onCancel={() => act("cancel")} onResume={() => act("resume")} />}
      <div className="panel-body">
        <ServiceNote area="drivers" again={error} />
        {error && <Failure error={error} retry={() => load(true)} />}
        {!res && !error && <Loading what="Searching the driver sources" />}
        {failedSources.map(([k, v]) => <p key={k} className="hint pad warn">{SOURCE[k]}: {v.error}</p>)}
        {res && !rows.length && <p className="empty pad">Nothing matches. Try another manufacturer or category.</p>}
        {rows.length > 0 && (
          <table className="grid-table sticky">
            <thead><tr>
              <th style={{ width: 28 }}><input type="checkbox" aria-label="Select this page" checked={allPicked} onChange={togglePage} /></th>
              <th>Driver</th><th>Manufacturer</th><th>Model</th><th>Version</th><th>Source</th><th>In the library</th>
            </tr></thead>
            <tbody>
              {rows.map((d) => (
                <tr key={key(d)} className={cx("pick", picked.has(key(d)) && "on")} onClick={() => toggle(d)}>
                  <td><input type="checkbox" aria-label={`Select ${d.name}`} checked={picked.has(key(d))} onChange={() => toggle(d)} onClick={(e) => e.stopPropagation()} /></td>
                  <td><b>{d.name || d.filename}</b> <span className="dim mono small">{d.filename}</span></td>
                  <td>{d.manufacturer || <span className="dim">n/a</span>}</td>
                  <td>{d.model || <span className="dim">n/a</span>}</td>
                  <td className="mono">{d.version ?? d.tag ?? <span className="dim">n/a</span>}</td>
                  <td>{SOURCE[d.source]}</td>
                  <td>{d.current ? <span className="dd-ok">Current</span>
                    : d.in_library ? <span className="dim">Version {d.library_version ?? "unknown"}</span>
                    : <span className="dim">No</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {res && (page > 0 || more) && (
          <div className="dd-row pad">
            <button className="act" disabled={page === 0 || loading} onClick={() => setPage((p) => p - 1)}><ChevronLeft size={14} strokeWidth={1.8} />Previous</button>
            <span className="dim small">Page {page + 1}</span>
            <button className="act" disabled={!more || loading} onClick={() => setPage((p) => p + 1)}>Next<ChevronRight size={14} strokeWidth={1.8} /></button>
          </div>
        )}
        <p className="hint pad dim small">
          Files are checked against their source's checksum before they are kept. Two downloads run at a time from each source, a
          moment apart, and a busy source is given a pause. The library is what Add driver and Install take files from.
        </p>
      </div>
    </div>
  );
}

function JobBand({ job, onCancel, onResume }: { job: DownloadJob; onCancel: () => void; onResume: () => void }) {
  const c = job.counts;
  const settled = c.done + c.skipped + c.failed;
  const pct = c.total ? Math.round((settled / c.total) * 100) : 100;
  const state = job.running ? "Downloading" : job.cancelled ? "Stopped" : job.interrupted ? "Cut short" : "Finished";
  const canResume = !job.running && (c.pending > 0 || c.failed > 0);
  return (
    <div className="dl-job">
      <div className="dl-job-head">
        <b>{state}: {job.label}</b>
        <span className="dim small grow">
          {c.done} downloaded, {c.skipped} skipped, {c.failed} failed{c.pending ? `, ${c.pending} to go` : ""}
        </span>
        {job.running && <button className="act" onClick={onCancel}><Square size={13} strokeWidth={1.8} />Cancel</button>}
        {canResume && <button className="act" onClick={onResume}>{c.pending ? <Play size={13} strokeWidth={1.8} /> : <RefreshCw size={13} strokeWidth={1.8} />}{c.pending ? "Resume" : "Retry failed"}</button>}
      </div>
      <div className="dl-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label="Download progress">
        <div style={{ width: `${pct}%` }} />
      </div>
      {job.failed.length > 0 && (
        <details className="dl-failed">
          <summary>{c.failed} failed</summary>
          <ul>{job.failed.map((f) => <li key={`${f.source}:${f.filename}`}><span className="mono">{f.filename}</span> <span className="dim">{f.message}</span></li>)}</ul>
        </details>
      )}
    </div>
  );
}
