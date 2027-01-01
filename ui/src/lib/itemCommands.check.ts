// Checks for itemCommands.ts, run by `npm test` under node.
import assert from "node:assert/strict";
import { destroys } from "./actionInfo.ts";
import { CONTEXT_LABEL, ITEM_COMMANDS, itemCommandFor, itemKeys, itemMenu, type ItemCtx, type MenuRow } from "./itemCommands.ts";
import type { KeyLike } from "./keymap.ts";

const all = () => true;
const key = (k: string, m: Partial<Record<"meta" | "ctrl" | "shift" | "alt", boolean>> = {}): KeyLike =>
  ({ key: k, metaKey: !!m.meta, ctrlKey: !!m.ctrl, shiftKey: !!m.shift, altKey: !!m.alt });
const titles = (rows: MenuRow[]) => rows.map((r) => ("divider" in r ? "-" : "sub" in r ? `${r.sub}>` : r.line.title));

assert.equal(new Set(ITEM_COMMANDS.map((c) => c.id)).size, ITEM_COMMANDS.length, "ids are unique");
for (const c of ITEM_COMMANDS) {
  assert.ok(CONTEXT_LABEL[c.context], `${c.id}: its place has a name`);
  if (c.danger) assert.ok(c.action && destroys(c.action), `${c.id} is drawn as taking something away, so its action must destroy`);
}
// One key, one command, in each place (on each platform).
for (const mac of [true, false]) {
  const seen = new Map<string, string>();
  for (const c of ITEM_COMMANDS) for (const k of itemKeys(c, mac)) {
    const at = `${c.context} ${k}`;
    assert.ok(!seen.has(at), `${k} is both ${seen.get(at)} and ${c.id} in ${c.context}`);
    seen.set(at, c.id);
  }
}

const device: ItemCtx = { writable: true, kind: "device", id: 7, label: "Living TV", has: ["controllable", "movable"] };
const room: ItemCtx = { writable: true, kind: "room", id: 3, label: "Kitchen", has: ["controllable", "movable"] };

// A room's three ways to open it are a submenu; a device's one is in place, with its own words.
const roomMenu = titles(itemMenu("tree-item", room, true, all));
assert.equal(roomMenu[0], "Open>");
assert.ok(roomMenu.includes("Rename its devices…"));
const devMenu = itemMenu("tree-item", device, true, all);
assert.equal(titles(devMenu)[0], "Control…");
assert.deepEqual(titles(devMenu).slice(-3), ["Copy>", "-", "Remove…"], "copying, then removing last, set apart");
assert.ok(!titles(devMenu).includes("Add room…"), "what isn't for a device isn't shown");
// Sections are set apart, never two separators in a row or one at either end.
for (const rows of [roomMenu, titles(devMenu)]) {
  assert.notEqual(rows[0], "-");
  assert.notEqual(rows.at(-1), "-");
  assert.ok(!rows.some((r, i) => r === "-" && rows[i + 1] === "-"));
}
// What the page doesn't offer isn't there.
assert.ok(!titles(itemMenu("tree-item", device, true, (id) => id !== "tree:swap")).includes("Swap driver…"));

// Read-only: changes are off and say why; looking and copying still work.
const ro = itemMenu("tree-item", { ...device, writable: false }, true, all);
const line = (rows: MenuRow[], t: string) => rows.flatMap((r) => ("line" in r ? [r.line] : "sub" in r ? r.lines : [])).find((l) => l.title === t)!;
assert.equal(line(ro, "Rename…").disabled, true);
assert.match(line(ro, "Rename…").why ?? "", /read-only/);
assert.equal(line(ro, "Control…").disabled, false);
assert.equal(line(ro, "Id (#7)").disabled, false);
assert.equal(line(ro, "Remove…").danger, true);
assert.equal(line(ro, "Rename…").shortcut, "F2");

// Keys: the same commands, only where they belong and can run.
assert.equal(itemCommandFor("tree-item", key("F2"), true, device, all)?.id, "tree:rename");
assert.equal(itemCommandFor("tree-item", key("Backspace"), true, device, all)?.id, "tree:remove");
assert.equal(itemCommandFor("tree-item", key("F2"), true, { ...device, writable: false }, all), null, "not while read-only");
assert.equal(itemCommandFor("tree-item", key("Enter"), true, { writable: true, kind: "floor", id: 2 }, all), null, "a floor has no controls");
assert.equal(itemCommandFor("tree-item", key("F2"), true, { writable: true, kind: "project", id: 1 }, all), null, "the project isn't renamed here");
assert.equal(itemCommandFor("programming-line", key("ArrowUp", { alt: true }), true, { writable: true, has: ["up"] }, all)?.id, "line:up");
assert.equal(itemCommandFor("programming-line", key("ArrowUp", { alt: true }), true, { writable: true, has: [] }, all), null, "nowhere to go");
assert.equal(itemCommandFor("programming-line", key("c", { meta: true }), true, { writable: false }, all)?.id, "line:copy", "copying is reading");
assert.equal(itemCommandFor("programming-line", key("c", { ctrl: true }), false, { writable: true }, all)?.id, "line:copy", "Ctrl+C off the Mac");

console.log("itemCommands: ok");
