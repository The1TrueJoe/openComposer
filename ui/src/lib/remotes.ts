/** Control4's handheld remotes as the Remote dialog draws them: the four models, which one a
 *  driver is, what each button sends for the room and which keys the room's current source
 *  can't take. Plain data and functions (no React), the UI side of crates/c4-project/src/remote.rs.
 *
 *  Every button goes to the room, as an SR remote's do: Director sends the button's name to the
 *  remote's room. Volume, mute and room off are the room's own commands; Watch and Listen pick
 *  the last source (`SELECT_LAST_WATCH`) or one from the list; the colour keys and Custom 1-3
 *  only fire the room's events; the room passes every other command on to the source it has
 *  selected (seen on the Virtual Director: "RD: Sending command: PLAY to device: 460"), so it
 *  can't say what a source ignores. A key is dimmed from the source's own command list instead. */

import type { RemoteModel } from "../api/types.ts";
import { normName, type Available } from "./control.ts";

export interface ModelInfo {
  id: RemoteModel;
  title: string;
  /** A touchscreen that shows the room's navigator (Halo, Neeo); the SR remotes show a text list. */
  touch: boolean;
}

export const MODELS: readonly ModelInfo[] = [
  { id: "sr260", title: "SR-260", touch: false },
  { id: "sr250", title: "SR-250", touch: false },
  { id: "halo", title: "Halo", touch: true },
  { id: "neeo", title: "Neeo Remote", touch: true },
];

export const modelInfo = (m: RemoteModel) => MODELS.find((x) => x.id === m)!;

/** The remote a driver file runs (`control4_sr250.c4i`…). The Remote Hub isn't a remote. */
export function modelOfDriver(driver: string | null | undefined): RemoteModel | null {
  const d = (driver ?? "").toLowerCase().replace(/\.c4[iz]$/, "");
  if (!d || d.includes("remote_hub")) return null;
  if (/sr-?250/.test(d)) return "sr250";
  if (/sr-?260/.test(d)) return "sr260";
  if (d.includes("halo")) return "halo";
  if (d.includes("neeo")) return "neeo";
  return null;
}

/** `event`: only fires the room's event of that name, for its programming. */
export type Route = "room" | "forward" | "select" | "event";

export interface KeyDef {
  route: Route;
  /** Command names, the one navigators send first; a source may spell it another way. */
  names: string[];
  label: string;
  /** Repeats while held (volume, channel, page). */
  repeat?: boolean;
}

const fwd = (label: string, ...names: string[]): KeyDef => ({ route: "forward", names, label });
const rep = (k: KeyDef): KeyDef => ({ ...k, repeat: true });
const ev = (label: string, name: string): KeyDef => ({ route: "event", names: [name], label });

/** Every key, by the name `room_remote` takes (crates/c4-project/src/remote.rs `KEYS`). */
export const KEYS = {
  room_off: { route: "room", names: ["ROOM_OFF"], label: "Room off" },
  watch: { route: "select", names: ["SELECT_LAST_WATCH"], label: "Watch" },
  listen: { route: "select", names: ["SELECT_LAST_LISTEN"], label: "Listen" },
  control4: { route: "room", names: ["CONTROL4"], label: "Control4 (on-screen navigator)" },
  volume_up: { route: "room", names: ["PULSE_VOL_UP"], label: "Volume up", repeat: true },
  volume_down: { route: "room", names: ["PULSE_VOL_DOWN"], label: "Volume down", repeat: true },
  mute: { route: "room", names: ["MUTE_TOGGLE"], label: "Mute" },
  up: rep(fwd("Up", "UP", "CURSOR_UP", "NAV_UP", "ARROW_UP")),
  down: rep(fwd("Down", "DOWN", "CURSOR_DOWN", "NAV_DOWN", "ARROW_DOWN")),
  left: rep(fwd("Left", "LEFT", "CURSOR_LEFT", "NAV_LEFT", "ARROW_LEFT")),
  right: rep(fwd("Right", "RIGHT", "CURSOR_RIGHT", "NAV_RIGHT", "ARROW_RIGHT")),
  ok: fwd("Select", "ENTER", "SELECT", "OK"),
  back: fwd("Back", "CANCEL", "BACK", "EXIT", "RETURN"),
  menu: fwd("Menu", "MENU"),
  guide: fwd("Guide", "GUIDE"),
  info: fwd("Info", "INFO", "DISPLAY"),
  prev: fwd("Previous channel", "RECALL", "PREV", "PREVIOUS_CHANNEL", "LAST", "LAST_CHANNEL"),
  page_up: rep(fwd("Page up", "PAGE_UP")),
  page_down: rep(fwd("Page down", "PAGE_DOWN")),
  channel_up: rep(fwd("Channel up", "PULSE_CH_UP", "CHANNEL_UP", "CH_UP")),
  channel_down: rep(fwd("Channel down", "PULSE_CH_DOWN", "CHANNEL_DOWN", "CH_DOWN")),
  play: fwd("Play", "PLAY", "PLAY_PAUSE"),
  pause: fwd("Pause", "PAUSE", "PLAY_PAUSE"),
  stop: fwd("Stop", "STOP"),
  rewind: fwd("Rewind", "SCAN_REV", "REWIND", "REW"),
  fast_forward: fwd("Fast forward", "SCAN_FWD", "FAST_FORWARD", "FF"),
  skip_back: fwd("Skip back", "SKIP_REV", "PREVIOUS", "PREV_TRACK"),
  skip_forward: fwd("Skip forward", "SKIP_FWD", "NEXT", "NEXT_TRACK"),
  record: fwd("Record", "RECORD", "REC"),
  dvr: fwd("DVR", "PVR", "DVR"),
  red: ev("Red", "PROGRAM_A"),
  green: ev("Green", "PROGRAM_B"),
  yellow: ev("Yellow", "PROGRAM_C"),
  blue: ev("Blue", "PROGRAM_D"),
  custom_1: ev("Custom 1", "CUSTOM_1"),
  custom_2: ev("Custom 2", "CUSTOM_2"),
  custom_3: ev("Custom 3", "CUSTOM_3"),
  dash: fwd("Dash", "DASH"),
  star: fwd("Star", "STAR", "ASTERISK"),
  pound: fwd("Pound", "POUND", "HASH"),
  ...Object.fromEntries(Array.from({ length: 10 }, (_, i) => [String(i), fwd(String(i), `NUMBER_${i}`, `DIGIT_${i}`, `NUM_${i}`)])),
} as Record<string, KeyDef>;

