/** The MQTT viewer, network scan and Doctor for the fixture backend (mock.ts). Every topic,
 *  host, address and number here is invented. */

import type { Outcome } from "../api/types";
import type { DoctorCheck, DoctorResult, MqttMessage, MqttTopic, NetScan, ScanHost, SpeedRun, WifiChannels, WifiFinding, WifiNetwork } from "../api/toolTypes";

type Sleep = (ms: number) => Promise<unknown>;
type Log = (what: string, summary: string) => void;
/** Project devices identified at an address, from the fixture project. */
export type AtAddress = (ip: string) => { id: number; name: string; path: string }[];

// ---- MQTT ------------------------------------------------------------------------------------

const started = Date.now() - 4 * 60_000;
let filter = "#";
let cleared = 0;

const SEEDS: [string, () => unknown, boolean, number][] = [
  ["$SYS/broker/uptime", () => `${Math.round((Date.now() - started) / 1000) + 86_400} seconds`, true, 10_000],
  ["$SYS/broker/clients/connected", () => "6", true, 10_000],
  ["home/director/state", () => ({ state: "running", project: "Main House", uptime_s: Math.round((Date.now() - started) / 1000) + 86_400 }), true, 60_000],
  ["home/rooms/living-room/media", () => ({ source: "Apple TV", volume: 32 + Math.round(Math.random() * 3), muted: false }), false, 4_000],
  ["home/rooms/kitchen/lights", () => ({ level: 70, scene: "Evening" }), false, 9_000],
  ["home/rooms/primary-bedroom/climate", () => ({ temperature_f: 70.5 + Math.round(Math.random() * 4) / 4, setpoint_f: 71, mode: "heat" }), false, 6_000],
  ["home/security/front-door", () => ({ contact: "closed", battery: 87 }), true, 30_000],
  ["home/zigbee/mesh", () => ({ nodes: 21, healthy: 19, warning: 1, critical: 1 }), true, 20_000],
  ["home/agents/scheduler/next", () => ({ event: "Porch lights on", at: "18:42" }), true, 60_000],
  ["home/notifications", () => "Garage door left open", false, 45_000],
];

function messages(period: number, make: () => unknown, retained: boolean): MqttMessage[] {
  const now = Date.now();
  const out: MqttMessage[] = [];
  const from = Math.max(started, cleared);
  for (let t = now - ((now - from) % period); t >= from && out.length < 10; t -= period) {
    const v = make();
    const text = typeof v === "string" ? v : JSON.stringify(v);
    out.push({ at_ms: t, size: text.length, truncated: false, retained: retained && out.length === 0, qos: 0, text,
      json: typeof v === "string" ? null : JSON.stringify(v, null, 2), hex: null });
  }
  return out;
}

const matches = (f: string, topic: string) => {
  if (f === "#") return !topic.startsWith("$");
  const fp = f.split("/"), tp = topic.split("/");
  for (let i = 0; i < fp.length; i++) {
    if (fp[i] === "#") return true;
    if (i >= tp.length || (fp[i] !== "+" && fp[i] !== tp[i])) return false;
  }
  return fp.length === tp.length;
};

function topics(f: string): MqttTopic[] {
  return SEEDS.filter(([t]) => matches(f, t) || (f === "#" && t.startsWith("$SYS"))).map(([topic, make, retained, period]) => {
    const m = messages(period, make, retained);
    const count = Math.max(m.length, Math.floor((Date.now() - Math.max(started, cleared)) / period));
    return { topic, count, first_at_ms: m[m.length - 1]?.at_ms ?? Date.now(), last_at_ms: m[0]?.at_ms ?? Date.now(), messages: m };
  }).filter((t) => t.messages.length);
}

const state = () => ({ phase: "subscribed" as const, filter, broker: "192.168.1.10:8883", started_ms: started, error: null,
  login: "client certificate openComposer and a token signed by openComposer's message-bus key" });

