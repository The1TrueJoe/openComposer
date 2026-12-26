/** What the update windows offer for an update status, as plain data (no React) so
 *  updateOffer.check.ts can test it. The download itself is app/src/updates.rs. */

import type { UpdateStatus } from "../api/types.ts";

/** An `update-progress` event. */
export type Progress = { version?: string; downloaded: number; total: number | null };

export type UpdateOffer =
  /** Nothing newer, or a development build. */
  | { kind: "none" }
  /** Downloading in the background: Later or Skip, no restart yet. */
  | { kind: "downloading"; version: string; downloaded: number; total: number | null; pct: number | null }
  /** Downloaded and verified: Restart to update installs it with no wait. */
  | { kind: "ready"; version: string }
  /** No background download (automatic checks off, or it failed): a click downloads it first. */
  | { kind: "download"; version: string; failed: string | null };

export function updateOffer(s: UpdateStatus | null | undefined, live?: Progress | null): UpdateOffer {
  const version = s?.available?.version;
  if (!s?.supported || !version) return { kind: "none" };
  // A download of another version is stale: the check that found this one replaced it.
  const d = s.download?.version === version ? s.download : null;
  if (d?.state === "ready") return { kind: "ready", version };
  if (d?.state === "downloading") {
    // Progress events run ahead of the status, which is re-sent only when the state changes.
    const p = live && (live.version ?? version) === version && live.downloaded >= d.downloaded ? live : d;
    const total = p.total ?? d.total;
    return { kind: "downloading", version, downloaded: p.downloaded, total, pct: total ? Math.min(100, (p.downloaded / total) * 100) : null };
  }
  return { kind: "download", version, failed: d?.state === "failed" ? d.error : null };
}
