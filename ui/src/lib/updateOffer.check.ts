// Checks for updateOffer.ts, run by `npm test` under node.
import assert from "node:assert/strict";
import type { UpdateStatus } from "../api/types.ts";
import { updateOffer, type UpdateOffer } from "./updateOffer.ts";

const pct = (o: UpdateOffer) => (o.kind === "downloading" ? o.pct : "not downloading");

const base: UpdateStatus = {
  current: "0.4.0", channel: "stable", supported: true, checking: false, installing: false,
  available: null, checked_at: null, error: null, download: null,
};
const avail = (version: string) => ({ version, notes: null, date: null });

assert.deepEqual(updateOffer(null), { kind: "none" });
assert.deepEqual(updateOffer(base), { kind: "none" }, "up to date");
assert.deepEqual(updateOffer({ ...base, supported: false, available: avail("0.4.1") }), { kind: "none" }, "development builds update by rebuilding");

// Automatic checks off, or an older backend: a click downloads it.
assert.deepEqual(updateOffer({ ...base, available: avail("0.4.1") }), { kind: "download", version: "0.4.1", failed: null });
assert.deepEqual(updateOffer({ ...base, available: avail("0.4.1"), download: undefined }), { kind: "download", version: "0.4.1", failed: null });

// Downloading in the background, with progress from the status or from newer events.
const downloading: UpdateStatus = { ...base, available: avail("0.4.1"), download: { state: "downloading", version: "0.4.1", downloaded: 1_000, total: 4_000 } };
assert.deepEqual(updateOffer(downloading), { kind: "downloading", version: "0.4.1", downloaded: 1_000, total: 4_000, pct: 25 });
assert.equal(pct(updateOffer(downloading, { version: "0.4.1", downloaded: 2_000, total: 4_000 })), 50);
assert.equal(pct(updateOffer(downloading, { version: "0.4.0", downloaded: 3_000, total: 4_000 })), 25, "another version's events are ignored");
assert.equal(pct(updateOffer(downloading, { version: "0.4.1", downloaded: 500, total: 4_000 })), 25, "an older event doesn't move it back");
assert.equal(pct(updateOffer({ ...downloading, download: { state: "downloading", version: "0.4.1", downloaded: 10, total: null } })), null, "no length yet");

// Ready to install.
assert.deepEqual(updateOffer({ ...base, available: avail("0.4.1"), download: { state: "ready", version: "0.4.1" } }), { kind: "ready", version: "0.4.1" });

// A failed download falls back to downloading on click, with the error for Settings.
assert.deepEqual(updateOffer({ ...base, available: avail("0.4.1"), download: { state: "failed", version: "0.4.1", error: "offline" } }),
  { kind: "download", version: "0.4.1", failed: "offline" });

// A newer version found later: the old download doesn't count for it.
assert.deepEqual(updateOffer({ ...base, available: avail("0.4.2"), download: { state: "ready", version: "0.4.1" } }), { kind: "download", version: "0.4.2", failed: null });

console.log("updateOffer.check.ts: ok");