// ---- Network scan ------------------------------------------------------------------------------

const HOSTS: Omit<ScanHost, "project">[] = [
  { ip: "192.168.1.1", mac: "f0:9f:c2:11:22:01", vendor: "Ubiquiti Inc", hostname: "gateway", open_ports: [22, 80, 443], services: [], names: [], model: null, sddp: null, kind: "Router or gateway", control4: false, found_by: ["tcp", "arp"] },
  { ip: "192.168.1.10", mac: "00:0f:ff:11:22:33", vendor: "Control4 Corporation", hostname: "c4-ea5-000fff112233", open_ports: [22, 443, 5020, 5021, 5810, 8883], services: ["_http._tcp"], names: ["c4-ea5-000fff112233.local"], model: "EA-5",
    sddp: { device_type: "c4:control4_ea5:C4-EA5", manufacturer: "Control4", model: "EA-5", host: "c4-ea5-000fff112233" }, kind: "Control4 controller (EA-5)", control4: true, found_by: ["tcp", "arp", "mdns", "sddp"] },
  { ip: "192.168.1.11", mac: "00:0f:ff:44:55:66", vendor: "Control4 Corporation", hostname: "c4-t4-kitchen", open_ports: [443], services: [], names: [], model: "T4 Touch Screen", sddp: null, kind: "Control4 device", control4: true, found_by: ["tcp", "arp"] },
  { ip: "192.168.1.12", mac: "00:0f:ff:77:88:99", vendor: "Control4 Corporation", hostname: null, open_ports: [], services: [], names: [], model: null, sddp: null, kind: "Control4 device", control4: true, found_by: ["arp"] },
  { ip: "192.168.1.41", mac: "04:5d:4b:8f:2a:1c", vendor: "Sony Corporation", hostname: "sony-bravia-8f2a1c", open_ports: [80, 8008], services: ["_googlecast._tcp"], names: ["Living Room TV"], model: "XR-65A95L",
    sddp: { device_type: "c4:television:sony", manufacturer: "Sony", model: "XR-65A95L", host: "sony-bravia-8f2a1c" }, kind: "TV (Sony XR-65A95L)", control4: false, found_by: ["tcp", "arp", "mdns", "sddp"] },
  { ip: "192.168.1.42", mac: "00:05:cd:aa:bb:cc", vendor: "D&M Holdings Inc.", hostname: "denon-avr-x3800h-0005cd", open_ports: [80, 443, 8080], services: ["_raop._tcp"], names: ["Denon AVR-X3800H"], model: "AVR-X3800H",
    sddp: { device_type: "c4:av_gen:denon:avr-x3800h", manufacturer: "Denon", model: "AVR-X3800H", host: "denon-avr-x3800h-0005cd" }, kind: "AV receiver (Denon AVR-X3800H)", control4: false, found_by: ["tcp", "arp", "mdns", "sddp"] },
  { ip: "192.168.1.43", mac: "f0:b3:ec:a1:b2:c3", vendor: "Apple, Inc.", hostname: "Living-Room-Apple-TV", open_ports: [7000], services: ["_airplay._tcp", "_companion-link._tcp"], names: ["Living Room"], model: "AppleTV14,1", sddp: null, kind: "Apple TV", control4: false, found_by: ["tcp", "arp", "mdns"] },
  { ip: "192.168.1.60", mac: "44:61:32:51:18:43", vendor: "ecobee inc", hostname: null, open_ports: [], services: [], names: [], model: null, sddp: null, kind: null, control4: false, found_by: ["arp"] },
  { ip: "192.168.1.70", mac: "48:a6:b8:70:70:70", vendor: "Sonos, Inc.", hostname: "sonos-amp-living", open_ports: [80, 1400], services: ["_sonos._tcp"], names: ["Living Room Amp"], model: "Amp",
    sddp: { device_type: "c4:av_gen:sonos", manufacturer: "Sonos", model: "Amp", host: "sonos-amp-living" }, kind: "Sonos speaker (Amp)", control4: false, found_by: ["tcp", "arp", "mdns", "sddp"] },
  { ip: "192.168.1.84", mac: "b0:a7:37:12:34:56", vendor: "Roku, Inc.", hostname: "roku-den", open_ports: [8060], services: [], names: [], model: null, sddp: null, kind: "Roku player", control4: false, found_by: ["tcp", "arp"] },
  { ip: "192.168.1.120", mac: "3c:2a:f4:de:ad:01", vendor: "Brother Industries, LTD.", hostname: "office-printer", open_ports: [80, 443], services: ["_ipp._tcp"], names: ["Office printer"], model: null, sddp: null, kind: "Printer", control4: false, found_by: ["tcp", "arp", "mdns"] },
  { ip: "192.168.1.150", mac: "a4:83:e7:00:11:22", vendor: "Apple, Inc.", hostname: "dealer-macbook", open_ports: [22], services: ["_ssh._tcp"], names: ["Dealer MacBook"], model: null, sddp: null, kind: "Computer", control4: false, found_by: ["tcp", "mdns"] },
];

