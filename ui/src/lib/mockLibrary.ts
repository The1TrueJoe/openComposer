// The driver library's online sources for the browser build (mock.ts): browse_drivers on the
// fixture drivers plus a generated catalog, and a download job that fills the library on a timer.

import type { BrowseResult, BrowsedDriver, DownloadItem, DownloadJob, DriverDoc, FacetRow, LibraryDriver } from "../api/types";

const MAKERS = ["Denon", "LG", "Samsung", "Sony", "Sonos", "Yamaha"] as const;
const CATEGORIES = ["Audio/Video", "Lights", "Comfort", "Security", "Cameras"] as const;

/** The same names the backend merges the registry's categories into. */
const ALIAS: Record<string, string> = { av: "Audio/Video", lighting: "Lights", climate: "Comfort", security: "Security", cameras: "Cameras" };

function catalog(fixture: DriverDoc[]): BrowsedDriver[] {
  const base: BrowsedDriver[] = fixture.map((d) => ({
    source: d.source ?? "control4", filename: d.filename, name: d.name, manufacturer: d.manufacturer, model: d.model,
    version: d.source === "openc4drivers" ? null : d.version, md5: d.md5, id: d.source === "openc4drivers" ? d.filename.replace(/\.c4z$/i, "") : undefined,
    categories: [d.primary_proxy === "receiver" || /tv|television/i.test(d.name) ? "Audio/Video" : "Others"],
    install_from: d.install_from ?? "online", in_library: false, library_version: null, current: false,
  }));
  // Enough rows for paging and a bulk download to show progress.
  const made: BrowsedDriver[] = [];
  MAKERS.forEach((m, i) => {
    for (let n = 1; n <= 14; n++) {
      const cat = CATEGORIES[(i + n) % CATEGORIES.length];
      const model = `${m.slice(0, 2).toUpperCase()}-${100 + n * 10}`;
      made.push({
        source: n % 5 === 0 ? "openc4drivers" : "control4", filename: `${m.toLowerCase()}_${model.toLowerCase().replace(/-/g, "")}.c4z`,
        name: `${m} ${model}`, manufacturer: m, model, version: n % 5 === 0 ? null : 100 + n, md5: "", tag: n % 5 === 0 ? `v1.${n}` : undefined,
        id: n % 5 === 0 ? `${m}_${model}` : undefined, categories: [cat], install_from: n % 5 === 0 ? `registry:${m}_${model}` : "online",
        in_library: false, library_version: null, current: false,
      });
    }
  });
  return [...base, ...made];
}

const sameCat = (a: string, b: string) => (ALIAS[a.toLowerCase()] ?? a).toLowerCase() === (ALIAS[b.toLowerCase()] ?? b).toLowerCase();

function matches(d: BrowsedDriver, a: Record<string, unknown>, skip?: "manufacturer" | "category") {
  const text = String(a.text ?? "").toLowerCase().trim();
  const maker = String(a.manufacturer ?? "").toLowerCase().trim();
  const cat = String(a.category ?? "").trim();
  const model = String(a.model ?? "").toLowerCase().trim();
  const source = String(a.source ?? "all");
  return (source === "all" || d.source === source)
    && (skip === "manufacturer" || !maker || (d.manufacturer ?? "").toLowerCase() === maker)
    && (skip === "category" || !cat || (d.categories ?? []).some((c) => sameCat(c, cat)))
    && (!model || model.split(/\s+/).every((w) => (d.model ?? "").toLowerCase().includes(w)))
    && (!text || text.split(/\s+/).every((w) => `${d.name} ${d.manufacturer} ${d.model} ${d.filename}`.toLowerCase().includes(w)));
}

function count(rows: BrowsedDriver[], of: (d: BrowsedDriver) => string[]): FacetRow[] {
  const m = new Map<string, FacetRow>();
  for (const d of rows) for (const n of of(d)) {
    const k = n.toLowerCase();
    const r = m.get(k) ?? { name: n, control4: 0, openc4drivers: 0 };
    r[d.source]++;
    m.set(k, r);
  }
  return [...m.values()].sort((x, y) => x.name.localeCompare(y.name));
}

const MAX = 5000;

