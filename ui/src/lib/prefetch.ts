// The pages' code, fetched one at a time while the window is idle once a project is open, so
// the first visit to a page doesn't wait on its chunk (a round trip and a download in browser
// mode). These are the modules App loads lazily: the same chunks, so a visit finds them here.
// Code only: what a page asks the backend is asked when it opens.

const PAGES: Record<string, () => Promise<unknown>> = {
  // Home is the first page, so Design is the one most likely next.
  design: () => import("../pages/design/DesignPage"),
  programming: () => import("../pages/programming/ProgrammingPage"),
  network: () => import("../pages/network/NetworkPage"),
  system: () => import("../pages/system/SystemPage"),
  drivers: () => import("../pages/drivers/DriversPage"),
  settings: () => import("../pages/settings/SettingsPage"),
  backups: () => import("../pages/backups/BackupsPage"),
  agent: () => import("../pages/agent/AgentPage"),
  reports: () => import("../pages/reports/ReportsPage"),
  history: () => import("../pages/history/HistoryPage"),
  cameras: () => import("../pages/cameras/CamerasPage"),
};

const asked = new Map<string, Promise<unknown>>();

/** One page's code, now: for a sidebar entry under the pointer or the keyboard focus. */
export function prefetch(view: string): Promise<unknown> {
  const load = PAGES[view];
  if (!load) return Promise.resolve();
  let p = asked.get(view);
  if (!p) {
    p = load().catch(() => { asked.delete(view); });
    asked.set(view, p);
  }
  return p;
}

let started = false;

export function prefetchPages() {
  if (started || typeof window === "undefined") return;
  started = true;
  // Safari has no requestIdleCallback; the DOM types say it's always there.
  const ric = (window as { requestIdleCallback?: Window["requestIdleCallback"] }).requestIdleCallback;
  const idle = (f: () => void) => (ric ? ric.call(window, f, { timeout: 4000 }) : window.setTimeout(f, 300));
  const views = Object.keys(PAGES);
  const next = (i: number) => {
    if (i >= views.length) return;
    idle(() => void prefetch(views[i]).finally(() => next(i + 1)));
  };
  next(0);
}