let stopRequested = false;

// ---- Doctor ------------------------------------------------------------------------------------

function checks(pending: string[]): DoctorCheck[] {
  const c = (id: string, title: string, status: DoctorCheck["status"], summary: string, detail: string[] = [], fix: DoctorCheck["fix"] = null): DoctorCheck =>
    ({ id, title, status, summary, detail, fix });
  return [
    c("reach", "Controller services", "pass", "Director, the web API and the system manager all answer.", ["Director (port 5021): answered", "web API (port 443): answered", "system manager (port 5810): answered"]),
    c("director_version", "Director version", "pass", "OS 3.4.3.741215 is one openComposer has been tested with."),
    c("certificates", "Certificates", "warn", "The client certificate expires in 23 days.", ["Takeover CA: valid for 3,612 more days."],
      { label: "Open Settings", view: "settings", tab: null, url: null }),
    c("clock", "Controller clock", "pass", "The controller's clock is 2 seconds from this computer's.", ["The controller says 12/25/2026 18:04:11 (America/Denver)."]),
    c("storage", "Controller storage", "pass", "Every disk has room: the fullest is / at 61%."),
    c("memory", "Controller memory", "pass", "38% of memory is free."),
    c("driver_updates", "Driver updates", "warn", "2 drivers have a newer version.", ["Sony Bravia IP: version 12 → 14", "Sonos: version 3 → 5"],
      { label: "Review updates", view: "drivers", tab: "updates", url: null }),
    c("devices", "Devices", "fail", "1 identified device is offline.", ["Offline: Hallway Thermostat"],
      { label: "Open Network", view: "network", tab: null, url: null }),
    c("zigbee", "Zigbee", "warn", "1 of 21 Zigbee nodes needs attention.", ["Warning: Kitchen Keypad"], { label: "Open Zigbee", view: "network", tab: "zigbee", url: null }),
    c("backups", "Backups", "pass", "The newest backup is 5 days old."),
    pending.length
      ? c("approvals", "Pending approvals", "warn", `${pending.length} change${pending.length === 1 ? " is" : "s are"} waiting for approval.`, pending, { label: "Open approvals", view: "approvals", tab: null, url: null })
      : c("approvals", "Pending approvals", "pass", "Nothing is waiting for approval."),
    c("mcp", "MCP server", "pass", "Listening on port 7710."),
    c("app_version", "openComposer version", "pass", "This is the newest release."),
  ];
}

const WORD = { pass: "Pass", warn: "Warning", fail: "Problem", skip: "Not checked" } as const;

