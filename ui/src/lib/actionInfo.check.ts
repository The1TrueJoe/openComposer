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

for (const name of ACTIONS) {
  if (destroys(name)) assert.ok(changes(name), `${name} destroys but doesn't change`);
}
console.log("actionInfo: ok");
