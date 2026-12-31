/** The touch screen without the UI: what a tap on each kind of item sends, the state each tile
 *  shows, and practice mode's picture of the room (what the screen would show had the taps been
 *  sent). No components here (pages/design/TouchScreen.tsx draws it).
 *
 *  A tap is a `Press`: the command and parameters Live sends through `send_command`, the same
 *  path Room controls uses. Practice sends nothing and applies the press to `Practice` instead. */

import type { CommandParam } from "../api/types.ts";
import { findCommand, fillParams, isOn, lightStateOf, numberOf, paramType, stateOf, type Available, type LiveVar } from "./control.ts";

/** What tapping an item in a menu does; `room_touch_screen` names them the same way. */
export type TapKind = "watch" | "listen" | "light" | "scene" | "thermostat" | "shade" | "relay" | "security" | "camera" | "show";

const TAP: Record<string, TapKind> = {
  OrderedWatchList: "watch", OrderedListenList: "listen", OrderedLightList: "light", OrderedLightSceneList: "scene",
  OrderedComfortList: "thermostat", OrderedBlindList: "shade", OrderedContactRelayList: "relay", OrderedSecurityList: "security",
  OrderedCameraList: "camera",
};

export const tapKindOf = (list: string): TapKind => TAP[list] ?? "show";

/** One tap's command. */
export interface Press {
  a: Available;
  params: CommandParam[];
}

/** The controller's built-in sources (Weather) sit near the top of the id range; they take no commands. */
export const isBuiltIn = (id: number) => id >= 0x7fffffff;

// ---- lights ---------------------------------------------------------------------------------------

/** On/off and level as a tile shows them, practice's picture laid over the device's report. */
export function lightOf(vars: LiveVar[], sim?: DeviceSim): { on: boolean | null; level: number | null } {
  const s = lightStateOf(vars);
  const level = sim?.level ?? s.level;
  const on = sim?.on ?? (sim?.level != null ? sim.level > 0 : s.on);
  return { on, level };
}

/** A tap on a light: TOGGLE when it takes one, else ON or OFF by what it shows now. */
export function lightTap(available: Available[], on: boolean | null): Press | null {
  const a = findCommand(available, "TOGGLE") ?? (on ? findCommand(available, "OFF") : findCommand(available, "ON"));
  return a ? { a, params: [] } : null;
}

/** The level slider: SET_LEVEL (or a ramp) with the level. */
export function levelPress(available: Available[], level: number): Press | null {
  const a = findCommand(available, "SET_LEVEL", "RAMP_TO_LEVEL", "SET_BRIGHTNESS_TARGET");
  if (!a) return null;
  const v = String(Math.round(Math.max(0, Math.min(100, level))));
  return { a, params: fillParams(a.def, [[/level|brightness|target/i, () => v], [/time|rate/i, () => "0"]], [{ name: "LEVEL", type: "INTEGER", value: v }]) };
}

// ---- thermostats ----------------------------------------------------------------------------------

export interface Thermostat {
  temp: number | null;
  heat: number | null;
  cool: number | null;
  single: number | null;
  mode: string | null;
  /** What it's doing now: heating, cooling or neither. */
  running: "heat" | "cool" | "idle";
  scale: "F" | "C";
}

const pick = (vars: LiveVar[], re: RegExp) => vars.find((v) => re.test(v.name.toUpperCase()))?.value ?? null;

/** A thermostat's reading and setpoints, by the names Room controls reads them under. */
export function thermostatOf(vars: LiveVar[], sim?: DeviceSim): Thermostat {
  const state = pick(vars, /^HVAC_?STATE$/);
  return {
    temp: numberOf(pick(vars, /^(CURRENT_)?TEMPERATURE(_[FC])?$/)),
    heat: sim?.heat ?? numberOf(pick(vars, /HEAT_?SETPOINT/)),
    cool: sim?.cool ?? numberOf(pick(vars, /COOL_?SETPOINT/)),
    single: sim?.single ?? numberOf(pick(vars, /SINGLE_?SETPOINT/)),
    mode: sim?.mode ?? pick(vars, /^HVAC_?MODE$/),
    running: state && /heat/i.test(state) ? "heat" : state && /cool/i.test(state) ? "cool" : "idle",
    scale: /^c/i.test(pick(vars, /^SCALE$/) ?? "") ? "C" : "F",
  };
}

const SETPOINT = { heat: "SET_SETPOINT_HEAT", cool: "SET_SETPOINT_COOL", single: "SET_SETPOINT_SINGLE" } as const;