function doctor(pending: string[], only: string[]): DoctorResult {
  const all = checks(pending).filter((c) => !only.length || only.includes(c.id));
  const overall = all.some((c) => c.status === "fail") ? "fail" : all.some((c) => c.status === "warn") ? "warn" : "pass";
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return {
    overall, checks: all, director: "Main House EA-5", project: "Main House", ran_at: d.toISOString(),
    report: {
      kind: "doctor", title: "Doctor report", subject: "Main House",
      generated: `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`,
      branding: { dealer: null, contact: null, logo: null },
      facts: [
        { label: "Controller", value: "Main House EA-5" }, { label: "Result", value: WORD[overall] },
        { label: "Passed", value: String(all.filter((c) => c.status === "pass").length) },
        { label: "Warnings", value: String(all.filter((c) => c.status === "warn").length) },
        { label: "Problems", value: String(all.filter((c) => c.status === "fail").length) },
      ],
      sections: [{ title: "Checks", intro: "Each check only reads. Thresholds are openComposer's own.", blocks: [{
        type: "table", id: "checks", title: "Checks", empty: "",
        columns: [{ name: "Check", width: 3 }, { name: "Result", width: 2 }, { name: "What it found", width: 8 }, { name: "To fix", width: 3 }],
        rows: all.map((c) => [c.title, WORD[c.status], [c.summary, ...c.detail].join(" "), c.fix?.label ?? ""]),
      }] }],
      notes: [],
    },
  };
}

/** Answers the tools' action names; `undefined` for any other. */
export async function toolsAct(name: string, a: Record<string, unknown>, sleep: Sleep, log: Log, atAddress: AtAddress, pending: () => string[]): Promise<unknown> {
  switch (name) {
    case "mqtt_watch":
      if (a.stop) return { state: { ...state(), phase: "stopped" } };
      if (a.clear) cleared = Date.now();
      filter = String(a.filter || "#");
      return { state: state() };
    case "mqtt_snapshot":
      return { live: true, state: state(), snapshot: { topics: topics(filter), topics_seen: topics(filter).length, messages_seen: topics(filter).reduce((n, t) => n + t.count, 0), dropped_topics: 0 } };
    case "mqtt_subscribe":
      await sleep(Math.min(Number(a.seconds ?? 10), 3) * 300);
      return { live: false, listened_seconds: Number(a.seconds ?? 10), snapshot: { topics: topics(String(a.filter || "#")), topics_seen: 0, messages_seen: 0, dropped_topics: 0 } };
    case "mqtt_publish": {
      await sleep(400);
      const text = `Publish to MQTT topic “${a.topic}”${a.retain ? ", retained" : ""}`;
      log("mqtt_publish", text);
      const out: Outcome = { status: "applied", message: text, approval_id: `ap-${Date.now().toString(36)}`, changes: [text], created_item_ids: [], restore_point: null, verification: null };
      return out;
    }
    case "network_scan": {
      stopRequested = false;
      for (let i = 0; i < 8 && !stopRequested; i++) await sleep(250);
      const hosts = HOSTS.map((h) => ({ ...h, project: atAddress(h.ip) }));
      const out: NetScan = { hosts, subnets: ["192.168.1.0/24"], ports: (a.ports as number[] | undefined) ?? [22, 80, 443, 1400, 5020, 5021, 5810, 7000, 8008, 8060, 8080, 8443, 8883],
        probes: 3302, elapsed_ms: 23_400, stopped: stopRequested, notes: [], control4: hosts.filter((h) => h.control4).length, matched_project: true };
      return out;
    }
    case "network_scan_stop":
      stopRequested = true;
      return { stopped: true };
    case "doctor":
      await sleep(900);
      return doctor(pending(), (a.checks as string[] | undefined) ?? []);
    case "doctor_export":
      await sleep(300);
      return { path: a.path, format: a.format ?? "markdown" };
    default:
      return undefined;
  }
}

// ---- Speed test ------------------------------------------------------------------------------

