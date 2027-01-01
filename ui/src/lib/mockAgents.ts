/** The browser preview's built-in agents: a Scheduler with a week of events, Advanced
 *  Lighting scenes, announcements, a Wake/Sleep room and notifications, answering
 *  `agent_view` and the agents' ops roughly the way crates/opencomposer-core/src/agent_views.rs and
 *  crates/c4-ops/src/agent_ops.rs do. Fixture data only. */

import type {
  AgentCatalog, AgentKind, AgentView, AnnouncementSpec, CommServerMode, FeatureMode, MediaSceneRoom, MemberOptions, RingType, SceneSettings, Change, CodeLineView, EmailTemplateSpec, ItemRef, LightStep, NamedRef, Op, PushTemplateSpec, ScheduleRow, ScheduleSpec, TimerSpec,
  WakeSleepSpec, Weekday, LibraryDriver,
} from "../api/types.ts";

type Ctx = {
  ref: (id: number) => NamedRef;
  itemRef: (id: number) => ItemRef;
  programming: (agent: number, event: number) => CodeLineView[];
  dropProgramming: (agent: number, event: number) => void;
};

type Entry = { id: number; spec: ScheduleSpec; locked: boolean; hidden: boolean; creator: number; category: string };

const spec = (s: Partial<ScheduleSpec> & Pick<ScheduleSpec, "name">): ScheduleSpec => ({
  enabled: true, time_base: "clock", minutes: 0, randomize_minutes: 0, start_date: "2025-01-01", start_on: null,
  repeat: "daily", every: 1, days: [], end_date: null, ...s,
});

// Ids match the fixture's programming ("90:1", "90:3") and catalog events.
const SCHEDULER = 90;
let nextId = 6;
const entries: Entry[] = [
  { id: 1, spec: spec({ name: "Sunset", time_base: "sunset" }), locked: false, hidden: false, creator: 0, category: "" },
  { id: 2, spec: spec({ name: "Sunrise", time_base: "sunrise", minutes: 15 }), locked: false, hidden: false, creator: 0, category: "" },
  { id: 3, spec: spec({ name: "Weekday 6:30 AM", minutes: 390, repeat: "weekly", days: ["monday", "tuesday", "wednesday", "thursday", "friday"] }),
    locked: false, hidden: false, creator: 0, category: "" },
  { id: 4, spec: spec({ name: "Holiday lights", time_base: "sunset", minutes: -10, start_date: "2025-12-01", end_date: "2026-01-06", enabled: false }),
    locked: false, hidden: false, creator: 0, category: "" },
  { id: 5, spec: spec({ name: "Component Auto Update Event", minutes: 201, repeat: "weekly",
    days: ["sunday", "monday", "tuesday", "wednesday", "friday", "saturday"] }), locked: false, hidden: false, creator: 44, category: "" },
];

const DAYS: Weekday[] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const SHORT = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const SUN = { sunrise: "07:23", sunset: "18:36", timezone: "EDT" };

