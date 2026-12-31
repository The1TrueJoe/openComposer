// The live event feed in the browser build: a few minutes of a house in use (lights, a
// receiver's volume, a thermostat dropping off the network), then a new entry now and then,
// pushed as `event-feed` like the backend's.

import type { EventFeed, FeedEntry, FeedLink, FeedType } from "../api/types.ts";
import type { MProject } from "./fixtures.ts";

type Raw = { type: FeedType; device: number; variable?: number; value?: string; text?: string; command?: string; params?: Record<string, string>; binding?: number; status?: string };

const NOTE = "Director doesn't say when a programming event fires, so a button press shows up as what it changes: variables, driver output and data, and devices going online or offline. A driver with the event tap on (Drivers › Test bench) also shows each event it fires.";

const SCRIPT: Raw[] = [
  { type: "network", device: 50, binding: 6001, status: "offline" },
  { type: "variable", device: 22, variable: 1001, value: "35" },
  { type: "variable", device: 22, variable: 1001, value: "38" },
  { type: "output", device: 22, text: "Denon AVR: <- MV38 (volume 38)" },
  { type: "variable", device: 22, variable: 1001, value: "42" },
  { type: "variable", device: 30, variable: 1001, value: "1" },
  { type: "variable", device: 30, variable: 1000, value: "40" },
  { type: "data", device: 31, command: "light_level", params: { value: "40" } },
  { type: "variable", device: 30, variable: 1000, value: "65" },
  { type: "data", device: 31, command: "light_level", params: { value: "65" } },
  { type: "variable", device: 22, variable: 1001, value: "40" },
  { type: "variable", device: 100001, variable: 1100, value: "1" },
  { type: "output", device: 20, text: "[openComposer event] On" },
  { type: "variable", device: 20, variable: 1000, value: "On" },
  { type: "variable", device: 20, variable: 1001, value: "HDMI 2" },
  { type: "data", device: 24, command: "PLAY_STATE", params: { STATE: "Playing", TITLE: "Morning News" } },
  { type: "variable", device: 24, variable: 1001, value: "Playing" },
  { type: "network", device: 50, binding: 6001, status: "online" },
  { type: "variable", device: 22, variable: 1001, value: "36" },
];

let seq = 0;
const kept: FeedEntry[] = [];
let started = false;

function label(p: MProject, r: Raw, at: Date): FeedEntry {
  const it = p.items.get(r.device);
  const name = it ? (it.kind === "device" && it.children.length === 1 ? p.items.get(it.children[0])?.name ?? it.name : it.name) : r.device === 100001 ? "Variables" : `#${r.device}`;
  let room: { id: number; name: string } | undefined;
  for (let at2 = it?.parent ?? null; at2 != null; at2 = p.items.get(at2)?.parent ?? null) {
    const up = p.items.get(at2);
    if (up?.kind === "room") { room = { id: up.id, name: up.name }; break; }
  }
  const vname = r.type === "variable" ? p.variables.find((v) => v.device === r.device && v.id === r.variable)?.name : undefined;
  const said = r.type === "output" ? /^\[openComposer event\]\s*(.+)$/.exec(r.text ?? "")?.[1] : undefined;
  const evId = said ? Number(Object.entries(p.catalog.get(r.device)?.events ?? {}).find(([, n]) => n.toLowerCase() === said.toLowerCase())?.[0]) : NaN;
  const fired = said ? { name: said, device: Number.isFinite(evId) ? r.device : undefined, event: Number.isFinite(evId) ? evId : undefined } : undefined;
  const summary = fired ? `${name} fired ${fired.name}` : r.type === "variable" ? `${name} ${vname ?? `variable ${r.variable}`} = ${r.value}`
    : r.type === "output" ? `${name} printed: ${r.text}`
    : r.type === "data" ? `${name} sent ${r.command} ${Object.entries(r.params ?? {}).map(([k, v]) => (k === "value" ? v : `${k}=${v}`)).join(" ")}`
    : r.type === "network" ? `${name} went ${r.status} (network binding ${r.binding})` : name;
  const owners = [r.device, ...(it?.children ?? [])];
  const links: FeedLink[] = [];
  for (const [k, lines] of p.programming) {
    const [d, e] = k.split(":").map(Number);
    if (!owners.includes(d) || !lines.length) continue;
    const ev = p.catalog.get(d)?.events?.[e] ?? `Event ${e}`;
    links.push({ device: d, event: e, name: d === r.device ? ev : `${p.items.get(d)?.name ?? `#${d}`} › ${ev}`, lines: lines.length });
  }
  // The Kitchen Keypad's buttons run the kitchen lights: a light change links there too.
  if (r.device === 30) for (const k of ["32:1", "32:3"]) {
    const [d, e] = k.split(":").map(Number);
    const lines = p.programming.get(k)?.length ?? 0;
    if (lines) links.push({ device: d, event: e, name: `Kitchen Keypad › ${p.catalog.get(d)?.events?.[e] ?? `Button ${e}`}`, lines });
  }
  seq++;
  return {
    seq, at: at.toISOString(), type: r.type, device: r.device, variable: r.variable, value: r.value, command: r.command, params: r.params,
    binding: r.binding, status: r.status, name: undefined, device_name: name, room: room?.id, room_name: room?.name, variable_name: vname, fired, summary, text: r.text,
    programming: links.sort((a, b) => b.lines - a.lines),
  };
}

/** `event_feed`: the entries so far; the first read starts a new one every few seconds. */
export function feedAct(p: MProject, director: string, a: Record<string, unknown>, emit: (events: FeedEntry[]) => void): EventFeed {
  if (!kept.length) {
    const t0 = Date.now() - SCRIPT.length * 4300;
    SCRIPT.forEach((r, i) => kept.push(label(p, r, new Date(t0 + i * 4300 + (i % 3) * 37))));
  }
  if (!started) {
    started = true;
    let i = 0;
    const next = () => {
      const e = label(p, SCRIPT[(i++ * 5 + 1) % SCRIPT.length], new Date());
      kept.push(e);
      emit([e]);
      setTimeout(next, 6000);
    };
    setTimeout(next, 6000);
  }
  const after = Number(a.after ?? 0);
  return { director, last_seq: seq, kept: 2000, note: NOTE, events: kept.filter((e) => e.seq > after) };
}
