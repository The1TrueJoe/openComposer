// Checks for control.ts's amplifier logic, run by `npm test` under node.
import assert from "node:assert/strict";
import type { CommandDef, ConnectionDef, ItemDetail, ParamDef } from "../api/types.ts";
import { ampOf, ampStateOf, commandsOf, familyOf, inputParams, isAmplifier, outputParams, routeParams, togglePick, type Available, type LiveVar } from "./control.ts";

const conn = (id: number, name: string, role: "input" | "output", classes: string[], peers: string[] = [], type?: number): ConnectionDef =>
  ({ id, name, role, classes, type, connected_to: peers.map((n, i) => ({ device: { id: 900 + i, name: n }, binding: 0, connection: null, classes })) });
const item = (id: number, kind: "device" | "proxy", driver: string, extra: Partial<ItemDetail> & { capabilities?: Record<string, string> } = {}) =>
  ({ id, name: "Amp", kind, driver, device: null, connections: [], commands: [], ...extra }) as unknown as ItemDetail;
const prm = (name: string, prop_type: string, extra: Partial<ParamDef> = {}): ParamDef =>
  ({ name, prop_type, default: null, readonly: false, items: [], minimum: null, maximum: null, ...extra });
const cmd = (name: string, ...params: ParamDef[]): CommandDef => ({ name, description: "", params });

// Control4's 16-channel amp as the Virtual Director has it: the amplifier proxy declares no
// commands; its capabilities, connections and variables are what there is to go by.
const AMP3_CAPS = {
  can_switch: "True", has_discrete_volume_control: "True", has_up_down_volume_control: "True", has_discrete_bass_control: "True",
  has_up_down_bass_control: "True", has_discrete_treble_control: "True", has_up_down_treble_control: "True", has_discrete_balance_control: "True",
  has_up_down_balance_control: "True", has_discrete_mute_control: "True", has_toggle_mute_control: "True", has_discrete_input_select: "True",
  has_discrete_loudness_control: "False", has_toggle_loudness_control: "False", audio_consumer_count: "8", audio_provider_count: "8",
};
const amp3Conns: ConnectionDef[] = [
  conn(5001, "AVSwitch", "input", ["AVSWITCH"]),
  ...Array.from({ length: 8 }, (_, i) => conn(3000 + i, `Audio Input ${i + 1}`, "input", ["STEREO"], i < 2 ? ["Audio Matrix"] : [])),
  ...Array.from({ length: 8 }, (_, i) => conn(4000 + i, `Audio Output ${i + 1}`, "output", ["SPEAKER"])),
  ...Array.from({ length: 8 }, (_, i) => conn(7000 + i, `Room Selection ${i + 1}`, "output", ["AUDIO_SELECTION", "AUDIO_VOLUME"], i === 0 ? ["Kitchen", "Kitchen"] : i === 1 ? ["Patio"] : [], 7)),
];
const amp3 = [item(371, "device", "amp3_ip_control4.c4i"), item(372, "proxy", "amplifier.c4i", { capabilities: AMP3_CAPS, connections: amp3Conns })];
const list = commandsOf(amp3);
const byName = (l: Available[], n: string) => l.find((a) => a.def.name === n);

assert.equal(familyOf(["amplifier"]), "av", "familyOf is unchanged");
assert.deepEqual(byName(list, "SET_INPUT")?.def.params.map((x) => x.name), ["INPUT", "OUTPUT"]);
assert.deepEqual(byName(list, "SET_VOLUME_LEVEL")?.def.params.map((x) => x.name), ["OUTPUT", "LEVEL"], "per output, not the receiver's");
assert.ok(byName(list, "DISCONNECT_OUTPUT"));
assert.ok(byName(list, "SET_BALANCE"), "the amp takes SET_BALANCE");
assert.equal(byName(list, "SET_BALANCE_LEVEL"), undefined, "accepted by the amp but it changes nothing");
assert.equal(byName(list, "LOUDNESS_ON"), undefined, "its loudness capabilities are False");
assert.ok(list.every((a) => a.target === 372 && a.evidence?.startsWith("capability")));

