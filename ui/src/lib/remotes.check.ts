// Checks for remotes.ts, run by `npm test` under node.
import assert from "node:assert/strict";
import type { Available } from "./control.ts";
import { commandFor, dimmedWhy, KEYS, keyOfEvent, modelOfDriver, moveHighlight } from "./remotes.ts";

assert.equal(modelOfDriver("control4_sr250.c4i"), "sr250");
assert.equal(modelOfDriver("Control4_SR260.c4i"), "sr260");
assert.equal(modelOfDriver("control4_neeo_remote.c4z"), "neeo");
assert.equal(modelOfDriver("control4_halo.c4z"), "halo");
assert.equal(modelOfDriver("control4_remote_hub.c4z"), null, "the hub isn't a remote");
assert.equal(modelOfDriver(null), null);

assert.equal(commandFor("watch", "sr260"), "SELECT_LAST_WATCH");
assert.equal(commandFor("dvr", "sr250"), "PVR");
assert.equal(commandFor("back", "sr250"), "CANCEL");
assert.equal(commandFor("back", "neeo"), "BACK");
assert.equal(commandFor("custom_2", "halo"), "CUSTOM_2");
assert.equal(KEYS.red.route, "event");
assert.equal(KEYS.channel_up.repeat, true);

const has = (...names: string[]): Available[] => names.map((name) => ({ target: 1, targetName: "Roku", role: "media_player", def: { name, description: "", params: [] }, evidence: null }));
assert.equal(dimmedWhy("play", null, null), null, "nothing known: nothing dimmed");
assert.equal(dimmedWhy("play", has("PLAY"), "Roku"), null);
assert.equal(dimmedWhy("play", has("PLAY_PAUSE"), "Roku"), null, "another spelling counts");
assert.match(dimmedWhy("guide", has("PLAY"), "Roku") ?? "", /Roku doesn't list GUIDE/);
assert.equal(dimmedWhy("volume_up", has("PLAY"), "Roku"), null, "the room's own keys never dim");
assert.equal(dimmedWhy("red", has("PLAY"), "Roku"), null, "event keys never dim");

assert.equal(keyOfEvent({ key: "ArrowUp" }), "up");
assert.equal(keyOfEvent({ key: "Backspace" }), "back");
assert.equal(keyOfEvent({ key: "7" }), "7");
assert.equal(keyOfEvent({ key: "m" }), "mute");
assert.equal(keyOfEvent({ key: "m", metaKey: true }), null, "app shortcuts are left alone");

assert.equal(moveHighlight(0, -1, 4), 3);
assert.equal(moveHighlight(3, 1, 4), 0);
assert.equal(moveHighlight(0, 1, 0), 0);
console.log("remotes ok");
