// Checks for mediaGrid.ts, run by `npm test` under node.
import assert from "node:assert/strict";
import type { MediaGridMenu } from "../api/types.ts";
import { mark, toCsv, toText, view } from "./mediaGrid.ts";

const m: MediaGridMenu = {
  sources: [
    { id: 41, name: "Apple TV", room: "Living", driver: "appletv.c4z", connected: true, rooms: 1 },
    { id: 71, name: "Blu-ray, Den", room: "Den", driver: "bluray.c4z", connected: false, rooms: 0 },
  ],
  rooms: [
    { id: 10, name: "Living", floor: "Main", hidden: false, endpoints: [{ id: 21, name: "Living TV" }], note: null, cells: [
      { source: 41, status: "plays", reason: "Plays here", silent: true },
      { source: 71, status: "none", reason: "not connected" },
    ] },
    { id: 11, name: "Den", floor: "Main", hidden: false, endpoints: [{ id: 61, name: "Den TV" }], note: "Nothing reaches Den TV", cells: [
      { source: 71, status: "no_path", reason: "Its video outputs aren't connected to anything." },
      { source: 41, status: "none", reason: "No path" },
    ] },
    { id: 12, name: "Kitchen", floor: "Main", hidden: false, endpoints: [], note: "No video end-point", cells: [] },
  ],
  counts: { plays: 1, hidden: 0, gaps: 1 },
};

const all = view(m, { room: "", source: "", gapsOnly: false });
assert.equal(all.rooms.length, 3);
assert.equal(all.rooms[1].cells[0].source, 41, "cells line up with the columns, whatever order the backend sent");
assert.equal(mark(all.rooms[0].cells[0]), "plays, no sound");
assert.equal(mark(undefined), "");

const gaps = view(m, { room: "", source: "", gapsOnly: true });
assert.deepEqual(gaps.sources.map((s) => s.id), [71], "only the loose Blu-ray");
assert.deepEqual(gaps.rooms.map((r) => r.room.id), [11, 12], "Living has no gap");

const den = view(m, { room: "den", source: "", gapsOnly: false });
assert.deepEqual(den.rooms.map((r) => r.room.id), [11]);

const csv = toCsv(all).split("\n");
assert.equal(csv[0], 'Room,Floor,End-points,Apple TV,"Blu-ray, Den"');
assert.equal(csv[1], 'Living,Main,Living TV,"plays, no sound",');
assert.equal(csv[2], "Den,Main,Den TV,,gap");

const text = toText(all, "watch", "Test House");
assert.match(text, /^Watch in Test House/);
assert.match(text, /Living \(Main\): on Living TV\n {2}plays: Apple TV \(no sound\)/);
assert.match(text, /gap: Blu-ray, Den: Its video outputs/);
assert.match(text, /Kitchen \(Main\): no video end-point/);
assert.match(text, /outputs connected to nothing: Blu-ray, Den/);