const amp = ampOf(list, amp3Conns);
assert.equal(amp.inputs.length, 8);
assert.equal(amp.outputs.length, 8, "room selections and the proxy binding aren't ports");
assert.equal(amp.outputs[0].label, "Audio Output 1");
assert.equal(amp.outputs[0].detail, "Kitchen", "named by the room on Room Selection 1, once");
assert.equal(amp.outputs[1].detail, "Patio");
assert.equal(amp.outputs[2].detail, "");
assert.equal(amp.inputs[0].detail, "Audio Matrix");
assert.deepEqual(amp.levels.map((l) => l.kind), ["volume", "bass", "treble", "balance"]);
assert.deepEqual(amp.levels.map((l) => [l.min, l.max]), [[0, 100], [0, 100], [0, 100], [0, 100]]);
assert.equal(amp.levels.find((l) => l.kind === "balance")?.set?.def.name, "SET_BALANCE");
assert.equal(amp.levels.find((l) => l.kind === "volume")?.up?.def.name, "PULSE_VOL_UP");
assert.equal(amp.none?.a.def.name, "DISCONNECT_OUTPUT");
assert.ok(amp.mute?.on && amp.mute.off && amp.mute.toggle);
assert.equal(amp.loudness, null);
assert.equal(amp.gain, null);
assert.ok(isAmplifier(["amplifier", "amplifier.c4i"], amp, amp3Conns));

// What the panel sends, as sent to the Virtual Director's amp (each changed its variables).
const out1 = amp.outputs[0];
assert.deepEqual(routeParams(amp.route!, amp.inputs[2].value, out1, 0), [{ name: "INPUT", type: "INTEGER", value: "3002" }, { name: "OUTPUT", type: "INTEGER", value: "4000" }]);
const lv = (k: string) => amp.levels.find((l) => l.kind === k)!.set!.def;
assert.deepEqual(outputParams(lv("volume"), out1, 0, 30), [{ name: "OUTPUT", type: "INTEGER", value: "4000" }, { name: "LEVEL", type: "INTEGER", value: "30" }]);
assert.deepEqual(outputParams(lv("bass"), out1, 0, 3.4), [{ name: "OUTPUT", type: "INTEGER", value: "4000" }, { name: "LEVEL", type: "INTEGER", value: "3" }]);
assert.deepEqual(outputParams(amp.none!.a.def, amp.outputs[1], 1), [{ name: "OUTPUT", type: "INTEGER", value: "4001" }]);

// Its variables, as read back on the Virtual Director.
const v = (id: number, name: string, value: string): LiveVar => ({ owner: 372, id: String(id), name, value });
const st = ampStateOf([
  v(1000, "AUDIO_OUTPUT_01_INPUT", "3002"), v(1001, "AUDIO_OUTPUT_02_INPUT", "4294967295"), v(1002, "AUDIO_OUTPUT_03_INPUT", "0"),
  v(1900, "OUTPUT_01_VOLUME_LEVEL", "30"), v(1901, "OUTPUT_02_VOLUME_LEVEL", "-1"), v(1300, "OUTPUT_01_BASS_LEVEL", "3"),
  v(1500, "OUTPUT_01_BALANCE_LEVEL", "5"), v(1700, "OUTPUT_01_MUTE", "1"), v(1701, "OUTPUT_02_MUTE", "0"), v(9, "FIRMWARE", "1.2"),
], amp);
assert.equal(st.routes.get("4000"), "3002");
assert.equal(st.routes.get("4001"), null, "DISCONNECT_OUTPUT leaves 4294967295");
assert.equal(st.routes.get("4002"), null, "0 before the first route");
assert.equal(st.routes.has("4003"), false);
assert.deepEqual(st.outputs.get("4000"), { volume: 30, bass: 3, balance: 5, mute: true });
assert.deepEqual(st.outputs.get("4001"), { mute: false }, "-1 is not reported, not a level");
assert.equal(st.used.has("372:9"), false, "other variables are left for the state list");
assert.equal(st.used.size, 9, "a level not reported yet is still the panel's");

assert.equal(togglePick(amp.mute, true)?.def.name, "MUTE_OFF");
assert.equal(togglePick(amp.mute, false)?.def.name, "MUTE_ON");
assert.equal(togglePick({ toggle: amp.mute!.toggle }, true)?.def.name, "MUTE_TOGGLE");
assert.equal(togglePick(null, true), undefined);

