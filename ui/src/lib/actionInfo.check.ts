// Checks for actionInfo.ts and the generated ACTION_INFO, run by `npm test` under node.
import assert from "node:assert/strict";
import { ACTIONS, ACTION_INFO } from "../api/actions.gen.ts";
import { changes, destroys, serverWide } from "./actionInfo.ts";

assert.deepEqual(Object.keys(ACTION_INFO), [...ACTIONS], "ACTION_INFO lists every action, in order");

assert.equal(changes("find_items"), false);
assert.equal(changes("add_driver"), true);
assert.equal(destroys("add_driver"), false);
assert.equal(destroys("clear_project"), true);
assert.equal(serverWide("find_items"), false);
assert.equal(serverWide("lan_terminal_open"), true);

// Every action says what it does: a missing or odd effect fails here, not as a menu that lets
// a write through on a read-only controller.
const EFFECTS = new Set(["read", "write", "destructive"]);
for (const name of ACTIONS) {
  const a = ACTION_INFO[name];
  assert.ok(a && EFFECTS.has(a.effect), `${name} doesn't say what it does: ${JSON.stringify(a)}`);
  assert.equal(typeof a.tool, "boolean", `${name}.tool`);
  if (destroys(name)) assert.ok(changes(name), `${name} destroys but doesn't change`);
}

// Actions only the app offers say it themselves (`.does`): these change something.
for (const name of ["camera_login", "relay_init", "lan_terminal_input", "speed_test_settings"] as const) {
  assert.equal(ACTION_INFO[name].tool, false, name);
  assert.equal(changes(name), true, name);
}
assert.equal(changes("camera_check"), false);
console.log("actionInfo: ok");