const clock = (m: number) => {
  const h = Math.floor(((m % 1440) + 1440) % 1440 / 60), mm = ((m % 60) + 60) % 60;
  return `${h % 12 === 0 ? 12 : h % 12}:${String(mm).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
};
const toMin = (hhmm: string) => Number(hhmm.slice(0, 2)) * 60 + Number(hhmm.slice(3));

/** The entries people made, for the home guide report. */
export const peopleSchedules = () => entries.filter((e) => !e.hidden && e.creator === 0).map((e) => ({ id: e.id, spec: e.spec }));

export function timeText(s: ScheduleSpec): string {
  const sun = (w: string) => (s.minutes === 0 ? w[0].toUpperCase() + w.slice(1) : s.minutes < 0 ? `${-s.minutes} min before ${w}` : `${s.minutes} min after ${w}`);
  const base = s.time_base === "clock" ? clock(s.minutes) : sun(s.time_base);
  return s.randomize_minutes > 0 ? `${base} (+ up to ${s.randomize_minutes} min)` : base;
}

export function repeatText(s: ScheduleSpec): string {
  if (s.repeat === "once") return "Once";
  const unit = { daily: "day", weekly: "week", monthly: "month", yearly: "year" }[s.repeat];
  let t = s.every <= 1 ? `Every ${unit}` : `Every ${s.every} ${unit}s`;
  if (s.repeat === "weekly" && s.days.length) {
    const idx = [...new Set(s.days.map((d) => DAYS.indexOf(d)))].sort();
    const list = idx.length === 7 ? "every day" : idx.join() === "1,2,3,4,5" ? "weekdays" : idx.join() === "0,6" ? "weekends" : idx.map((i) => SHORT[i]).join(", ");
    t += ` on ${list}`;
  }
  return t;
}

const startText = (s: ScheduleSpec) => (s.start_on
  ? s.start_on.weekday ? `${s.start_on.nth} ${s.start_on.weekday[0].toUpperCase()}${s.start_on.weekday.slice(1)} of ${s.start_date.slice(0, 7)}` : `last day of ${s.start_date.slice(0, 7)}`
  : s.start_date);

/** Good enough for a preview: the next matching day at the entry's time (no monthly/yearly maths). */
function nextRun(s: ScheduleSpec): ScheduleRow["next"] {
  if (!s.enabled) return null;
  const minutes = s.time_base === "clock" ? s.minutes : toMin(s.time_base === "sunrise" ? SUN.sunrise : SUN.sunset) + s.minutes;
  const now = new Date();
  for (let d = 0; d < 400; d++) {
    const day = new Date(now.getFullYear(), now.getMonth(), now.getDate() + d, 0, minutes);
    const iso = `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, "0")}-${String(day.getDate()).padStart(2, "0")}`;
    if (day < now || iso < s.start_date) continue;
    if (s.end_date && iso > s.end_date) return null;
    if (s.repeat === "once" && iso !== s.start_date) continue;
    if (s.repeat === "weekly" && !s.days.includes(DAYS[day.getDay()])) continue;
    return { at: `${iso}T${String(day.getHours()).padStart(2, "0")}:${String(day.getMinutes()).padStart(2, "0")}`, timezone: SUN.timezone };
  }
  return null;
}

function row(e: Entry, ctx: Ctx): ScheduleRow {
  return {
    id: e.id, name: e.spec.name, enabled: e.spec.enabled, locked: e.locked, hidden: e.hidden,
    creator: e.creator ? ctx.ref(e.creator) : null, category: e.category,
    time: timeText(e.spec), repeat: repeatText(e.spec), start: startText(e.spec),
    end: e.spec.repeat === "once" ? null : e.spec.end_date, next: nextRun(e.spec), spec: e.spec,
    programming: ctx.programming(SCHEDULER, e.id),
  };
}

// ---- the other agents (Advanced Lighting, Announcements, Wake/Sleep, notifications) --------------

const LIGHTING = 92, ANNOUNCE = 91;
let lightingNext = 3, announceNext = 3, wakeNext = 2, pushNext = 3, emailNext = 2, timerNext = 3;

const SCENE_DEFAULT = (): SceneSettings => ({ toggle: null, track: false, hold_rate_up_ms: 5000, hold_rate_down_ms: 5000,
  leds: { top_active: "0000ff", top_inactive: "000000", bottom_active: "000000", bottom_inactive: "0000ff", toggle_active: "0000ff", toggle_inactive: "000000" } });
const MEMBER_DEFAULT = (): MemberOptions => ({ flash: false, ignore_ramp: false, level_tracking: 4, track_level: 100, color_tracking: 2 });
type Member = { device: number; steps: LightStep[]; options: MemberOptions };
const member = (device: number, steps: LightStep[]): Member => ({ device, steps, options: MEMBER_DEFAULT() });
const scenes: { id: number; name: string; settings: SceneSettings; members: Member[] }[] = [
  { id: 0, name: "Kitchen Cooking", settings: SCENE_DEFAULT(), members: [member(31, [{ delay_ms: 0, level: 100, rate_ms: 1000, color: { kelvin: 4000 } }])] },
  { id: 1, name: "Kitchen Evening", settings: { ...SCENE_DEFAULT(), track: true }, members: [member(31, [{ delay_ms: 0, level: 40, rate_ms: 3000, color: { kelvin: 2700 } },
    { delay_ms: 600_000, level: 20, rate_ms: 60_000, color: null }])] },
  { id: 2, name: "All Off", settings: SCENE_DEFAULT(), members: [member(31, [{ delay_ms: 0, level: 0, rate_ms: 750, color: null }])] },
];

// Macros, Media Sessions and Access; Media Scenes and Identity are missing so "Add agent" has something to add.
const MACROS = 97;
let macroNext = 3;
const macros: { id: number; name: string }[] = [{ id: 1, name: "Goodnight" }, { id: 2, name: "Movie time" }];
const mediaSessions = { upper_volume: 75, min: 10, max: 100 };
let groupNext = 2, intercomNext = 2;
const roomGroups: { id: number; name: string; rooms: number[] }[] = [{ id: 1, name: "Downstairs", rooms: [10, 11] }];
const INTERCOM_DEVICES = [
  { id: 901, name: "Kitchen Touchscreen", room: "Kitchen", door_station: false, mobile_user: false },
  { id: 905, name: "Bedroom Touchscreen", room: "Bedroom", door_station: false, mobile_user: false },
  { id: 907, name: "Front Door", room: "Front Garage", door_station: true, mobile_user: false },
];
const intercomGroups: { id: number; name: string; ring_type: RingType; members: number[] }[] = [{ id: 1, name: "Kitchen and bedroom", ring_type: "RING_ALL", members: [901, 905] }];
const intercom = { timeout: 40, mode: "disabled" as CommServerMode, options: { gateway_tls: true, gateway_srtp: true, strict_security: false, snapshot_on_doorbell: false } as Record<string, boolean> };
let mediaSceneNext = 2;
const mediaScenes: { id: number; name: string; always_active: boolean; discrete_volume: boolean; initial_volume: number; rooms: MediaSceneRoom[] }[] = [
  { id: 1, name: "Party", always_active: false, discrete_volume: true, initial_volume: 30, rooms: [] }];
const access = { code_set: true, active: true, hide_digits: true, lock_timeout: 1, modes: { settings: "Locked" } as Record<string, FeatureMode> };
let buttonMenus: { room: number | null; name: string; buttons: string[]; place: number }[] = [];
const ACCESS_FEATURES = ["control4_home", "experience_menu", "back_button", "favorites", "room_selector", "all_option", "media_sharing", "session_icon",
  "intercom", "settings", "edit_lighting_scenes", "thermostat_schedule", "thermostat_presets", "lock_screen"];
const label = (f: string) => f.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase());

/** `scene_from_room` (crates/opencomposer-core/src/scene_fill.rs `plan`): `read` is a light's
 *  level now. Returns the lights and the ops that would set them. */
export function sceneCapture(scene: number, lightIds: number[], skipOff: boolean, rateMs: number | undefined, read: (id: number) => number | null, ctx: Ctx) {
  const s = sceneOf(scene);
  const ids = lightIds.length ? [...new Set(lightIds)] : s.members.map((m) => m.device);
  if (!ids.length) throw `“${s.name}” has no lights yet: pick a room to capture.`;
  const rows = ids.map((light) => {
    const m = s.members.find((x) => x.device === light);
    const was = m ? structuredClone(m.steps) : [];
    const level = read(light);
    const steps: LightStep[] = [{ delay_ms: 0, level, rate_ms: rateMs ?? was[0]?.rate_ms ?? 1000, color: null }];
    const same = JSON.stringify(was) === JSON.stringify(steps);
    const skipped = level == null ? "It doesn't report a level" : level === 0 && skipOff && !m ? "Off, and not in the scene" : same ? "The scene has it like this already" : undefined;
    const r = ctx.ref(light);
    return { light, name: r.name, room: r.room, member: !!m, was, level, color: null, steps, ...(skipped ? { skipped } : {}) };
  });
  const ops: Op[] = rows.filter((r) => !r.skipped).map((r) => ({ op: "set_scene_light", agent: LIGHTING, scene, light: r.light, steps: r.steps }));
  return { scene: { id: s.id, name: s.name }, lights: rows, changing: ops.length, ops };
}

/** The agents `agent_catalog` lists (crates/c4-ops/src/agents.rs `AgentKind::ALL`). */
const CATALOG: [AgentKind, string, string][] = [
  ["scheduler", "Scheduler", "control4_agent_scheduler.c4i"], ["advanced_lighting", "Advanced Lighting", "control4_agent_adv_lighting.c4i"],
  ["announcements", "Announcements", "control4_agent_announcements.c4i"], ["wake_sleep", "Wake/Sleep", "control4_agent_wakeup_goodnight.c4i"],
  ["push_notification", "Push Notification", "control4_agent_notification.c4i"], ["email_notification", "Email Notification", "control4_agent_emailnotification.c4i"],
  ["screen_saver", "Screen Saver", "control4_agent_screensaver.c4i"], ["timer", "Timer", "control4_agent_timer.c4i"],
  ["macros", "Macros", "control4_agent_macros.c4i"], ["media_scenes", "Media Scenes", "control4_agent_audioscenes.c4i"],
  ["media_sessions", "Media Sessions", "control4_agent_media_sessions.c4i"], ["access", "Access", "control4_agent_access.c4i"],
  ["identity", "Identity", "control4_agent_identity.c4i"], ["communication", "Communication", "control4_agent_videointercom.c4i"],
  ["custom_buttons", "Custom Buttons", "control4_agent_custombuttons.c4w"],
];

/** The Custom Buttons agent's menus, as `custom_buttons` reads them. */
export const customButtonMenus = (agent: number, ref: (id: number) => NamedRef) => buttonMenus.map((m) => ({
  ...m, buttons: [...m.buttons], room_name: m.room == null ? null : ref(m.room).name,
  events: m.buttons.map((name, i) => ({ name, i })).filter((b) => b.name.trim()).map(({ name, i }) => {
    const id = (m.room ?? 0) * 1000 + m.place * 100 + (i + 1) * 2;
    return { id, name, slot: `button${i + 1}`, press_event: id, release_event: id + 1 };
  }),
  agent,
}));
export const agentDriver = (kind: AgentKind) => CATALOG.find(([k]) => k === kind)?.[2] ?? "";
export const exampleAgents: LibraryDriver[] = [
  ["energy_monitor.c4z", "Energy monitor"], ["lighting_reports.c4z", "Lighting reports"],
].map(([filename, name]) => ({
  filename, name, is_agent: true, has_agent_proxy: true, manufacturer: "Example", model: name, version: 1,
  control_method: "lua_gen", creator: "Example", search_types: [], proxies: [filename.slice(0, -4)],
  network_bindings: [], source: "library", path: `~/Drivers/${filename}`, size: 27_648,
}));
export const agentCatalog = (has: (driver: string) => number | null, installed: Set<string>, library: LibraryDriver[]): AgentCatalog => ({
  agents: CATALOG.map(([kind, title, driver]) => ({ kind, title, driver, id: has(driver) })),
  driver_agents: exampleAgents.filter((f) => installed.has(f.filename) || library.some((d) => d.filename === f.filename))
    .map(({ name, filename }) => ({ title: name, driver: filename, source: installed.has(filename) ? "controller" : "library", from_library: !installed.has(filename), id: has(filename) })),
});

/** What Programming lists for the Macros agent: each macro is an event; EXECUTE_MACRO runs one. */
export const macroProgramming = () => ({
  events: macros.map((m) => ({ id: m.id, name: m.name })),
  commands: [{ name: "EXECUTE_MACRO", description: "Execute macro 'id'", params: [
    { name: "id", prop_type: "INTEGER", default: null, readonly: false, items: macros.map((m) => String(m.id)), labels: macros.map((m) => m.name), minimum: null, maximum: null }] }],
});
const announcements: { id: number; spec: AnnouncementSpec }[] = [
  { id: 1, spec: { name: "Good Morning", audio: "chime.mp3", text: "Good morning!", image: null, display_seconds: 30, ok_button: true,
    rooms: [{ id: 11, volume: 30 }, { id: 13, volume: null }], screens: [], touchscreen_audio: [] } },
  { id: 2, spec: { name: "Doorbell", audio: "bell.mp3", text: "Someone is at the front door",
    image: "http://10.0.0.50/cgi/jpg/image.cgi?camera=1&username=viewer&password=••••", display_seconds: 60, ok_button: true,
    rooms: [{ id: 11, volume: null }, { id: 12, volume: 45 }], screens: [], touchscreen_audio: [] } },
];
const WAKE_DEFAULT = (): WakeSleepSpec => ({
  wake_time: "06:30", wake_days: [], sleep_minutes: 15,
  lights: { visible: true, enabled: true, light: 0, ramp_minutes: 1 },
  media: { visible: true, enabled: true, source: 0, kind: "", item: 0, tv_only: false },
  blinds: { visible: true, enabled: true, blind: 0 },
  temperature: { visible: false, enabled: true, mode: "Cool", setpoint_f: 72 },
});
const wakeRooms: { id: number; room: number; settings: WakeSleepSpec }[] = [
  { id: 1, room: 13, settings: { ...WAKE_DEFAULT(), wake_time: "07:00", wake_days: ["monday", "tuesday", "wednesday", "thursday", "friday"], sleep_minutes: 30,
    media: { visible: true, enabled: false, source: 0, kind: "watch", item: 0, tv_only: true } } },
];
const CATEGORIES = [{ id: 1, name: "Lighting" }, { id: 2, name: "Security" }, { id: 9, name: "Comfort" }];
const SEVERITIES = [{ id: 2, name: "Alarms" }, { id: 3, name: "Alerts" }, { id: 4, name: "Informational" }];
const pushes: { id: number; spec: PushTemplateSpec }[] = [
  { id: 1, spec: { name: "Garage left open", category: 2, severity: 3, subject: "The garage door is still open", message: "", timestamp: true, attachments: [] } },
  { id: 2, spec: { name: "Too warm", category: 9, severity: 4, subject: "The bedroom is above 78°", message: "", timestamp: true, attachments: [] } },
];
const emails: { id: number; spec: EmailTemplateSpec }[] = [
  { id: 1, spec: { name: "Daily summary", to: "owner@example.com", subject: "House summary", body: "All quiet.", timestamp: true } },
];

const timers: { id: number; state: "stopped" | "running" | "paused"; spec: TimerSpec }[] = [
  { id: 1, state: "running", spec: { name: "Fan off", interval_ms: 2_700_000, repeating: false } },
  { id: 2, state: "stopped", spec: { name: "Volume ramp", interval_ms: 3000, repeating: true } },
];
const TIMER_EVENTS = ["Expires", "Started", "Stopped", "Reset", "Paused", "Resumed"];
const intervalText = (n: number) => [[Math.floor(n / 3_600_000), "h"], [Math.floor(n / 60_000) % 60, "min"], [Math.floor(n / 1000) % 60, "s"]]
  .filter(([v]) => v).map(([v, u]) => `${v} ${u}`).join(" ");

/** What Programming lists for the Timer agent (crates/c4-ops/src/agents.rs `events`, `commands`). */
export const timerProgramming = () => ({
  events: timers.flatMap((t) => TIMER_EVENTS.map((e, i) => ({ id: (i + 1) * 100_000 + t.id, name: `When Timer '${t.spec.name}' ${i ? `has been ${e.toLowerCase()}` : "expires"}` }))),
  commands: ["Start", "Stop", "Restart", "Reset", "Pause", "Resume"].map((v) => ({ name: `${v}Timer`, description: `${v} Timer 'id'`, params: [
    { name: "id", prop_type: "INTEGER", default: null, readonly: false, items: timers.map((t) => String(t.id)), labels: timers.map((t) => t.spec.name), minimum: null, maximum: null }] })),
});

/** The Timer agent's Start, Stop… buttons; false for anything else. */
export function timerCommand(driver: string | null, cmd: string, id: string): boolean {
  const t = driver?.includes("agent_timer") ? timers.find((x) => x.id === Number(id)) : undefined;
  if (!t) return false;
  if (cmd === "StartTimer" || cmd === "RestartTimer" || (cmd === "ResumeTimer" && t.state === "paused")) t.state = "running";
  else if (cmd === "StopTimer") t.state = "stopped";
  else if (cmd === "PauseTimer" && t.state === "running") t.state = "paused";
  return true;
}

const stepText = (st: LightStep) => {
  const parts = [st.level == null ? null : st.level === 0 ? "off" : `${st.level}%`,
    st.color == null ? null : "kelvin" in st.color ? `${st.color.kelvin} K` : `hue ${st.color.hue}°, saturation ${st.color.saturation}%`].filter(Boolean);
  const ms = (n: number) => (n >= 1000 ? `${+(n / 1000).toFixed(1)} s` : `${n} ms`);
  return `${st.delay_ms ? `after ${ms(st.delay_ms)}: ` : ""}${parts.join(", ")} over ${ms(st.rate_ms)}`;
};

const lights = (ctx: Ctx) => [31].map((id) => ctx.ref(id));

export function agentView(id: number, driver: string | null, name: string, ctx: Ctx): AgentView {
  const agent = { id, name };
  const d = driver ?? "";
  if (d.includes("scheduler")) {
    return { id, view: "scheduler", title: "Scheduler", agent, data: { sun: SUN, entries: entries.map((e) => row(e, ctx)) } };
  }
  if (d.includes("adv_lighting")) {
    return { id, view: "advanced_lighting", title: "Advanced Lighting", agent, data: {
      lights: lights(ctx),
      scenes: scenes.map((s) => ({ id: s.id, name: s.name, active: s.id === 2, ramp_capable: true,
        toggle: s.settings.toggle == null ? null : { id: s.settings.toggle, name: sceneOf(s.settings.toggle).name },
        programmed: [0, 1, 4].reduce((n, e) => n + ctx.programming(LIGHTING, s.id * 5 + e).length, 0), settings: structuredClone(s.settings),
        members: s.members.map((m) => ({ device: ctx.ref(m.device), steps: m.steps.map((st) => ({ ...st, text: stepText(st) })), options: { ...m.options } })) })),
    } };
  }
  if (d.includes("announcements")) {
    return { id, view: "announcements", title: "Announcements", agent, data: {
      announcements: announcements.map(({ id: aid, spec }) => ({
        id: aid, name: spec.name, audio: spec.audio, text: spec.text || null, image: spec.image, display_seconds: spec.display_seconds, ok_button: spec.ok_button,
        rooms: spec.rooms.map((r) => ({ room: ctx.ref(r.id), volume: r.volume })), screens: spec.screens.map((s) => ({ device: ctx.ref(s), onscreen: true })),
        touchscreen_audio: spec.touchscreen_audio.map((t) => ({ device: ctx.ref(t.id), volume: t.volume })),
        programmed: ctx.programming(ANNOUNCE, aid).length, spec: structuredClone(spec) })),
      rooms: [10, 11, 12, 13].map((r) => ctx.ref(r)), screens: [ctx.ref(44)], touchscreens: [],
      sounds: ["bell.mp3", "chime.mp3"], display_seconds: [5, 10, 15, 20, 25, 30, 60, 300, 600],
    } };
  }
  if (d.includes("wakeup_goodnight")) {
    return { id, view: "wake_sleep", title: "Wake/Sleep", agent, data: {
      rooms: wakeRooms.map((w) => ({ id: w.id, room: ctx.ref(w.room), settings: structuredClone(w.settings),
        light: w.settings.lights.light ? ctx.ref(w.settings.lights.light) : { id: 0, name: "All lights in the room", room: null },
        blind: w.settings.blinds.blind ? ctx.ref(w.settings.blinds.blind) : { id: 0, name: "All blinds in the room", room: null },
        source: w.settings.media.source ? ctx.ref(w.settings.media.source).name : w.settings.media.kind === "watch" ? "TV" : null, item: null,
        sources: [{ id: 53, name: "Bedroom TV", kind: "watch" }], items: [], temperature_modes: ["Heat", "Cool", "Auto"] })),
      available_rooms: [10, 11, 12, 13].filter((r) => !wakeRooms.some((w) => w.room === r)).map((r) => ctx.ref(r)),
      hospitality: false, lights: lights(ctx), blinds: [],
    } };
  }
  if (d.includes("emailnotification")) {
    return { id, view: "email_notification", title: "Email Notification", agent, data: {
      templates: emails.map((t) => ({ id: t.id, name: t.spec.name, subject: t.spec.subject, message: t.spec.body, to: t.spec.to, spec: { ...t.spec } })),
    } };
  }
  if (d.includes("agent_timer")) {
    return { id, view: "timer", title: "Timer", agent, data: { timers: timers.map((t) => ({ id: t.id, name: t.spec.name, interval: intervalText(t.spec.interval_ms), state: t.state,
      events: TIMER_EVENTS.map((e, i) => ({ event: (i + 1) * 100_000 + t.id, name: e, programming: ctx.programming(id, (i + 1) * 100_000 + t.id) })), spec: { ...t.spec } })) } };
  }
  if (d.includes("agent_notification")) {
    const named = (l: { id: number; name: string }[], v: number) => l.find((x) => x.id === v)?.name ?? null;
    return { id, view: "push_notification", title: "Push Notification", agent, data: {
      templates: pushes.map((t) => ({ id: t.id, name: t.spec.name, subject: t.spec.subject, message: t.spec.message, timestamp: t.spec.timestamp,
        category: named(CATEGORIES, t.spec.category), severity: named(SEVERITIES, t.spec.severity),
        attachments: t.spec.attachments.map((a) => ctx.ref(a.owner)), spec: structuredClone(t.spec) })),
      categories: CATEGORIES, severities: SEVERITIES, attachment_providers: [],
    } };
  }
  if (d.includes("agent_macros")) {
    return { id, view: "macros", title: "Macros", agent, data: { macros: macros.map((m) => ({ ...m, steps: ctx.programming(id, m.id) })) } };
  }
  if (d.includes("media_sessions")) {
    return { id, view: "media_sessions", title: "Media Sessions", agent, data: { ...mediaSessions,
      groups: roomGroups.map((g) => ({ id: g.id, name: g.name, rooms: g.rooms.map((r) => ctx.ref(r)) })),
      rooms: [10, 11, 12, 13].map((r) => ({ ...ctx.ref(r), eligible: r !== 13, audio: r !== 13 ? true : null, video: r !== 13 ? true : null })), eligible_known: true } };
  }
  if (d.includes("videointercom")) {
    const dev = (d: (typeof INTERCOM_DEVICES)[number]) => ({ ...d, user: "" });
    return { id, view: "communication", title: "Communication", agent, data: {
      endpoints: INTERCOM_DEVICES.map((d) => ({ id: d.id, name: d.name, door_station: d.door_station, has_camera: true, has_dnd: !d.door_station, dnd: "off",
        has_monitor_mode: !d.door_station, monitor_mode: "off", auto_answer: "off", exclude_from_nav: false, state: 0 })),
      groups: intercomGroups.map((g) => ({ id: g.id, name: g.name, ring_type: g.ring_type, members: g.members.map((m) => dev(INTERCOM_DEVICES.find((d) => d.id === m)!)) })),
      devices: INTERCOM_DEVICES.map((d) => ({ ...dev(d), can_join: !d.door_station, item: null })),
      exdevices: [], timeout: intercom.timeout, timeout_range: [10, 120],
      comm_server: { mode: intercom.mode, mode_text: intercom.mode, address: "", controllers: [], events: [], can_be_server: false },
      proxy_server: { device_name: "NA", device: 0, proxy: 0, proxy_type: 1 }, gateway_status: "OFFLINE", sip_proxy_ip: "192.168.1.107",
      options: { ...intercom.options },
    } };
  }
  if (d.includes("audioscenes")) {
    return { id, view: "media_scenes", title: "Media Scenes", agent, data: {
      scenes: mediaScenes.map((m) => ({ ...m, room_count: m.rooms.length, rooms: m.rooms.map((r) => ({ settings: { ...r }, room: ctx.ref(r.room) })) })),
      all_rooms: [10, 11, 12, 13].map((r) => ctx.ref(r)) } };
  }
  if (d.includes("agent_access")) {
    return { id, view: "access", title: "Access", agent, data: { code_set: access.code_set, active: access.active, hide_digits: access.hide_digits, lock_timeout: access.lock_timeout,
      features: ACCESS_FEATURES.map((f) => { const mode = access.modes[f] ?? "Unlocked"; return { feature: f, label: label(f), mode, locked: mode !== "Unlocked", hideable: !["control4_home", "experience_menu", "back_button"].includes(f) }; }) } };
  }
  if (d.includes("agent_identity")) {
    return { id, view: "identity", title: "Identity", agent, data: {
      users: [{ username: "primaryuser", display_name: "Main user", kind: 1 }], stored: null,
      screens: [{ id: 901, name: "Kitchen Touchscreen", room: "Kitchen", default_user: null, touchscreen: true }], primary_user: "primaryuser",
      return_home: [0, 60, 120, 180, 300, 600, 900, 1200, 1500, 1800], screensaver_start: [15, 30, 45, 60, 120, 180, 300, 600, 900, 1200, 1500, 1800, 2700, 3600],
      screensaver_modes: ["none", "blank", "dateandtime", "media", "photos", "custom"] } };
  }
  return { id, view: null };
}

type OtherAgentOp = Extract<Op, { op:
  | "add_lighting_scene" | "rename_lighting_scene" | "remove_lighting_scene" | "set_scene_light" | "remove_scene_light"
  | "add_announcement" | "modify_announcement" | "remove_announcement"
  | "add_wake_sleep_room" | "modify_wake_sleep_room" | "remove_wake_sleep_room"
  | "add_push_notification" | "modify_push_notification" | "remove_push_notification"
  | "add_email_template" | "modify_email_template" | "remove_email_template"
  | "add_timer" | "modify_timer" | "remove_timer"
  | "set_scene_settings" | "set_scene_member_options" | "add_macro" | "remove_macro" | "set_media_session_volume"
  | "add_room_group" | "modify_room_group" | "remove_room_group" | "add_intercom_group" | "remove_intercom_group"
  | "rename_intercom_group" | "set_intercom_group_members" | "set_intercom_ring_type" | "set_intercom_timeout" | "intercom_setting" | "add_media_scene" | "modify_media_scene" | "remove_media_scene" | "set_media_scene_options" | "set_access" | "identity_user" | "add_button_menu" | "modify_button_menu" | "remove_button_menu" }>;

const OTHER = new Set<string>(["add_lighting_scene", "rename_lighting_scene", "remove_lighting_scene", "set_scene_light", "remove_scene_light",
  "add_announcement", "modify_announcement", "remove_announcement", "add_wake_sleep_room", "modify_wake_sleep_room", "remove_wake_sleep_room",
  "add_push_notification", "modify_push_notification", "remove_push_notification", "add_email_template", "modify_email_template", "remove_email_template",
  "add_timer", "modify_timer", "remove_timer", "set_scene_settings", "set_scene_member_options", "add_macro", "remove_macro", "set_media_session_volume",
  "add_room_group", "modify_room_group", "remove_room_group", "add_intercom_group", "remove_intercom_group",
  "rename_intercom_group", "set_intercom_group_members", "set_intercom_ring_type", "set_intercom_timeout", "intercom_setting", "add_media_scene", "modify_media_scene", "remove_media_scene", "set_media_scene_options", "set_access", "identity_user", "add_button_menu", "modify_button_menu", "remove_button_menu"]);
export const isOtherAgentOp = (op: Op): op is OtherAgentOp => OTHER.has(op.op);

const sceneOf = (id: number) => {
  const s = scenes.find((x) => x.id === id);
  if (!s) throw `Advanced Lighting has no scene #${id}`;
  return s;
};
const byId = <T extends { id: number }>(list: T[], id: number, what: string) => {
  const x = list.find((y) => y.id === id);
  if (!x) throw `there is no ${what} #${id}`;
  return x;
};
const uniqueName = (names: string[], name: string, what: string) => {
  if (!name.trim()) throw "a name can't be empty";
  if (names.some((n) => n.trim().toLowerCase() === name.trim().toLowerCase())) throw `there is already ${what} named “${name.trim()}”`;
};