const ENDPOINT_HOST: Record<string, string> = { cloudflare: "speed.cloudflare.com", ovh: "proof.ovh.net", custom: "files.example.net" };
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
let speedHistory: SpeedRun[] = [
  { at: ago(60 * 26), kind: "internet", against: "speed.cloudflare.com", over: "HTTPS", latency: { sent: 8, answered: 8, min_ms: 11.2, median_ms: 12.8, max_ms: 19.4, jitter_ms: 1.9 },
    download: { bytes: 352_000_000, seconds: 9, mbps: 312.9 }, upload: { bytes: 46_000_000, seconds: 10, mbps: 36.8 }, notes: [] },
  { at: ago(60 * 26 + 1), kind: "controller", against: "Main House (192.168.1.50)", over: "TCP connects to port 5021, SSH with openComposer's key", latency: { sent: 10, answered: 10, min_ms: 0.9, median_ms: 1.4, max_ms: 3.1, jitter_ms: 0.4 },
    download: { bytes: 16_777_216, seconds: 1.86, mbps: 72.2 }, upload: { bytes: 8_388_608, seconds: 1.41, mbps: 47.6 }, notes: [] },
];

function jiggle(v: number, spread = 0.12) {
  return Math.round(v * (1 - spread + Math.random() * spread * 2) * 10) / 10;
}

/** The speed test against the fixture house: plausible numbers, a moment's wait. */
export async function speedAct(name: string, a: Record<string, unknown>, sleep: Sleep, endpoint: string, director: string | null): Promise<unknown> {
  const host = ENDPOINT_HOST[endpoint] ?? ENDPOINT_HOST.cloudflare;
  if (name === "speed_test_history") return { history: speedHistory, endpoint: host, endpoint_error: null };
  const target = String(a.target ?? "both");
  const runs: SpeedRun[] = [];
  if (target !== "internet") {
    await sleep(1800);
    const down = jiggle(72);
    const up = jiggle(48);
    runs.push({ at: new Date().toISOString(), kind: "controller", against: `${director ?? "Main House"} (192.168.1.50)`, over: "TCP connects to port 5021, SSH with openComposer's key",
      latency: { sent: 10, answered: 10, min_ms: jiggle(0.9), median_ms: jiggle(1.4), max_ms: jiggle(3.2), jitter_ms: jiggle(0.4) },
      download: { bytes: 16_777_216, seconds: Math.round(16_777_216 * 8 / down / 1e4) / 100, mbps: down },
      upload: { bytes: 8_388_608, seconds: Math.round(8_388_608 * 8 / up / 1e4) / 100, mbps: up }, notes: [] });
  }
  if (target !== "controller") {
    await sleep(2400);
    const downOnly = endpoint === "ovh";
    runs.push({ at: new Date().toISOString(), kind: "internet", against: host, over: "HTTPS",
      latency: { sent: 8, answered: 8, min_ms: jiggle(11), median_ms: jiggle(13), max_ms: jiggle(20), jitter_ms: jiggle(2) },
      download: { bytes: 350_000_000, seconds: 9, mbps: jiggle(310) },
      upload: downOnly ? null : { bytes: 46_000_000, seconds: 10, mbps: jiggle(37) },
      notes: downOnly ? [`${host} takes downloads only, so upload wasn't measured.`] : [] });
  }
  speedHistory = [...[...runs].reverse(), ...speedHistory].slice(0, 30);
  return { runs, history: speedHistory };
}

// ---- Wi-Fi against Zigbee --------------------------------------------------------------------

