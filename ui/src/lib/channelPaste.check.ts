// Run by `npm test` under node: the ways a channel list gets pasted are all read, and what the
// tuner has already, or the paste says twice, is told apart.
import assert from "node:assert/strict";
import { missing, readPaste } from "./channelPaste.ts";

const have = [{ id: 7, channel: "5", name: "NBC" }];
const rows = readPaste([
  "101.1 KISS FM",
  "5\tNBC",
  "  ",
  "7-1, ABC News",
  "12 - PBS Kids",
  "2;CBS;",
  "ESPN",
  "7-1 abc news",
].join("\n"), have);

assert.deepEqual(rows, [
  { line: 1, status: "new", spec: { channel: "101.1", name: "KISS FM" } },
  { line: 2, status: "have", spec: { channel: "5", name: "NBC" }, id: 7 },
  { line: 4, status: "new", spec: { channel: "7-1", name: "ABC News" } },
  { line: 5, status: "new", spec: { channel: "12", name: "PBS Kids" } },
  { line: 6, status: "new", spec: { channel: "2", name: "CBS" } },
  { line: 7, status: "unread", text: "ESPN" },
  { line: 8, status: "again", spec: { channel: "7-1", name: "abc news" } },
]);

const ch = (id: number, channel: string, name: string) => ({ id, device: 1, kind: "video" as const, channel, name, genre: "", description: "", audio_only: false });
assert.deepEqual(missing([ch(1, "5", "NBC"), ch(2, "6", "FOX"), ch(3, "6", "fox")], [{ channel: "5", name: "nbc" }]).map((c) => c.id), [2]);

console.log("channelPaste: pasted lines read");