// A driver that declares its commands, with zones and sources as lists of its own.
const zones = ["Zone 1", "Zone 2", "Zone 3", "Zone 4"];
const declared: Available[] = [
  cmd("SET_ZONE_SOURCE", prm("ZONE", "LIST", { items: zones }), prm("SOURCE", "LIST", { items: ["None", "Tuner", "Streamer", "Turntable"] })),
  cmd("SET_VOLUME", prm("ZONE", "LIST", { items: zones }), prm("VOLUME", "RANGED_INTEGER", { minimum: "0", maximum: "60" })),
  cmd("SET_BASS", prm("ZONE", "LIST", { items: zones }), prm("BASS", "RANGED_INTEGER", { minimum: "-12", maximum: "12" })),
  cmd("SET_VOLUME_LEVEL", prm("LEVEL", "INTEGER")),
  cmd("SET_INPUT_GAIN", prm("INPUT", "INTEGER"), prm("GAIN", "RANGED_INTEGER", { minimum: "-10", maximum: "10" })),
].map((def) => ({ target: 80, targetName: "Matrix", role: "device", def, evidence: null }));
const dConns = [conn(3000, "Line In 1", "input", ["STEREO"]), conn(3001, "Line In 2", "input", ["STEREO"]), conn(3002, "Line In 3", "input", ["STEREO"]),
  ...zones.map((z, i) => conn(4000 + i, `Speaker Out ${i + 1}`, "output", ["SPEAKER"]))];
const d = ampOf(declared, dConns);
assert.deepEqual(d.inputs.map((x) => x.label), ["Tuner", "Streamer", "Turntable"], "the list less its None");
assert.deepEqual(d.outputs.map((x) => x.value), zones);
assert.equal(d.none?.a.def.name, "SET_ZONE_SOURCE");
assert.equal(d.none?.input, "None");
assert.deepEqual(d.levels.map((l) => [l.kind, l.set?.def.name, l.min, l.max]), [["volume", "SET_VOLUME", 0, 60], ["bass", "SET_BASS", -12, 12]],
  "SET_VOLUME_LEVEL without a zone is no per-output command");
assert.deepEqual(routeParams(d.route!, "None", d.outputs[1], 1), [{ name: "ZONE", type: "LIST", value: "Zone 2" }, { name: "SOURCE", type: "LIST", value: "None" }]);
assert.deepEqual(outputParams(d.levels[1].set!.def, d.outputs[3], 3, -4), [{ name: "ZONE", type: "LIST", value: "Zone 4" }, { name: "BASS", type: "RANGED_INTEGER", value: "-4" }]);
assert.equal(d.gain?.a.def.name, "SET_INPUT_GAIN");
assert.deepEqual([d.gain?.min, d.gain?.max], [-10, 10]);
assert.deepEqual(inputParams(d.gain!.a.def, { key: "3001", label: "Line In 2", detail: "", value: "3001" }, 1, -3),
  [{ name: "INPUT", type: "INTEGER", value: "3001" }, { name: "GAIN", type: "RANGED_INTEGER", value: "-3" }]);
const dst = ampStateOf([
  { owner: 80, id: "1", name: "Zone 2 Source", value: "Streamer" }, { owner: 80, id: "2", name: "Zone 3 Source", value: "None" },
  { owner: 80, id: "3", name: "Zone 4 Bass", value: "-6" }, { owner: 80, id: "4", name: "Input 2 Gain", value: "4" },
], d);
assert.equal(dst.routes.get("Zone 2"), "Streamer");
assert.equal(dst.routes.get("Zone 3"), null);
assert.equal(dst.outputs.get("Zone 4")?.bass, -6);
assert.equal(dst.gains.get("Streamer"), 4, "inputs by position");
assert.ok(isAmplifier([], d, dConns), "a routing command with an output and several audio outputs");

// Not amplifiers: a video matrix, a receiver, an amp with one output.
const hdmi = [...[1, 2].map((i) => conn(3000 + i, `HDMI IN ${i}`, "input", ["HDMI"])), ...[1, 2].map((i) => conn(2000 + i, `HDMI OUT ${i}`, "output", ["HDMI"])),
  ...[1, 2].map((i) => conn(4000 + i, `Audio Out ${i}`, "output", ["STEREO"]))];
const route: Available = { target: 63, targetName: "Matrix", role: "avswitch", def: cmd("SET_INPUT", prm("INPUT", "INTEGER"), prm("OUTPUT", "INTEGER")), evidence: null };
assert.equal(isAmplifier(["avswitch"], ampOf([route], hdmi), hdmi), false, "video outputs: a video matrix");
assert.equal(isAmplifier(["receiver", "amplifier"], amp, amp3Conns), false);
const one = amp3Conns.filter((x) => x.id !== 4001 && !(x.id > 4001 && x.id < 4100));
assert.equal(isAmplifier(["amplifier"], ampOf(list, one), one), false, "one output");
console.log("control ok");