/** A setpoint's − or +: the setpoint command with the new value, inside the range it declares. */
export function setpointPress(available: Available[], which: keyof typeof SETPOINT, value: number): Press | null {
  const a = findCommand(available, SETPOINT[which]);
  if (!a) return null;
  const def = a.def.params[0];
  const lo = def?.minimum != null ? Number(def.minimum) : -Infinity, hi = def?.maximum != null ? Number(def.maximum) : Infinity;
  if (value < lo || value > hi) return null;
  return { a, params: def ? [{ name: def.name, type: paramType(def), value: String(value) }] : [{ name: "SETPOINT", type: "NUMBER", value: String(value) }] };
}

/** The modes a thermostat offers (its SET_MODE_HVAC list) and the press for each. */
export function modePresses(available: Available[]): { mode: string; press: Press }[] {
  const a = findCommand(available, "SET_MODE_HVAC");
  const def = a?.def.params[0];
  if (!a || !def) return [];
  return def.items.map((mode) => ({ mode, press: { a, params: [{ name: def.name, type: "STRING", value: mode }] } }));
}

// ---- shades, relays and the rest ------------------------------------------------------------------

export type ShadeMove = "open" | "stop" | "close";
const SHADE: Record<ShadeMove, string[]> = { open: ["OPEN", "UP", "RAISE"], stop: ["STOP"], close: ["CLOSE", "DOWN", "LOWER"] };

export function shadePress(available: Available[], move: ShadeMove): Press | null {
  const a = findCommand(available, ...SHADE[move]);
  return a ? { a, params: [] } : null;
}

/** A shade's or relay's state line: its level, or the word it reports. */
export function stateLine(vars: LiveVar[], sim?: DeviceSim): string | null {
  if (sim?.state) return sim.state;
  const level = numberOf(stateOf(vars, "LEVEL", "SHADE_LEVEL", "LEVEL_TARGET", "POSITION"));
  if (level != null) return `${level}% open`;
  const word = stateOf(vars, "STATE", "RELAY_STATE", "CONTACT_STATE", "DOOR_STATE", "PANEL_STATE", "ARM_STATE", "DISPLAY_TEXT");
  if (word == null || word.trim() === "") return null;
  return /^[01]$/.test(word.trim()) ? (isOn(word) ? "Closed" : "Open") : word;
}

/** A relay's buttons: Open and Close when it takes them, else one Toggle. */
export function relayPresses(available: Available[]): { label: string; press: Press }[] {
  const open = findCommand(available, "OPEN"), close = findCommand(available, "CLOSE"), toggle = findCommand(available, "TOGGLE", "TRIGGER");
  if (open && close) return [{ label: "Open", press: { a: open, params: [] } }, { label: "Close", press: { a: close, params: [] } }];
  return toggle ? [{ label: "Toggle", press: { a: toggle, params: [] } }] : [];
}

/** A scene's tap, when its driver declares something to run it by. */
export function scenePress(available: Available[]): Press | null {
  const a = findCommand(available, "ACTIVATE", "ACTIVATE_SCENE", "TOGGLE", "ON");
  return a ? { a, params: [] } : null;
}

// ---- practice -------------------------------------------------------------------------------------

/** What practice mode shows for one device instead of its report. */
export interface DeviceSim {
  on?: boolean;
  level?: number;
  heat?: number;
  cool?: number;
  single?: number;
  mode?: string;
  /** A shade or relay's state line. */
  state?: string;
}

/** The room as practice mode draws it. */
export interface Practice {
  /** The source being watched or listened to; 0 when nothing. */
  watching?: number;
  listening?: number;
  off?: boolean;
  volume?: number;
  muted?: boolean;
  devices: Record<number, DeviceSim>;
}

export const NO_PRACTICE: Practice = { devices: {} };

/** `p` with one device's picture changed. */
export const simDevice = (p: Practice, id: number, change: DeviceSim): Practice =>
  ({ ...p, devices: { ...p.devices, [id]: { ...p.devices[id], ...change } } });

/** What practice shows after picking a source: one plays at a time, and the room comes on. */
export function simPick(p: Practice, kind: "watch" | "listen", id: number): Practice {
  return { ...p, off: false, watching: kind === "watch" ? id : 0, listening: kind === "listen" ? id : 0 };
}

/** Room off: nothing plays. */
export const simOff = (p: Practice): Practice => ({ ...p, off: true, watching: 0, listening: 0 });

/** What a light shows after `press` in practice. */
export function simLight(press: Press, was: { on: boolean | null; level: number | null }): DeviceSim {
  const n = press.a.def.name.toUpperCase();
  if (n === "OFF") return { on: false };
  if (n === "ON") return { on: true, level: was.level && was.level > 0 ? was.level : 100 };
  if (n === "TOGGLE") return was.on ? { on: false } : { on: true, level: was.level && was.level > 0 ? was.level : 100 };
  const v = numberOf(press.params.find((x) => /level|brightness|target/i.test(x.name))?.value ?? null);
  return v == null ? {} : { on: v > 0, level: v };
}

