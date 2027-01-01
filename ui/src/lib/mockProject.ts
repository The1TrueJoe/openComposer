/** Project settings for the fixture backend (mock.ts): the location Director keeps, a few
 *  postcodes from the built-in table, and the owner and notes openComposer keeps. The owner
 *  and notes are invented. */

import type { LightingDefaults, LightingDefaultsView, LocationField, Op, PostcodePlace, ProjectLocation, ProjectNotes, ProjectSettings } from "../api/types";

type Sleep = (ms: number) => Promise<unknown>;

export const PROJECT_ACTIONS = new Set(["project_settings", "find_postcode", "lighting_defaults", "set_lighting_defaults"]);

const COUNTRIES: [string, string][] = [
  ["US", "United States"], ["CA", "Canada"], ["GB", "United Kingdom"], ["AU", "Australia"], ["NZ", "New Zealand"], ["IE", "Ireland"],
  ["MX", "Mexico"], ["DE", "Germany"], ["FR", "France"], ["ES", "Spain"], ["IT", "Italy"], ["NL", "Netherlands"], ["ZA", "South Africa"], ["AE", "United Arab Emirates"],
];

const location: ProjectLocation = {
  postcode: "", latitude: "33.7", longitude: "-78.89", time_zone: "America/New_York",
  country_code: "US", country_name: "United States", city_name: "Myrtle Beach, SC",
};

let kept: ProjectNotes = {
  owner: { name: "Sam and Alex Rivera", phone: "(843) 555-0142", email: "rivera.house@example.com", address: "12 Dune View Lane\nMyrtle Beach, SC 29577" },
  notes: "Call ahead: the owners work from home on weekdays.\nRack is in the garage closet; the UPS was replaced in 2026.",
  town: "",
};

let lighting: LightingDefaults = {
  offer_on_add: true,
  paddle: { top_on: "0000ff", top_off: "000000", bottom_on: "000000", bottom_off: "0000ff" },
  keypad: { on: "0000ff", off: "000000" },
  rates: { click_up: 500, click_down: 750, hold_up: 4000, hold_down: 4000 },
};

/** The fixture's one dimmer (Gen 3, light_v2 proxy #31) as its proxy reports its rates. */
const DIMMER_RATES = { click_up: 250, click_down: 750, hold_up: 5000, hold_down: 5000 };

/** What apply_lighting_defaults sends the fixture's dimmer: its rates, hold first where needed. */
export function lightingOps(): Op[] {
  const r = lighting.rates;
  if (!r) return [];
  const ops: Op[] = [];
  for (const dir of ["up", "down"] as const) {
    const click = r[`click_${dir}`], hold = r[`hold_${dir}`];
    const c: Op = { op: "send_command", device: 31, command: `SET_CLICK_RATE_${dir.toUpperCase()}`, params: [{ name: "RATE", type: "STRING", value: String(click) }] };
    const h: Op = { op: "send_command", device: 31, command: `SET_HOLD_RATE_${dir.toUpperCase()}`, params: [{ name: "RATE", type: "STRING", value: String(hold) }] };
    const pair = click <= DIMMER_RATES[`hold_${dir}`] ? [c, h] : [h, c];
    ops.push(...pair.filter((o) => o === c ? click !== DIMMER_RATES[`click_${dir}`] : hold !== DIMMER_RATES[`hold_${dir}`]));
  }
  return ops;
}

const TABLE: PostcodePlace[] = [
  { country: "US", country_name: "United States", postcode: "29577", place: "Myrtle Beach", region: "SC", latitude: 33.70, longitude: -78.91, time_zone: "America/New_York" },
  { country: "US", country_name: "United States", postcode: "10001", place: "New York", region: "NY", latitude: 40.75, longitude: -74.00, time_zone: "America/New_York" },
  { country: "US", country_name: "United States", postcode: "80202", place: "Denver", region: "CO", latitude: 39.75, longitude: -105.00, time_zone: "America/Denver" },
  { country: "GB", country_name: "United Kingdom", postcode: "SW1", place: "Pimlico", region: "ENG", latitude: 51.49, longitude: -0.14, time_zone: "Europe/London" },
  { country: "CA", country_name: "Canada", postcode: "M5V", place: "Downtown Toronto", region: "ON", latitude: 43.64, longitude: -79.40, time_zone: "America/Toronto" },
  { country: "AU", country_name: "Australia", postcode: "2000", place: "The Rocks", region: "NSW", latitude: -33.86, longitude: 151.21, time_zone: "Australia/Sydney" },
];

function find(code: string, country?: string): PostcodePlace[] {
  const c = code.trim().toUpperCase(), squashed = c.replace(/\s+/g, "");
  const forms = [c, squashed, /^\d{5}/.exec(c)?.[0], squashed.slice(0, 3), c.split(" ")[0], c.split(" ")[0].replace(/[A-Z]$/, "")].filter(Boolean) as string[];
  for (const f of forms) {
    const hit = TABLE.filter((p) => p.postcode === f && (!country || p.country === country.toUpperCase()));
    if (hit.length) return hit;
  }
  return [];
}