const AIR: WifiNetwork[] = [
  { ssid: "Northline-Guest", bssid: null, channel: 1, band: "2.4", width_mhz: 20, signal_dbm: -71, signal_estimated: false, connected: false },
  { ssid: null, bssid: null, channel: 1, band: "2.4", width_mhz: 20, signal_dbm: -83, signal_estimated: false, connected: false },
  { ssid: "Main House", bssid: null, channel: 6, band: "2.4", width_mhz: 20, signal_dbm: -52, signal_estimated: false, connected: false },
  { ssid: "Garage", bssid: null, channel: 11, band: "2.4", width_mhz: 20, signal_dbm: -44, signal_estimated: false, connected: false },
  { ssid: null, bssid: null, channel: 11, band: "2.4", width_mhz: 40, signal_dbm: -67, signal_estimated: false, connected: false },
  { ssid: null, bssid: null, channel: 9, band: "2.4", width_mhz: 20, signal_dbm: -91, signal_estimated: false, connected: false },
  { ssid: "Main House", bssid: null, channel: 149, band: "5", width_mhz: 80, signal_dbm: -48, signal_estimated: false, connected: true },
  { ssid: null, bssid: null, channel: 37, band: "6", width_mhz: 160, signal_dbm: -72, signal_estimated: false, connected: false },
];

/** The same rules as crates/c4-netscan/src/wifi.rs, on invented air. */
export async function wifiAct(sleep: Sleep, zigbee: { server: number; name: string; channel: number }[]): Promise<WifiChannels> {
  await sleep(1200);
  const wifi = (c: number) => (c === 14 ? 2484 : 2407 + 5 * c);
  const span = (mhz: number, c: number, width: number): [number, number] =>
    width < 40 ? [mhz - 11, mhz + 11] : c <= 4 ? [mhz - 11, mhz + 31] : c >= 10 ? [mhz - 31, mhz + 11] : [mhz - 31, mhz + 31];
  const zb = (c: number) => 2405 + 5 * (c - 11);
  const loud = AIR.filter((n) => n.band === "2.4" && (n.signal_dbm ?? 0) >= -85);
  const groups = new Map<number, { width: number; n: number; best: number }>();
  for (const n of loud) {
    const g = groups.get(n.channel) ?? { width: 20, n: 0, best: -100 };
    groups.set(n.channel, { width: Math.max(g.width, n.width_mhz ?? 20), n: g.n + 1, best: Math.max(g.best, n.signal_dbm ?? -100) });
  }
  const rel = (wc: number, width: number, z: number) => {
    const [lo, hi] = span(wifi(wc), wc, width);
    const f = zb(z);
    return f >= lo && f <= hi ? "overlaps" : f >= lo - 3 && f <= hi + 3 ? "next_to" : null;
  };
  const findings: WifiFinding[] = [];
  for (const [wc, g] of groups) {
    for (const z of zigbee) {
      const r = rel(wc, g.width, z.channel);
      const counts = g.n === 1 ? `1 network at ${g.best} dBm` : `${g.n} networks, the strongest at ${g.best} dBm`;
      const wide = g.width >= 40 ? ", 40 MHz wide" : "";
      if (r === "overlaps") findings.push({ relation: r, wifi_channel: wc, zigbee_channel: z.channel, networks: g.n, strongest_dbm: g.best, sentence: `Wi-Fi on channel ${wc} overlaps Zigbee channel ${z.channel} (${z.name}): ${counts}${wide}.` });
      else if (r === "next_to" && g.best >= -60) findings.push({ relation: r, wifi_channel: wc, zigbee_channel: z.channel, networks: g.n, strongest_dbm: g.best, sentence: `Strong Wi-Fi on channel ${wc} sits next to Zigbee channel ${z.channel} (${z.name}) and can still crowd it: ${counts}${wide}.` });
    }
  }
  findings.sort((a, b) => Number(a.relation !== "overlaps") - Number(b.relation !== "overlaps") || (b.strongest_dbm ?? -100) - (a.strongest_dbm ?? -100));
  const clear = Array.from({ length: 16 }, (_, i) => i + 11).filter((z) => [...groups].every(([wc, g]) => {
    const r = rel(wc, g.width, z);
    return r === null || (r === "next_to" && g.best < -60);
  }));
  return { networks: AIR, source: "system_profiler", scan_error: null, zigbee, findings, clear_zigbee_channels: clear, faint_dbm: -85, strong_dbm: -60,
    notes: ["macOS hides network names from apps without Location access; channels and signal, which are what matter here, are shown."] };
}
