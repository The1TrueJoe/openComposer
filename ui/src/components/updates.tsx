/** Self-update in the window: the launch check, a toast for versions found or downloaded later,
 *  and helpers. The dialogs and Settings' card are in UpdateWindows.tsx (with the markdown
 *  renderer, so it loads only when one opens). Checking, the background download and installing
 *  live in app/src/updates.rs; nothing installs without a click or a quit, and the app never
 *  restarts on its own. */

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, on, onServer, type Config, type UpdateStatus, type WhatsNew } from "../api";
import { updateOffer } from "../lib/updateOffer";
import { useBackendEvent } from "../lib/ui";
import { useDialog } from "./Dialogs";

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

/** Install with progress in one toast: straight away when the update is already downloaded
 *  (`ready`), otherwise after downloading it. On success the app restarts, so only a failure
 *  ever comes back. */
export async function installUpdate(version: string, ready = false) {
  const id = "update-install";
  if (ready) toast.loading(`Installing openComposer ${version}…`, { id, duration: Infinity, description: "openComposer restarts when it's done." });
  else toast.loading(`Downloading openComposer ${version}…`, { id, duration: Infinity });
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

type Confirm = ReturnType<typeof useDialog>["confirm"];

/** Restart to update, after a warning when changes are waiting for approval: restarting drops
 *  them, and stops running agent replies. */
export async function restartToUpdate(version: string, ready: boolean, pending: number, confirm: Confirm) {
  if (pending > 0) {
    const ok = await confirm({
      title: "Restart to update?",
      description: `${pending === 1 ? "1 change is" : `${pending} changes are`} waiting for approval. Restarting drops ${pending === 1 ? "it" : "them"} and stops running agent replies.`,
      confirmLabel: "Restart to update",
      danger: true,
    });
    if (!ok) return;
  }
  await installUpdate(version, ready);
}

/** Versions already put in front of the person this run (dialog or toast), so they aren't
 *  offered twice; `offeredReady` for "downloaded and ready", which is offered once more. */
const offered = new Set<string>();
const offeredReady = new Set<string>();

/** The launch dialog showed `version`, and showed it ready to install when `ready`. */
export function noteOffered(version: string, ready: boolean) {
  offered.add(version);
  if (ready) offeredReady.add(version);
}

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
    // A server is updated by replacing it, never from here: no round trip to ask.
    if (!config.updates.auto_check || onServer) { setPhase("ready"); return; }
    let settled = false;
    const settle = (s: UpdateStatus | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const v = s?.available?.version;
      if (s?.supported && v && !s.installing && v !== config.updates.skipped) {
        noteOffered(v, updateOffer(s).kind === "ready");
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

const RESTART_DROPS = "Restarting drops changes waiting for approval and stops running agent replies.";

/** Mounted once in App: offers a version once it's downloaded in the background, or, when it
 *  isn't being downloaded, once it's found (the 6-hourly check, Settings). Once per run each,
 *  never for a skipped version, and not again for what the launch dialog already showed. */
export function UpdateToasts({ skipped, pending, installOnQuit }: { skipped: string | null; pending: number; installOnQuit: boolean }) {
  const { confirm } = useDialog();
  // Read when the toast's button is clicked, which can be long after it appeared.
  const waiting = useRef(pending);
  waiting.current = pending;
  useBackendEvent("update", (s) => {
    const o = updateOffer(s);
    if (o.kind === "none" || o.kind === "downloading" || s.installing || o.version === skipped) return;
    const v = o.version;
    if (o.kind === "ready") {
      if (offeredReady.has(v)) return;
      offered.add(v);
      offeredReady.add(v);
      toast.message(`openComposer ${v} is ready to install`, {
        id: "update-available", duration: Infinity,
        description: installOnQuit ? `It installs when you quit, or restart now. ${RESTART_DROPS}` : RESTART_DROPS,
        action: { label: "Restart to update", onClick: () => void restartToUpdate(v, true, waiting.current, confirm) },
      });
      return;
    }
    if (offered.has(v)) return;
    offered.add(v);
    toast.message(`openComposer ${v} is available`, {
      id: "update-available", duration: Infinity,
      description: RESTART_DROPS,
      action: { label: "Restart to update", onClick: () => void restartToUpdate(v, false, waiting.current, confirm) },
    });
  });
  return null;
}