/** The sunrise equation, as project_settings.rs has it. */
function sunTimes(lat: number, lon: number, date: Date): [Date, Date] | null {
  const r = (d: number) => (d * Math.PI) / 180;
  const n = Math.floor(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()) / 86400000) - 10957;
  const j = n - lon / 360;
  const m = (((357.5291 + 0.98560028 * j) % 360) + 360) % 360;
  const c = 1.9148 * Math.sin(r(m)) + 0.02 * Math.sin(r(2 * m)) + 0.0003 * Math.sin(r(3 * m));
  const l = (m + c + 180 + 102.9372) % 360;
  const transit = 2451545 + j + 0.0053 * Math.sin(r(m)) - 0.0069 * Math.sin(r(2 * l));
  const decl = Math.asin(Math.sin(r(l)) * Math.sin(r(23.4397)));
  const cosW = (Math.sin(r(-0.833)) - Math.sin(r(lat)) * Math.sin(decl)) / (Math.cos(r(lat)) * Math.cos(decl));
  if (cosW < -1 || cosW > 1) return null;
  const w = (Math.acos(cosW) * 180) / Math.PI;
  const at = (jd: number) => new Date(Math.round((jd - 2440587.5) * 86400) * 1000);
  return [at(transit - w / 360), at(transit + w / 360)];
}

function sun(): ProjectSettings["sun"] {
  const lat = Number(location.latitude), lon = Number(location.longitude);
  if (!location.latitude || !location.longitude || Number.isNaN(lat) || Number.isNaN(lon)) return null;
  const clock = (d: Date) => d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit", timeZone: location.time_zone || "UTC" });
  const today = new Date();
  const t = sunTimes(lat, lon, today);
  return { date: today.toISOString().slice(0, 10), sunrise: t ? clock(t[0]) : null, sunset: t ? clock(t[1]) : null };
}

const FIELD_OF: Record<LocationField, keyof ProjectLocation> = {
  postcode: "postcode", latitude: "latitude", longitude: "longitude", time_zone: "time_zone", country: "country_code",
};

/** The Director ops set_project_settings proposes, and the kept part saved at once. */
export function projectChanges(a: Record<string, unknown>): { ops: Op[]; saved: boolean; kept: ProjectNotes } {
  const ops: Op[] = [];
  for (const field of ["country", "postcode", "latitude", "longitude", "time_zone"] as LocationField[]) {
    const v = a[field];
    if (typeof v !== "string") continue;
    const value = field === "postcode" || field === "country" ? v.trim().toUpperCase() : v.trim();
    if ((field === "latitude" || field === "longitude") && (value === "" || Number.isNaN(Number(value)))) throw `a ${field} is a number of degrees (got “${v}”)`;
    if (field === "time_zone" && !/^[A-Za-z_]+(\/[A-Za-z_+-]+)*$/.test(value)) throw `“${v}” isn't a time zone name like America/New_York`;
    const before = location[FIELD_OF[field]];
    const same = field === "latitude" || field === "longitude" ? Number(before) === Number(value) : before.toUpperCase() === value.toUpperCase();
    if (!same) ops.push({ op: "set_project_location", field, value, before });
  }
  const next: ProjectNotes = {
    owner: (a.owner as ProjectNotes["owner"] | undefined) ?? kept.owner,
    notes: typeof a.notes === "string" ? a.notes.trimEnd() : kept.notes,
    town: typeof a.town === "string" ? a.town.trim() : kept.town,
  };
  const saved = JSON.stringify(next) !== JSON.stringify(kept);
  kept = next;
  return { ops, saved, kept };
}

export function describeLocation(op: Extract<Op, { op: "set_project_location" }>): string {
  const label = op.field === "time_zone" ? "time zone" : op.field;
  const shown = (v: string) => v || "none";
  return `Set the project's ${label} to ${shown(op.value)}${op.before != null ? ` (was ${shown(op.before)})` : ""}`;
}

export function applyLocation(op: Extract<Op, { op: "set_project_location" }>) {
  location[FIELD_OF[op.field]] = op.value;
  if (op.field === "country") location.country_name = COUNTRIES.find(([c]) => c === op.value)?.[1] ?? op.value;
}

export async function projectAct(name: string, a: Record<string, unknown>, sleep: Sleep, projectName: string): Promise<unknown> {
  await sleep(120);
  if (name === "lighting_defaults") {
    const v: LightingDefaultsView = {
      defaults: structuredClone(lighting),
      director: { top_on: "0000ff", top_off: "000000", bottom_on: "000000", bottom_off: "0000ff", toggle_on: "0000ff", toggle_off: "000000", backlight: "000000" },
      devices: 2,
    };
    return v;
  }
  if (name === "set_lighting_defaults") {
    const d = a.defaults as LightingDefaults;
    const r = d.rates;
    if (r && (r.click_up > r.hold_up || r.click_down > r.hold_down)) throw "a click rate can't be longer than the hold rate in the same direction: dimmers cut it to the hold rate";
    lighting = structuredClone(d);
    return { saved: true, defaults: lighting };
  }
  if (name === "find_postcode") {
    const places = find(String(a.postcode ?? ""), a.country as string | undefined);
    return { places, note: places.length ? "The time zone is the nearest town's: near a zone's edge, check it." : `No place for “${String(a.postcode).trim()}” in openComposer's postcode table (US, CA, GB, AU, NZ); enter the coordinates and time zone yourself.` };
  }
  const out: ProjectSettings = {
    project: projectName,
    location: { ...location },
    sun: sun(),
    time_zone_known: true,
    kept: structuredClone(kept),
    postcode_countries: ["US", "CA", "GB", "AU", "NZ"],
    countries: COUNTRIES.map(([code, name]) => ({ code, name })),
  };
  return out;
}
