// Run by `npm test` under node: a script with an If/Else, a While with a Break inside an If, a
// Stop and a line after it turns into the arrows a reader would draw, and ELK routes every one.
import assert from "node:assert/strict";
import type { CodeLineView } from "../api/types.ts";
import { layoutSteps } from "./flow.ts";
import { scriptFlow } from "./scriptFlow.ts";

const line = (id: number, depth: number, kind: number, text: string, enabled = true): CodeLineView => ({ id, depth, kind, text, enabled });
const lines: CodeLineView[] = [
  line(1, 0, 2, "If Kitchen is on"),
  line(2, 1, 1, "Dim Hall to 30%"),
  line(3, 0, 4, "Else"),
  line(4, 1, 1, "Turn on Hall"),
  line(5, 0, 3, "While Counter < 3"),
  line(6, 1, 1, "Increment Counter"),
  line(7, 1, 2, "If Door is open"),
  line(8, 2, 1, "Break", true),
  line(9, 0, 1, "Stop"),
  line(10, 0, 1, "Turn off Porch", false),
];
lines[7].role = "break";
lines[8].role = "stop";

const { steps, arrows } = scriptFlow(lines, "Pressed");
const has = (from: string, to: string, label: string | null = null) =>
  assert.ok(arrows.some((a) => a.from === from && a.to === to && a.label === label), `no arrow ${from} -${label ?? ""}-> ${to}: ${JSON.stringify(arrows)}`);

assert.deepEqual(steps.map((s) => s.id), ["start", "1", "2", "4", "5", "6", "7", "8", "9", "10", "end"], "no step for the Else");
assert.equal(steps[0].text, "When Pressed");
has("start", "1");
has("1", "2", "yes");
has("1", "4", "no");
has("2", "5");
has("4", "5");
has("5", "6", "yes");
has("6", "7");
has("7", "8", "yes");
has("7", "5", "no");
has("8", "9");
has("5", "9", "no");
has("9", "end");
has("10", "end");
assert.equal(arrows.length, 13, JSON.stringify(arrows));
assert.ok(steps.find((s) => s.id === "10")?.off, "a disabled line won't run");

// A disabled If takes its Else with it.
const off = scriptFlow([line(1, 0, 2, "If x", false), line(2, 1, 1, "a"), line(3, 0, 4, "Else"), line(4, 1, 1, "b")]);
assert.ok(off.steps.filter((s) => s.index >= 0).every((s) => s.off), JSON.stringify(off.steps));

// A While's body leading back to it reads "again".
const loop = scriptFlow([line(1, 0, 3, "While x"), line(2, 1, 1, "a")]);
assert.ok(loop.arrows.some((a) => a.from === "2" && a.to === "1" && a.label === "again"), JSON.stringify(loop.arrows));

// An empty script still has a way from start to end.
assert.deepEqual(scriptFlow([]).arrows, [{ from: "start", to: "end", label: null }]);

const placed = await layoutSteps(steps.map((s) => ({ id: s.id, width: 200, height: 40 })), arrows);
assert.equal(placed.at.size, steps.length);
placed.routes.forEach((r, i) => assert.ok(r && r.length >= 2, `arrow ${arrows[i].from}>${arrows[i].to} has no route`));

console.log(`scriptFlow: ${steps.length} steps, ${arrows.length} arrows, all routed`);
