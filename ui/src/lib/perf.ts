// Timings for what makes the app feel fast or slow: each backend call, and each interaction
// (startup, opening a project, switching page, expanding the tree, opening the palette, loading
// the inspector) from the input that caused it until its data is on screen. They go to the
// browser's own Performance timeline (`oc:` measures, visible in the devtools Performance panel)
// and to `window.__ocPerf` for the CI trace (.github/scripts/perf.mjs). Not telemetry: nothing
// leaves the window.
//
// An interaction is settled when no call is in flight, no page-level loading indicator is
// showing, and that has held for two frames (so the effects a result triggers have had their
// chance to start the next call). That is "the data is there", the number latency hiding moves.
// `first` is the first frame after the input: what skeletons and optimistic updates move.

export interface Sample {
  name: string;
  /** ms from the time origin to the input. */
  start: number;
  /** First frame after the input, ms after `start`. */
  first: number;
  /** Data on screen, ms after `start`. */
  settled: number;
  /** Backend calls made while it ran. */
  calls: number;
  /** Main-thread time in long tasks (over 50 ms) while it ran. */
  blocked: number;
  timeout?: boolean;
}

export interface CallSample {
  cmd: string;
  start: number;
  duration: number;
  ok: boolean;
  /** Asked behind an answer already on screen. */
  background?: boolean;
}

interface Running {
  name: string;
  start: number;
  first: number | null;
  calls: number;
  blocked: number;
  gen: number;
}

const MAX_MS = 15_000;
/** Calls nobody waits on: the window telling the backend what it shows (debounced, fire and
 *  forget). Timed, but they don't hold an interaction open. */
const UNWAITED = new Set(["set_ui_context"]);
const BUSY = ".loading, .spin.lg, [aria-busy='true']";
const has = typeof window !== "undefined" && typeof performance !== "undefined";

const samples: Sample[] = [];
const calls: CallSample[] = [];
let inflight = 0;
/** Bumped by every call start, so a quiet check can tell a call came and went meanwhile. */
let gen = 0;
let lastInput = -Infinity;
let running: Running | null = null;
let checking = false;

if (has) {
  // The input that starts an interaction happens before React commits the change; its time is
  // where the person's wait begins.
  for (const t of ["pointerdown", "keydown"] as const) {
    window.addEventListener(t, (e) => { lastInput = e.timeStamp; }, { capture: true, passive: true });
  }
  try {
    new PerformanceObserver((list) => {
      if (!running) return;
      for (const e of list.getEntries()) if (e.startTime >= running.start) running.blocked += e.duration - 50;
    }).observe({ type: "longtask", buffered: false });
  } catch { /* no longtask timing (WebKit) */ }
}

const frame = () => new Promise<number>((r) => requestAnimationFrame(r));

/** Start timing an interaction; a newer one replaces one still running. `start` defaults to the
 *  last input if it was just now, else now. */
export function begin(name: string, start?: number) {
  if (!has) return;
  const t = performance.now();
  const from = start ?? (t - lastInput < 300 ? lastInput : t);
  running = { name, start: from, first: null, calls: 0, blocked: 0, gen };
  const r = running;
  void frame().then((f) => { if (r.first == null) r.first = Math.max(0, f - r.start); });
  void quiet();
}

let quietly = 0;
/** Run `f`; the calls it starts right away are background work (a refresh behind an answer
 *  already on screen): timed, but no interaction waits for them. */
export function background<T>(f: () => T): T {
  quietly++;
  try { return f(); } finally { quietly--; }
}

/** Wrap a backend call: times it, and keeps interactions open until it answers. */
export function track<T>(cmd: string, p: Promise<T>): Promise<T> {
  if (!has) return p;
  const start = performance.now();
  const holds = quietly === 0 && !UNWAITED.has(cmd);
  if (holds) {
    inflight++;
    gen++;
    if (running) running.calls++;
  }
  const done = (ok: boolean) => {
    const end = performance.now();
    if (holds) inflight--;
    calls.push({ cmd, start, duration: end - start, ok, ...(holds ? {} : { background: true }) });
    if (calls.length > 5000) calls.splice(0, 1000);
    try { performance.measure(`oc:call:${cmd}`, { start, end }); } catch { /* old timeline API */ }
    void quiet();
  };
  p.then(() => done(true), () => done(false));
  return p;
}

/** Keep interactions open until the returned function is called: work that isn't a backend
 *  call but still stands between the input and the data (the first render, a chunk). */
export function hold(): () => void {
  if (!has) return () => {};
  inflight++;
  gen++;
  let once = false;
  return () => {
    if (once) return;
    once = true;
    inflight--;
    void quiet();
  };
}

let releaseBoot: (() => void) | null = null;
/** From the page's time origin; open until `booted`. */
export function startup() {
  begin("startup", 0);
  releaseBoot = hold();
}
/** The app drew its first real screen; startup settles once that screen has its data. */
export function booted() {
  releaseBoot?.();
  releaseBoot = null;
}

async function quiet() {
  if (checking) return;
  checking = true;
  try {
    while (running) {
      const r = running;
      if (performance.now() - r.start > MAX_MS) return finish(r, performance.now(), true);
      if (inflight > 0) return;
      const g = gen;
      const end = await frame();
      await frame();
      if (running !== r) continue;
      if (inflight === 0 && gen === g && !busy()) return finish(r, end, false);
      // Still loading (a lazy chunk, a spinner on screen) or a call came and went: look again.
      await new Promise((res) => setTimeout(res, 16));
    }
  } finally {
    checking = false;
  }
}

function busy() {
  for (const el of document.querySelectorAll<HTMLElement>(BUSY)) if (el.offsetParent !== null || el.getClientRects().length) return true;
  return false;
}

function finish(r: Running, end: number, timeout: boolean) {
  running = null;
  const s: Sample = {
    name: r.name, start: r.start, first: r.first ?? end - r.start, settled: end - r.start,
    calls: r.calls, blocked: Math.round(r.blocked), ...(timeout ? { timeout } : {}),
  };
  samples.push(s);
  try { performance.measure(`oc:${r.name}`, { start: r.start, end }); } catch { /* old timeline API */ }
}

/** For the CI trace and the devtools console. */
const api = {
  samples: () => samples.slice(),
  calls: () => calls.slice(),
  /** Resolves with the next settled sample named `name` (or starting with it, `prefix*`). */
  next(name: string, from = samples.length): Promise<Sample> {
    const match = (s: Sample) => (name.endsWith("*") ? s.name.startsWith(name.slice(0, -1)) : s.name === name);
    return new Promise((res) => {
      const look = () => {
        const s = samples.slice(from).find(match);
        if (s) res(s); else setTimeout(look, 25);
      };
      look();
    });
  },
  count: () => samples.length,
  get inflight() { return inflight; },
};

declare global {
  interface Window {
    __ocPerf?: typeof api;
  }
}
if (has) window.__ocPerf = api;