export function mockLibrary(fixture: DriverDoc[], library: () => LibraryDriver[], add: (d: LibraryDriver) => void, emit: (j: DownloadJob) => void) {
  const all = catalog(fixture);
  let job: DownloadJob | null = null;
  let items: DownloadItem[] = [];
  let timer: ReturnType<typeof setInterval> | undefined;

  const mark = (d: BrowsedDriver): BrowsedDriver => {
    const have = library().find((l) => l.filename.toLowerCase() === d.filename.toLowerCase());
    return { ...d, in_library: !!have, library_version: have?.version ?? null, current: !!have && have.version != null && d.version != null && have.version >= d.version };
  };

  const summary = (): DownloadJob | null => job && {
    ...job,
    counts: {
      total: items.length,
      pending: items.filter((i) => i.state === "pending").length,
      done: items.filter((i) => i.state === "done").length,
      skipped: items.filter((i) => i.state === "skipped").length,
      failed: items.filter((i) => i.state === "failed").length,
    },
    failed: items.filter((i) => i.state === "failed"),
  };

  const run = () => {
    clearInterval(timer);
    timer = setInterval(() => {
      if (!job) return;
      const next = items.filter((i) => i.state === "pending").slice(0, 2);
      for (const i of next) {
        // One registry file has a bad checksum, so the failed list and Retry show.
        if (i.filename.startsWith("sonos_so150")) {
          i.state = "failed";
          i.message = `${i.filename} downloaded but its checksum doesn't match the registry; not using it`;
          continue;
        }
        i.state = "done";
        i.message = i.version != null ? `version ${i.version}` : null;
        add({
          filename: i.filename, name: i.name, manufacturer: i.name.split(" ")[0], model: i.name.split(" ").slice(1).join(" "), version: i.version ?? 1,
          creator: "", control_method: "ip", search_types: [], proxies: [], network_bindings: [], size: 96_000,
          path: `~/Library/Application Support/com.openComposer.openComposer/drivers/${i.filename}`, source: "library",
        });
      }
      if (!items.some((i) => i.state === "pending")) {
        clearInterval(timer);
        job = { ...job, running: false, finished: new Date().toISOString() };
      }
      emit(summary()!);
    }, 450);
  };

  return {
    browse(a: Record<string, unknown>): BrowseResult {
      const rows = Math.min(Math.max(Number(a.rows ?? 50), 1), 200);
      const page = Number(a.page ?? 0);
      const hits = all.filter((d) => matches(d, a));
      const by = (s: BrowsedDriver["source"]) => hits.filter((d) => d.source === s);
      const c4 = by("control4");
      const reg = by("openc4drivers");
      const shown = [...c4.slice(page * rows, (page + 1) * rows), ...reg.slice(page * rows, (page + 1) * rows)].map(mark);
      return {
        total: hits.length, page, rows, max_per_run: MAX,
        sources: {
          ...(a.source === "openc4drivers" ? {} : { control4: { total: c4.length, shown: shown.filter((d) => d.source === "control4").length } }),
          ...(a.source === "control4" ? {} : { openc4drivers: { total: reg.length, shown: shown.filter((d) => d.source === "openc4drivers").length } }),
        },
        drivers: shown,
        facets: a.facets ? {
          manufacturers: count(all.filter((d) => matches(d, a, "manufacturer")), (d) => d.manufacturer ? [d.manufacturer] : []),
          categories: count(all.filter((d) => matches(d, a, "category")), (d) => d.categories ?? []),
        } : undefined,
      };
    },

    download(a: Record<string, unknown>): DownloadJob {
      if (job?.running) throw "a driver download is already running; wait for it, or cancel it first";
      const picks = (a.drivers as BrowsedDriver[] | undefined) ?? [];
      const chosen = picks.length ? picks : a.all ? all.filter((d) => matches(d, a)) : [];
      if (!chosen.length) throw "name the drivers to download, or set all to download every result of the filter";
      if (chosen.length > MAX) throw `${chosen.length} drivers match, and one run downloads at most ${MAX}. Narrow it with a manufacturer, category or model.`;
      items = chosen.map((d): DownloadItem => {
        const m = mark(d);
        return {
          source: d.source, filename: d.filename, name: d.name, id: d.id ?? "", version: d.version ?? null,
          state: m.current ? "skipped" : "pending", message: m.current ? `already in the library at version ${m.library_version}` : null,
        };
      });
      const label = picks.length ? `${picks.length} picked driver${picks.length === 1 ? "" : "s"}`
        : `${[a.manufacturer, a.category, a.model].filter((x) => x).join(", ") || "Every driver"} (${chosen.length} drivers)`;
      job = { id: `job-${Date.now()}`, label, started: new Date().toISOString(), finished: null, running: true, cancelled: false, interrupted: false,
        counts: { total: 0, pending: 0, done: 0, skipped: 0, failed: 0 }, failed: [] };
      run();
      return summary()!;
    },

    status(action: string): { job?: DownloadJob | null; message?: string } | DownloadJob {
      if (action === "cancel") {
        if (!job?.running) throw "no driver download is running";
        clearInterval(timer);
        job = { ...job, running: false, cancelled: true };
        emit(summary()!);
        return { message: "Stopping after the downloads in flight. Resume carries on where it stopped.", job: summary() };
      }
      if (action === "resume") {
        if (!job) throw "there's no driver download to resume";
        for (const i of items) if (i.state === "failed") { i.state = "pending"; i.message = null; }
        // The bad file stays bad on a retry, as a real checksum mismatch would.
        if (!items.some((i) => i.state === "pending")) return { message: "Nothing is left to download.", job: summary() };
        job = { ...job, running: true, cancelled: false, finished: null };
        run();
        return summary()!;
      }
      return { job: summary() };
    },
  };
}