/** The room command a key sends: its fixed name, as an SR remote sends it (the room maps it to
 *  its source). The SR-250's CNCL key sends CANCEL; the touch remotes' Back key sends BACK. */
export function commandFor(key: string, model: RemoteModel): string {
  if (key === "back" && (model === "halo" || model === "neeo")) return "BACK";
  return KEYS[key]?.names[0] ?? key;
}

/** Why a key is dimmed, or null: only forwarded keys, and only when the source lists its
 *  commands and none of them is this key. A source that lists nothing may still take it. */
export function dimmedWhy(key: string, source: Available[] | null, sourceName: string | null): string | null {
  const k = KEYS[key];
  if (!k || k.route !== "forward" || !source || !source.length) return null;
  if (k.names.some((n) => source.some((a) => normName(a.def.name) === n))) return null;
  return `${sourceName ?? "The current source"} doesn't list ${k.names[0]}; the room passes it on anyway`;
}

/** Keyboard shortcuts while the remote is open. */
export function keyOfEvent(e: { key: string; metaKey?: boolean; ctrlKey?: boolean; altKey?: boolean }): string | null {
  if (e.metaKey || e.ctrlKey || e.altKey) return null;
  const map: Record<string, string> = {
    ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Enter: "ok", Backspace: "back",
    "+": "volume_up", "=": "volume_up", "-": "volume_down", _: "volume_down", m: "mute", M: "mute",
    PageUp: "channel_up", PageDown: "channel_down", " ": "play", "*": "star", "#": "pound",
  };
  if (/^[0-9]$/.test(e.key)) return e.key;
  return map[e.key] ?? null;
}

const roomKey = (room: number) => `oc.remote.room.${room}`;
const LAST = "oc.remote.last";

function stored(k: string): RemoteModel | null {
  try {
    const v = localStorage.getItem(k);
    return MODELS.some((m) => m.id === v) ? (v as RemoteModel) : null;
  } catch {
    return null;
  }
}

/** The remote to show first: the one last picked for this room, else the remote the room has,
 *  else the one last picked anywhere, else an SR-260. */
export function defaultModel(room: number, bound: RemoteModel[]): RemoteModel {
  return stored(roomKey(room)) ?? bound[0] ?? stored(LAST) ?? "sr260";
}

export function rememberModel(room: number, m: RemoteModel) {
  try {
    localStorage.setItem(roomKey(room), m);
    localStorage.setItem(LAST, m);
  } catch { /* private mode: it just isn't remembered */ }
}

/** A text list on an SR remote's screen: moves the highlight, wrapping at the ends. */
export function moveHighlight(at: number, by: number, length: number): number {
  if (length <= 0) return 0;
  return (((at + by) % length) + length) % length;
}