export function describeAgentOp(op: OtherAgentOp, ctx: Ctx): string {
  const n = (id: number) => `“${ctx.ref(id).name}”`;
  switch (op.op) {
    case "add_lighting_scene": return `Add Advanced Lighting scene “${op.name}”`;
    case "rename_lighting_scene": return `Rename lighting scene “${sceneOf(op.scene).name}” to “${op.name}”`;
    case "remove_lighting_scene": return `Remove lighting scene “${sceneOf(op.scene).name}”`;
    case "set_scene_light": return `Set ${n(op.light)} in lighting scene “${sceneOf(op.scene).name}”: ${op.steps.map(stepText).join(" → ")}`;
    case "remove_scene_light": return `Remove ${n(op.light)} from lighting scene “${sceneOf(op.scene).name}”`;
    case "add_announcement": return `Add announcement “${op.announcement.name}”`;
    case "modify_announcement": return `Change announcement “${byId(announcements, op.id, "announcement").spec.name}”`;
    case "remove_announcement": return `Remove announcement “${byId(announcements, op.id, "announcement").spec.name}”`;
    case "add_wake_sleep_room": return `Set up Wake/Sleep in ${n(op.room)}`;
    case "modify_wake_sleep_room": return `Change the Wake/Sleep defaults of ${n(byId(wakeRooms, op.id, "Wake/Sleep room").room)}`;
    case "remove_wake_sleep_room": return `Remove Wake/Sleep from ${n(byId(wakeRooms, op.id, "Wake/Sleep room").room)}`;
    case "add_push_notification": return `Add push notification “${op.template.name}”`;
    case "modify_push_notification": return `Change push notification “${byId(pushes, op.id, "push notification").spec.name}”`;
    case "remove_push_notification": return `Remove push notification “${byId(pushes, op.id, "push notification").spec.name}”`;
    case "add_email_template": return `Add email notification “${op.template.name}”`;
    case "modify_email_template": return `Change email notification “${byId(emails, op.id, "email notification").spec.name}”`;
    case "remove_email_template": return `Remove email notification “${byId(emails, op.id, "email notification").spec.name}”`;
    case "add_timer": return `Add timer “${op.timer.name}” (${intervalText(op.timer.interval_ms)})`;
    case "modify_timer": return `Change timer “${byId(timers, op.id, "timer").spec.name}” (${intervalText(op.timer.interval_ms)})`;
    case "remove_timer": return `Remove timer “${byId(timers, op.id, "timer").spec.name}”`;
    case "set_scene_settings": return `Set lighting scene “${sceneOf(op.scene).name}”: tracking ${op.settings.track ? "on" : "off"}, keypad LEDs and hold rates`;
    case "set_scene_member_options": return `Set ${n(op.light)} in lighting scene “${sceneOf(op.scene).name}”: level tracking ${op.options.level_tracking}, colour tracking ${op.options.color_tracking}`;
    case "add_macro": return `Add macro “${op.name.trim()}”`;
    case "remove_macro": return `Remove macro “${byId(macros, op.id, "macro").name}” and its steps`;
    case "set_media_session_volume": return `Set the Media Sessions upper volume threshold to ${op.upper_volume}%`;
    case "add_room_group": return `Add room group “${op.name.trim()}”: ${op.rooms.map(n).join(", ")}`;
    case "modify_room_group": return `Change room group “${byId(roomGroups, op.id, "room group").name}” to “${op.name.trim()}”: ${op.rooms.map(n).join(", ")}`;
    case "remove_room_group": return `Remove room group “${byId(roomGroups, op.id, "room group").name}”`;
    case "add_intercom_group": return `Add intercom group “${op.name.trim()}”`;
    case "remove_intercom_group": return `Remove intercom group “${byId(intercomGroups, op.id, "intercom group").name}”`;
    case "rename_intercom_group": return `Rename intercom group “${byId(intercomGroups, op.id, "intercom group").name}” to “${op.name.trim()}”`;
    case "set_intercom_group_members": return `Set the devices of intercom group “${op.group}”: ${op.devices.map((d) => INTERCOM_DEVICES.find((x) => x.id === d)?.name ?? `#${d}`).join(", ") || "none"}`;
    case "set_intercom_ring_type": return `Ring intercom group “${op.group}” ${op.ring_type === "HUNT" ? "one device after another" : "on every device at once"}`;
    case "set_intercom_timeout": return `Ring intercom calls for ${op.seconds} s before they stop`;
    case "intercom_setting": return `Change the Communication agent's ${op.change.setting.replace(/_/g, " ")} (untested)`;
    case "add_media_scene": return `Add media scene “${op.name.trim()}”`;
    case "modify_media_scene": return `Set media scene “${op.scene.name.trim()}”: ${op.scene.rooms.map((r) => n(r.room)).join(", ") || "no rooms"}`;
    case "remove_media_scene": return `Remove media scene “${byId(mediaScenes, op.id, "media scene").name}”`;
    case "set_media_scene_options": return `Set media scene “${byId(mediaScenes, op.id, "media scene").name}” options`;
    case "set_access": return `Change the access ${op.change.setting.replace(/_/g, " ")}${op.change.setting === "feature" ? ` of ${label(op.change.feature)} to ${op.change.mode}` : ""}`;
    case "identity_user": return `${op.change.action.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase())} for “${op.change.username}” (untested)`;
    case "add_button_menu": return `Add Custom Buttons menu “${op.menu.name.trim()}”`;
    case "modify_button_menu": return `Change Custom Buttons menu “${op.name.trim()}”`;
    case "remove_button_menu": return `Remove Custom Buttons menu “${op.name.trim()}”`;
  }
}

