/** Self-update in the window: the launch check, a toast for versions found later, and helpers.
 *  The dialogs and Settings' card are in UpdateWindows.tsx (with the markdown renderer, so it
 *  loads only when one opens). Checking and installing live in app/src/updates.rs; nothing
 *  installs without a click. */

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, on, type Config, type UpdateStatus, type WhatsNew } from "../api";
import { useBackendEvent } from "../lib/ui";

export const REPO = "https://github.com/The1TrueJoe/openComposer";
export const CHANGELOG_URL = `${REPO}/blob/main/CHANGELOG.md`;
/** How long the launch waits on the update check before opening anyway (a slow or offline
 *  network); a version found later is offered by toast instead. */
const LAUNCH_WAIT_MS = 5000;

export const mb = (n: number) => `${(n / 1_000_000).toFixed(1)} MB`;
export const isDev = (v: string) => v.includes("+");

/** The release page a version's notes live on: dev builds share the rolling `dev` release. */
export const releaseUrl = (v: string) => `${REPO}/releases/tag/${isDev(v) ? "dev" : `v${v}`}`;

/** "December 13, 2026". A bare `YYYY-MM-DD` (the changelog's) is that day here, not UTC midnight. */
export function releaseDay(s: string | null | undefined): string | null {
  if (!s) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  const d = m ? new Date(+m[1], +m[2] - 1, +m[3]) : new Date(s);
  return Number.isNaN(d.getTime()) ? null : d.toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
}

/** Download and install with progress in one toast. On success the app restarts, so only a
 *  failure ever comes back. */
export async function installUpdate(version: string) {
  const id = "update-install";
  toast.loading(`Downloading openComposer ${version}…`, { id, duration: Infinity });
  const off = await on("update-progress", (p) => {
    const done = p.total && p.downloaded >= p.total;
    toast.loading(done ? `Installing openComposer ${version}…` : `Downloading openComposer ${version}…`, {
      id, duration: Infinity,
      description: done ? "openComposer restarts when it's done." : p.total ? `${mb(p.downloaded)} of ${mb(p.total)}` : mb(p.downloaded),
    });
  });
  try {
    await api.installUpdate();
  } catch (e) {
    toast.error("The update wasn't installed", { id, description: errText(e), duration: 10_000 });
  } finally {
    off();
  }
}

/** Versions already put in front of the person this run (dialog or toast), so they aren't
 *  offered twice. */
const offered = new Set<string>();

type LaunchPhase = "checking" | "offer" | "ready";

/** The launch's update check, before the connect screen: `checking` until it answers (at most
 *  LAUNCH_WAIT_MS), `offer` when there's a version to put to the person, then `ready`. Skipped
 *  when automatic checks are off, on development builds, and for a version the person skipped. */
export function useLaunchUpdate(config: Config | null) {
  const [phase, setPhase] = useState<LaunchPhase>("checking");
  const [found, setFound] = useState<UpdateStatus | null>(null);
  const started = useRef(false);
  useEffect(() => {
    if (!config || started.current) return;
    started.current = true;
    if (!config.updates.auto_check) { setPhase("ready"); return; }
    let settled = false;
    const settle = (s: UpdateStatus | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const v = s?.available?.version;
      if (s?.supported && v && !s.installing && v !== config.updates.skipped) {
        offered.add(v);
        setFound(s);
        setPhase("offer");
      } else {
        setPhase("ready");
      }
    };
    const timer = setTimeout(() => settle(null), LAUNCH_WAIT_MS);
    api.updateStatus()
      .then((s) => (s.supported ? api.checkForUpdate() : s))
      .then(settle, () => settle(null));
  }, [config]);
  return { phase, found, done: () => setPhase("ready") };
}

/** What changed since the version that ran last, once after an update. A version with no notes
 *  gets a toast instead of the dialog. */
export function useWhatsNew() {
  const [news, setNews] = useState<WhatsNew | null>(null);
  useEffect(() => {
    api.whatsNew().then((w) => {
      if (!w) return;
      if (w.releases.length) { setNews(w); return; }
      void api.dismissWhatsNew().catch(() => {});
      toast.success(`Updated to openComposer ${w.to}`, { id: "whats-new", description: "You're on the latest version.", duration: 8000 });
    }, () => {});
  }, []);
  const dismiss = () => {
    setNews(null);
    void api.dismissWhatsNew().catch(() => {});
  };
  return { news, dismiss };
}

/** Mounted once in App: offers a version found after launch (the 6-hourly check, Settings)
 *  once per run, unless it was skipped or already offered at launch. */
export function UpdateToasts({ skipped }: { skipped: string | null }) {
  useBackendEvent("update", (s) => {
    const v = s.available?.version;
    if (!v || s.installing || offered.has(v) || v === skipped) return;
    offered.add(v);
    toast.message(`openComposer ${v} is available`, {
      id: "update-available", duration: Infinity,
      description: "Restarting drops changes waiting for approval and stops running agent replies.",
      action: { label: "Restart to update", onClick: () => void installUpdate(v) },
    });
  });
  return null;
}

