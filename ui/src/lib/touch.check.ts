// Checks for touch.ts, run by `npm test` under node.
import assert from "node:assert/strict";
import type { CommandDef, ParamDef } from "../api/types.ts";
import type { Available, LiveVar } from "./control.ts";
import {
  isBuiltIn, levelPress, lightOf, lightTap, modePresses, NO_PRACTICE, relayPresses, setpointPress, simDevice, simLight, simOff, simPick, stateLine, tapKindOf,
} from "./touch.ts";

const p = (name: string, prop_type: string, extra: Partial<ParamDef> = {}): ParamDef =>
  ({ name, prop_type, default: null, readonly: false, items: [], minimum: null, maximum: null, ...extra });
const cmd = (name: string, ...params: ParamDef[]): Available =>
  ({ target: 7, targetName: "Island Pendants", role: "light_v2", def: { name, description: "", params } as CommandDef, evidence: null });
const v = (name: string, value: string): LiveVar => ({ owner: 7, id: name, name, value });

assert.equal(tapKindOf("OrderedLightList"), "light");
assert.equal(tapKindOf("OrderedComfortList"), "thermostat");
assert.equal(tapKindOf("OrderedSomethingNew"), "show");
assert.ok(isBuiltIn(4294966306), "Weather is the controller's own");
assert.ok(!isBuiltIn(412));

// Lights: TOGGLE first, else ON/OFF by what it shows.
assert.equal(lightTap([cmd("ON"), cmd("OFF"), cmd("TOGGLE")], true)?.a.def.name, "TOGGLE");
assert.equal(lightTap([cmd("ON"), cmd("OFF")], true)?.a.def.name, "OFF");
assert.equal(lightTap([cmd("ON"), cmd("OFF")], false)?.a.def.name, "ON");
assert.equal(lightTap([], false), null, "nothing to send: the tile only shows");
const lv = levelPress([cmd("SET_LEVEL", p("LEVEL", "RANGED_INTEGER"))], 140);
assert.deepEqual(lv?.params, [{ name: "LEVEL", type: "RANGED_INTEGER", value: "100" }], "levels stay inside 0-100");
assert.deepEqual(lightOf([v("LIGHT_LEVEL", "40")]), { on: true, level: 40 });
assert.deepEqual(lightOf([v("LIGHT_LEVEL", "40")], { on: false }), { on: false, level: 40 }, "practice wins over the report");

// Practice pictures.
assert.deepEqual(simLight(lightTap([cmd("TOGGLE")], true)!, { on: true, level: 40 }), { on: false });
assert.deepEqual(simLight(lightTap([cmd("TOGGLE")], false)!, { on: false, level: 0 }), { on: true, level: 100 });
assert.deepEqual(simLight(lv!, { on: false, level: 0 }), { on: true, level: 100 });
let pr = simPick(NO_PRACTICE, "watch", 22);
assert.equal(pr.watching, 22);
assert.equal(pr.listening, 0, "one source at a time");
pr = simOff(simDevice(pr, 7, { on: true }));
assert.equal(pr.off, true);
assert.equal(pr.watching, 0);
assert.equal(pr.devices[7].on, true, "room off leaves the lights alone");
assert.deepEqual(NO_PRACTICE, { devices: {} }, "never changed in place");

// Thermostats: inside the declared range only, and each declared mode.
const heat = cmd("SET_SETPOINT_HEAT", p("SETPOINT", "NUMBER", { minimum: "40", maximum: "90" }));
assert.deepEqual(setpointPress([heat], "heat", 69)?.params, [{ name: "SETPOINT", type: "NUMBER", value: "69" }]);
assert.equal(setpointPress([heat], "heat", 91), null);
assert.equal(setpointPress([heat], "cool", 70), null, "no cool setpoint to send");
const modes = modePresses([cmd("SET_MODE_HVAC", p("MODE", "LIST", { items: ["Off", "Heat", "Cool"] }))]);
assert.deepEqual(modes.map((m) => m.mode), ["Off", "Heat", "Cool"]);
assert.deepEqual(modes[1].press.params, [{ name: "MODE", type: "STRING", value: "Heat" }]);

// Relays and state lines.
assert.deepEqual(relayPresses([cmd("OPEN"), cmd("CLOSE"), cmd("TOGGLE")]).map((x) => x.label), ["Open", "Close"]);
assert.deepEqual(relayPresses([cmd("TOGGLE")]).map((x) => x.label), ["Toggle"]);
assert.equal(stateLine([v("LEVEL", "30")]), "30% open");
assert.equal(stateLine([v("RELAY_STATE", "1")]), "Closed");
assert.equal(stateLine([v("RELAY_STATE", "1")], { state: "Open" }), "Open");
assert.equal(stateLine([]), null);

console.log("touch: ok");