/** The preview's diff for an agent op: whole records added/removed, a "settings" field changed. */
export function predictAgentOp(op: OtherAgentOp, ctx: Ctx): Change[] {
  const owner = ctx.itemRef(op.agent);
  const added = (what: string, id: number, name: string): Change => ({ kind: "agent_record_added", owner, what, id, name, details: [] });
  const removed = (what: string, id: number, name: string): Change => ({ kind: "agent_record_removed", owner, what, id, name, details: [], cascade: false });
  const changed = (what: string, id: number, name: string, field: string, from: string, to: string): Change =>
    ({ kind: "agent_record_changed", owner, what, id, name, field, from, to });
  switch (op.op) {
    case "add_lighting_scene":
      uniqueName(scenes.map((s) => s.name), op.name, "a lighting scene");
      return [added("lighting scene", lightingNext, op.name)];
    case "rename_lighting_scene": { const s = sceneOf(op.scene); return [changed("lighting scene", s.id, op.name, "name", s.name, op.name)]; }
    case "remove_lighting_scene": { const s = sceneOf(op.scene); return [removed("lighting scene", s.id, s.name)]; }
    case "set_scene_light": {
      const s = sceneOf(op.scene);
      const was = s.members.find((m) => m.device === op.light);
      return [changed("lighting scene", s.id, s.name, ctx.ref(op.light).name, was ? was.steps.map(stepText).join(" → ") : "none", op.steps.map(stepText).join(" → "))];
    }
    case "remove_scene_light": {
      const s = sceneOf(op.scene);
      const was = s.members.find((m) => m.device === op.light);
      if (!was) throw `#${op.light} isn't in scene “${s.name}”`;
      return [changed("lighting scene", s.id, s.name, ctx.ref(op.light).name, was.steps.map(stepText).join(" → "), "none")];
    }
    case "add_announcement":
      uniqueName(announcements.map((a) => a.spec.name), op.announcement.name, "an announcement");
      return [added("announcement", announceNext, op.announcement.name)];
    case "modify_announcement": {
      const a = byId(announcements, op.id, "announcement");
      return [changed("announcement", a.id, op.announcement.name, "settings", a.spec.text, op.announcement.text)];
    }
    case "remove_announcement": { const a = byId(announcements, op.id, "announcement"); return [removed("announcement", a.id, a.spec.name)]; }
    case "add_wake_sleep_room":
      if (wakeRooms.some((w) => w.room === op.room)) throw "that room already has Wake/Sleep";
      return [added("Wake/Sleep room", wakeNext, ctx.ref(op.room).name)];
    case "modify_wake_sleep_room": {
      const w = byId(wakeRooms, op.id, "Wake/Sleep room");
      return [changed("Wake/Sleep room", w.id, ctx.ref(w.room).name, "wake-up", w.settings.wake_time, op.settings.wake_time)];
    }
    case "remove_wake_sleep_room": { const w = byId(wakeRooms, op.id, "Wake/Sleep room"); return [removed("Wake/Sleep room", w.id, ctx.ref(w.room).name)]; }
    case "add_push_notification":
      uniqueName(pushes.map((t) => t.spec.name), op.template.name, "a push notification");
      return [added("push notification", pushNext, op.template.name)];
    case "modify_push_notification": {
      const t = byId(pushes, op.id, "push notification");
      return [changed("push notification", t.id, op.template.name, "title", t.spec.subject, op.template.subject)];
    }
    case "remove_push_notification": { const t = byId(pushes, op.id, "push notification"); return [removed("push notification", t.id, t.spec.name)]; }
    case "add_email_template":
      uniqueName(emails.map((t) => t.spec.name), op.template.name, "an email notification");
      return [added("email notification", emailNext, op.template.name)];
    case "modify_email_template": {
      const t = byId(emails, op.id, "email notification");
      return [changed("email notification", t.id, op.template.name, "subject", t.spec.subject, op.template.subject)];
    }
    case "remove_email_template": { const t = byId(emails, op.id, "email notification"); return [removed("email notification", t.id, t.spec.name)]; }
    case "add_timer":
      uniqueName(timers.map((t) => t.spec.name), op.timer.name, "a timer");
      return [added("timer", timerNext, op.timer.name)];
    case "modify_timer": {
      const t = byId(timers, op.id, "timer");
      return [changed("timer", t.id, op.timer.name, "interval", intervalText(t.spec.interval_ms), intervalText(op.timer.interval_ms))];
    }
    case "remove_timer": { const t = byId(timers, op.id, "timer"); return [removed("timer", t.id, t.spec.name)]; }
    case "set_scene_settings": {
      const s = sceneOf(op.scene);
      return [changed("lighting scene", s.id, s.name, "scene tracking", s.settings.track ? "on" : "off", op.settings.track ? "on" : "off")];
    }
    case "set_scene_member_options": {
      const s = sceneOf(op.scene);
      const m = s.members.find((x) => x.device === op.light);
      if (!m) throw `#${op.light} isn't in scene “${s.name}”`;
      const t = (o: MemberOptions) => `level tracking ${o.level_tracking} at ${o.track_level}%, colour tracking ${o.color_tracking}${o.flash ? ", flash" : ""}${o.ignore_ramp ? ", ignore ramp" : ""}`;
      return [changed("lighting scene", s.id, s.name, `${ctx.ref(op.light).name} options`, t(m.options), t(op.options))];
    }
    case "add_macro":
      uniqueName(macros.map((m) => m.name), op.name, "a macro");
      return [added("macro", macroNext, op.name.trim())];
    case "remove_macro": { const m = byId(macros, op.id, "macro"); return [removed("macro", m.id, m.name)]; }
    case "set_media_session_volume":
      if (op.upper_volume < mediaSessions.min || op.upper_volume > mediaSessions.max) throw `the upper volume threshold is ${mediaSessions.min}–${mediaSessions.max}%`;
      return [changed("media sessions", 0, "media sessions", "upper volume threshold", `${mediaSessions.upper_volume}%`, `${op.upper_volume}%`)];
    case "add_room_group":
      uniqueName(roomGroups.map((g) => g.name), op.name, "a room group");
      return [added("room group", groupNext, op.name.trim())];
    case "modify_room_group": {
      const g = byId(roomGroups, op.id, "room group");
      const names = (ids: number[]) => ids.map((r) => ctx.ref(r).name).join(", ");
      return [changed("room group", g.id, op.name.trim(), "rooms", names(g.rooms), names(op.rooms))];
    }
    case "remove_room_group": { const g = byId(roomGroups, op.id, "room group"); return [removed("room group", g.id, g.name)]; }
    case "add_intercom_group":
      uniqueName(intercomGroups.map((g) => g.name), op.name, "an intercom group");
      return [added("intercom group", intercomNext, op.name.trim())];
    case "remove_intercom_group": { const g = byId(intercomGroups, op.id, "intercom group"); return [removed("intercom group", g.id, g.name)]; }
    case "rename_intercom_group": {
      const g = byId(intercomGroups, op.id, "intercom group");
      uniqueName(intercomGroups.filter((x) => x.id !== g.id).map((x) => x.name), op.name, "an intercom group");
      return [changed("intercom group", g.id, op.name.trim(), "name", g.name, op.name.trim())];
    }
    case "set_intercom_group_members": case "set_intercom_ring_type": {
      const g = intercomGroups.find((x) => x.name.toLowerCase() === op.group.trim().toLowerCase());
      if (!g) throw `there is no intercom group named “${op.group}”`;
      return op.op === "set_intercom_ring_type" ? [changed("intercom group", g.id, g.name, "ring type", g.ring_type, op.ring_type)]
        : [changed("intercom group", g.id, g.name, "devices", String(g.members.length), String(op.devices.length))];
    }
    case "set_intercom_timeout":
      if (op.seconds < 10 || op.seconds > 120) throw "the answer timeout is 10 to 120 s";
      return [changed("communication", 0, "Communication", "timeout", `${intercom.timeout} s`, `${op.seconds} s`)];
    case "intercom_setting": return [changed("communication", 0, "Communication", op.change.setting.replace(/_/g, " "), "", "changed")];
    case "add_media_scene": uniqueName(mediaScenes.map((m) => m.name), op.name, "a media scene"); return [added("media scene", mediaSceneNext, op.name.trim())];
    case "modify_media_scene": { const m = byId(mediaScenes, op.id, "media scene"); return [changed("media scene", m.id, op.scene.name.trim(), "rooms", String(m.rooms.length), String(op.scene.rooms.length))]; }
    case "remove_media_scene": { const m = byId(mediaScenes, op.id, "media scene"); return [removed("media scene", m.id, m.name)]; }
    case "set_media_scene_options": { const m = byId(mediaScenes, op.id, "media scene"); return [changed("media scene", m.id, m.name, "volume", `${m.initial_volume}%`, `${op.options.initial_volume}%`)]; }
    case "set_access": return [changed("access", 0, "Access", op.change.setting.replace(/_/g, " "), "", op.change.setting === "code" ? "(hidden)" : "changed")];
    case "identity_user": return [changed("identity", 0, op.change.username, op.change.action.replace(/_/g, " "), "", "done")];
    case "add_button_menu":
      if (buttonMenus.some((m) => m.room === op.menu.room && m.name.toLowerCase() === op.menu.name.trim().toLowerCase())) throw `there is already a Custom Buttons menu “${op.menu.name.trim()}” there`;
      return [added("custom buttons menu", 0, op.menu.name.trim())];
    case "modify_button_menu": case "remove_button_menu": {
      const m = buttonMenus.find((x) => x.room === op.room && x.name.toLowerCase() === op.name.trim().toLowerCase());
      if (!m) throw `there is no Custom Buttons menu “${op.name}” there`;
      return op.op === "remove_button_menu" ? [removed("custom buttons menu", m.place, m.name)] : [changed("custom buttons menu", m.place, op.menu.name.trim(), "buttons", m.buttons.join(", "), op.menu.buttons.join(", "))];
    }
  }
}

