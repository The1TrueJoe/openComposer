// Checks for the app shell's keymap, palette matching and keyboard undo, run by `npm test` under node.
import assert from "node:assert/strict";
import type { Approval } from "../api";
import { score, scoreEntry } from "./fuzzy.ts";
import { redoTarget, undoTarget } from "./history.ts";
import { COMMAND, COMMANDS, MENUS, commandFor, formatCombo, keysOf, matches } from "./keymap.ts";
import { resolvePlace } from "./nav.ts";

// ---- fuzzy ----
assert.ok(score("kit", "Kitchen") > 0);
assert.equal(score("xyz", "Kitchen"), 0);
assert.ok(score("kit", "Kitchen") > score("kit", "Back Kitchen"), "start of text beats start of a word");
assert.ok(score("kit", "Back Kitchen") > score("kit", "Skittles"), "start of a word beats inside a word");
assert.ok(score("lrtv", "Living Room TV") > 0, "letters in order match");
assert.ok(score("ktchn", "Kitchen") > score("ktchn", "Back to the Kitchen Hall Lights North"), "letters close together beat spread out");
assert.ok(score("liv tv", "Living Room TV") > 0, "every word must match");
assert.equal(score("liv xbox", "Living Room TV"), 0);
assert.ok(score("kitchen", "Kitchen") > score("kitchen", "Kitchen Island"), "shorter first among equals");
assert.ok(scoreEntry("zigbee", "Go to Network", "zigbee zwave") > 0, "keywords match");
assert.ok(scoreEntry("net", "Go to Network", "zigbee") > scoreEntry("zig", "Go to Network", "zigbee"), "the title counts for more");

// ---- keymap ----
const key = (k: string, m: Partial<{ meta: boolean; ctrl: boolean; shift: boolean; alt: boolean }> = {}) =>
  ({ key: k, metaKey: !!m.meta, ctrlKey: !!m.ctrl, shiftKey: !!m.shift, altKey: !!m.alt });
assert.ok(matches("Mod+K", key("k", { meta: true }), true));
assert.ok(!matches("Mod+K", key("k", { ctrl: true }), true), "Ctrl isn't Mod on a Mac");
assert.ok(matches("Mod+K", key("k", { ctrl: true }), false));
assert.ok(!matches("Mod+Z", key("Z", { meta: true, shift: true }), true), "extra Shift is another combo");
assert.equal(commandFor(key("Z", { meta: true, shift: true }), true)?.id, "redo");
assert.equal(commandFor(key("y", { ctrl: true }), false)?.id, "redo", "Ctrl+Y off the Mac");
assert.equal(commandFor(key("y", { ctrl: true }), true), null, "but not on it");
assert.equal(commandFor(key("F1"), true)?.id, "shortcuts");
assert.equal(commandFor(key("1", { meta: true }), true)?.id, "page:home");
assert.equal(commandFor(key("5", { meta: true }), true)?.id, "page:system");
assert.equal(commandFor(key("[", { meta: true }), true)?.id, "back", "Cmd+[ on a Mac");
assert.equal(commandFor(key("ArrowLeft", { alt: true }), false)?.id, "back", "Alt+Left elsewhere");
assert.equal(commandFor(key("ArrowLeft", { alt: true }), true), null, "Alt+Left moves by word on a Mac");
assert.equal(commandFor(key("c", { meta: true }), true), null, "copy is the system's");
assert.equal(formatCombo("Alt+ArrowLeft", false), "Alt+←");
assert.equal(commandFor(key(",", { ctrl: true }), false)?.id, "settings");
assert.equal(formatCombo("Mod+Shift+Z", true), "⇧⌘Z");
assert.equal(formatCombo("Mod+Shift+Z", false), "Ctrl+Shift+Z");
assert.equal(formatCombo("F1", true), "F1");
const seen = new Map<string, string>();
for (const mac of [true, false]) {
  seen.clear();
  for (const c of COMMANDS) for (const k of keysOf(c, mac)) {
    assert.ok(!seen.has(k), `${k} is used by both ${seen.get(k)} and ${c.id}`);
    seen.set(k, c.id);
  }
}

// ---- places ----
assert.deepEqual(resolvePlace("backups", "drivers"), { view: "drivers", tab: "updates" }, "Backups › Driver updates moved");
assert.deepEqual(resolvePlace("backups", "system"), { view: "system", tab: "update" }, "Backups › System update moved");
assert.deepEqual(resolvePlace("settings", "driver-updates"), { view: "drivers", tab: "updates" });
assert.deepEqual(resolvePlace("activity"), { view: "history", tab: "calls" }, "Activity is History › Tool calls");
assert.deepEqual(resolvePlace("backups"), { view: "backups", tab: null });
assert.equal(resolvePlace("nowhere"), null);
for (const m of MENUS) for (const e of m.items) {
  const id = typeof e === "string" ? e : "command" in e ? e.command : undefined;
  if (id && id !== "-") assert.ok(COMMAND.has(id as never), `menu ${m.id} names ${id}, which isn't a command`);
}

// ---- undo and redo ----
let n = 0;
const ap = (p: Partial<Approval>): Approval => ({
  id: `a${++n}`, created: `2026-12-31T10:00:${String(n).padStart(2, "0")}Z`, decided: `2026-12-31T10:00:${String(n).padStart(2, "0")}Z`,
  director_id: "d", status: "applied", undo: { changes: 1, not_undone: [], undone_by: null }, undo_of: null, ...p,
} as Approval);
const a = ap({}), b = ap({});
assert.equal(undoTarget([a, b], "d")?.id, b.id, "newest change first");
assert.equal(redoTarget([a, b], "d"), null, "nothing undone yet");
b.undo!.undone_by = "u";
const ub = ap({ id: "u", undo_of: b.id });
assert.equal(undoTarget([a, b, ub], "d")?.id, a.id, "an undo is skipped; the next change is taken back");
assert.equal(redoTarget([a, b, ub], "d")?.id, "u", "redo takes back the undo");
const c = ap({});
assert.equal(redoTarget([a, b, ub, c], "d"), null, "a new change ends redo");
ub.undo!.undone_by = "r";
const rb = ap({ id: "r", undo_of: "u" });
assert.equal(undoTarget([a, b, ub, rb], "d")?.id, "r", "a redo can be undone again");
assert.equal(redoTarget([a, b, ub, rb], "d"), null);
assert.equal(undoTarget([a, b], "other"), null, "only the active Director's changes");

console.log("shell checks passed");
