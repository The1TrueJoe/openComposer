// The pages' code, fetched one at a time while the window is idle once a project is open, so
// the first visit to a page doesn't wait on its chunk (a round trip and a download in browser
// mode). These are the modules App loads lazily: the same chunks, so a visit finds them here.
// Code only: what a page asks the backend is asked when it opens.

const PAGES: (() => Promise<unknown>)[] = [
  () => import("../pages/programming/ProgrammingPage"),
  () => import("../pages/network/NetworkPage"),
  () => import("../pages/system/SystemPage"),
  () => import("../pages/drivers/DriversPage"),
  () => import("../pages/settings/SettingsPage"),
  () => import("../pages/backups/BackupsPage"),
  () => import("../pages/agent/AgentPage"),
  () => import("../pages/reports/ReportsPage"),
  () => import("../pages/activity/ActivityPage"),
];

let started = false;

export function prefetchPages() {
  if (started || typeof window === "undefined") return;
  started = true;
  const idle = (f: () => void) => ("requestIdleCallback" in window ? window.requestIdleCallback(f, { timeout: 4000 }) : window.setTimeout(f, 300));
  const next = (i: number) => {
    if (i >= PAGES.length) return;
    idle(() => void PAGES[i]().catch(() => undefined).finally(() => next(i + 1)));
  };
  next(0);
}