export function applyAgentOp(op: OtherAgentOp, ctx: Ctx): void {
  const drop = <T extends { id: number }>(list: T[], id: number) => list.splice(list.findIndex((x) => x.id === id), 1);
  switch (op.op) {
    case "add_lighting_scene": scenes.push({ id: lightingNext++, name: op.name.trim(), settings: SCENE_DEFAULT(), members: [] }); return;
    case "rename_lighting_scene": sceneOf(op.scene).name = op.name.trim(); return;
    case "remove_lighting_scene": drop(scenes, op.scene); [0, 1, 4].forEach((e) => ctx.dropProgramming(LIGHTING, op.scene * 5 + e)); return;
    case "set_scene_light": {
      const s = sceneOf(op.scene);
      const m = s.members.find((x) => x.device === op.light);
      if (m) m.steps = op.steps;
      else s.members.push(member(op.light, op.steps));
      return;
    }
    case "remove_scene_light": { const s = sceneOf(op.scene); s.members = s.members.filter((m) => m.device !== op.light); return; }
    case "add_announcement": announcements.push({ id: announceNext++, spec: op.announcement }); return;
    case "modify_announcement": byId(announcements, op.id, "announcement").spec = op.announcement; return;
    case "remove_announcement": drop(announcements, op.id); ctx.dropProgramming(ANNOUNCE, op.id); return;
    case "add_wake_sleep_room": wakeRooms.push({ id: wakeNext++, room: op.room, settings: WAKE_DEFAULT() }); return;
    case "modify_wake_sleep_room": byId(wakeRooms, op.id, "Wake/Sleep room").settings = op.settings; return;
    case "remove_wake_sleep_room": drop(wakeRooms, op.id); return;
    case "add_push_notification": pushes.push({ id: pushNext++, spec: op.template }); return;
    case "modify_push_notification": byId(pushes, op.id, "push notification").spec = op.template; return;
    case "remove_push_notification": drop(pushes, op.id); return;
    case "add_email_template": emails.push({ id: emailNext++, spec: op.template }); return;
    case "modify_email_template": byId(emails, op.id, "email notification").spec = op.template; return;
    case "remove_email_template": drop(emails, op.id); return;
    case "add_timer": timers.push({ id: timerNext++, state: "stopped", spec: op.timer }); return;
    case "modify_timer": byId(timers, op.id, "timer").spec = op.timer; return;
    case "remove_timer": drop(timers, op.id); return;
    case "set_scene_settings": sceneOf(op.scene).settings = structuredClone(op.settings); return;
    case "set_scene_member_options": {
      const m = sceneOf(op.scene).members.find((x) => x.device === op.light);
      if (m) m.options = { ...op.options };
      return;
    }
    case "add_macro": macros.push({ id: macroNext++, name: op.name.trim() }); return;
    case "remove_macro": drop(macros, op.id); ctx.dropProgramming(MACROS, op.id); return;
    case "set_media_session_volume": mediaSessions.upper_volume = op.upper_volume; return;
    case "add_room_group": roomGroups.push({ id: groupNext++, name: op.name.trim(), rooms: [...op.rooms] }); return;
    case "modify_room_group": Object.assign(byId(roomGroups, op.id, "room group"), { name: op.name.trim(), rooms: [...op.rooms] }); return;
    case "remove_room_group": drop(roomGroups, op.id); return;
    case "add_intercom_group": intercomGroups.push({ id: intercomNext++, name: op.name.trim(), ring_type: "RING_ALL", members: [] }); return;
    case "remove_intercom_group": drop(intercomGroups, op.id); return;
    case "rename_intercom_group": byId(intercomGroups, op.id, "intercom group").name = op.name.trim(); return;
    case "set_intercom_group_members": case "set_intercom_ring_type": {
      const g = intercomGroups.find((x) => x.name.toLowerCase() === op.group.trim().toLowerCase());
      if (g && op.op === "set_intercom_group_members") g.members = [...op.devices];
      if (g && op.op === "set_intercom_ring_type") g.ring_type = op.ring_type;
      return;
    }
    case "set_intercom_timeout": intercom.timeout = op.seconds; return;
    case "intercom_setting":
      if (op.change.setting === "comm_server_mode") intercom.mode = op.change.mode;
      if (op.change.setting === "option") intercom.options[op.change.option] = op.change.on;
      return;
    case "add_media_scene": mediaScenes.push({ id: mediaSceneNext++, name: op.name.trim(), always_active: false, discrete_volume: false, initial_volume: 0, rooms: [] }); return;
    case "modify_media_scene": Object.assign(byId(mediaScenes, op.id, "media scene"), { name: op.scene.name.trim(), rooms: op.scene.rooms.map((r) => ({ ...r })) }); return;
    case "remove_media_scene": drop(mediaScenes, op.id); return;
    case "set_media_scene_options": Object.assign(byId(mediaScenes, op.id, "media scene"), op.options); return;
    case "set_access": {
      const c = op.change;
      if (c.setting === "active") access.active = c.on;
      else if (c.setting === "hide_digits") access.hide_digits = c.on;
      else if (c.setting === "code") access.code_set = true;
      else if (c.setting === "lock_timeout") access.lock_timeout = c.value;
      else access.modes[c.feature] = c.mode;
      return;
    }
    case "identity_user": return;
    case "add_button_menu": {
      const used = buttonMenus.filter((m) => m.room == null || m.room === op.menu.room || op.menu.room == null).map((m) => m.place);
      buttonMenus.push({ ...op.menu, name: op.menu.name.trim(), buttons: [...op.menu.buttons], place: [1, 2, 3, 4].find((p) => !used.includes(p)) ?? 4 });
      return;
    }
    case "modify_button_menu": {
      const m = buttonMenus.find((x) => x.room === op.room && x.name.toLowerCase() === op.name.trim().toLowerCase());
      if (m) Object.assign(m, { name: op.menu.name.trim(), buttons: [...op.menu.buttons] });
      return;
    }
    case "remove_button_menu": buttonMenus = buttonMenus.filter((x) => !(x.room === op.room && x.name.toLowerCase() === op.name.trim().toLowerCase())); return;
  }
}

const find = (id: number) => {
  const e = entries.find((x) => x.id === id);
  if (!e) throw `the Scheduler has no event #${id}`;
  return e;
};

function check(s: ScheduleSpec, own?: number) {
  if (!s.name.trim()) throw "a scheduled event needs a name";
  if (s.time_base === "clock" && (s.minutes < 0 || s.minutes > 1439)) throw "a clock time is minutes after midnight, 0–1439";
  if (s.time_base !== "clock" && Math.abs(s.minutes) > 360) throw "the offset from sunrise/sunset must be between −360 and 360 minutes";
  if (s.repeat === "weekly" && !s.days.length) throw "an event repeating weekly needs at least one day";
  if (s.repeat !== "once" && s.end_date && s.end_date < s.start_date) throw "the end date can't be before the start date";
  if (entries.some((e) => e.id !== own && e.spec.name.trim().toLowerCase() === s.name.trim().toLowerCase())) throw `the Scheduler already has an event named “${s.name.trim()}”`;
}

type ScheduleOp = Extract<Op, { op: "add_schedule_entry" | "modify_schedule_entry" | "remove_schedule_entry" }>;
export const isScheduleOp = (op: Op): op is ScheduleOp => op.op.endsWith("_schedule_entry");

export function describeSchedule(op: ScheduleOp, agentName: string): string {
  switch (op.op) {
    case "add_schedule_entry": return `Add scheduled event “${op.entry.name}” to “${agentName}”: ${repeatText(op.entry)} at ${timeText(op.entry)}`;
    case "modify_schedule_entry": return `Change scheduled event “${entries.find((e) => e.id === op.id)?.spec.name ?? op.entry.name}” in “${agentName}”`;
    case "remove_schedule_entry": return `Remove scheduled event “${entries.find((e) => e.id === op.id)?.spec.name ?? `#${op.id}`}” from “${agentName}”`;
  }
}

const when = (s: ScheduleSpec) => `${repeatText(s)} at ${timeText(s)}, from ${startText(s)}${s.end_date && s.repeat !== "once" ? ` until ${s.end_date}` : ""}${s.enabled ? "" : " (disabled)"}`;

export function predictSchedule(op: ScheduleOp, ctx: Ctx): Change[] {
  const owner = ctx.itemRef(op.agent);
  switch (op.op) {
    case "add_schedule_entry":
      check(op.entry);
      return [{ kind: "schedule_added", owner, id: nextId, name: op.entry.name, when: when(op.entry) }];
    case "modify_schedule_entry": {
      const e = find(op.id);
      check(op.entry, op.id);
      const fields: [string, string, string][] = [
        ["name", e.spec.name, op.entry.name], ["time", timeText(e.spec), timeText(op.entry)], ["start", startText(e.spec), startText(op.entry)],
        ["repeats", repeatText(e.spec), repeatText(op.entry)], ["end", e.spec.end_date ?? "none", op.entry.end_date ?? "none"],
        ["state", e.spec.enabled ? "enabled" : "disabled", op.entry.enabled ? "enabled" : "disabled"],
      ];
      return fields.filter(([, a, b]) => a !== b).map(([field, from, to]) => ({ kind: "schedule_changed", owner, id: op.id, name: op.entry.name, field, from, to }));
    }
    case "remove_schedule_entry": {
      const e = find(op.id);
      return [{ kind: "schedule_removed", owner, id: op.id, name: e.spec.name, when: when(e.spec), cascade: false }];
    }
  }
}

export function applySchedule(op: ScheduleOp, ctx: Ctx): void {
  switch (op.op) {
    case "add_schedule_entry":
      entries.push({ id: nextId++, spec: op.entry, locked: false, hidden: false, creator: 0, category: "" });
      return;
    case "modify_schedule_entry":
      find(op.id).spec = op.entry;
      return;
    case "remove_schedule_entry":
      entries.splice(entries.indexOf(find(op.id)), 1);
      ctx.dropProgramming(op.agent, op.id);
  }
}
