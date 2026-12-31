/** Reports for the browser-only fixture backend (`mock.ts`), shaped like crates/opencomposer-core/src/reports: the
 *  same tables and columns, filled from the fixture house. */

import type { ConnectionRow, Report, ReportFact, ReportKind, ReportSection, ReportTable, ZigbeeOverview } from "../api/types";
import { classLook } from "./connections";
import type { MItem, MProject } from "./fixtures";

export interface ReportCtx {
  project: MProject;
  roomOf: (id: number) => MItem | undefined;
  connections: ConnectionRow[];
  events: { device: { id: number; name: string }; event: number; event_name: string | null; lines: { depth: number; text: string; enabled: boolean }[] }[];
  scenes: { name: string; members: { device: { id: number; name: string }; steps: { text: string }[] }[] }[];
  zigbee: ZigbeeOverview;
  /** The Scheduler's entries people made, `when` already in words. */
  schedules?: { id: number; name: string; when: string }[];
  branding: Report["branding"];
}

/** What a device is, in plain words, from its first proxy or its driver (reports/kinds.rs plain_kind). */
const plainKind = (d: string): string => {
  const k = d.toLowerCase().replace(/\.c4[iz]$/, "");
  if (/controller/.test(k)) return "Home controller";
  const known: [RegExp, string][] = [[/^light/, "Light"], [/^fan/, "Fan"], [/outlet/, "Outlet"], [/keypad/, "Keypad"], [/^tv$|television|webos|bravia/, "TV"],
    [/receiver|anthem|denon/, "Receiver"], [/thermostat/, "Thermostat"], [/blind|shade/, "Shades"], [/lock/, "Door lock"], [/camera/, "Camera"],
    [/projector|epson/, "Projector"], [/media|sonos|apple_tv/, "Music and video player"], [/contact/, "Sensor"], [/relay|garage/, "Relay"], [/touch|t3|t4/, "Touch screen"]];
  return known.find(([re]) => re.test(k))?.[1] ?? "Device";
};

/** The commands of a script, without switched-off lines, as one line (reports/kinds.rs plain_steps). */
const plainSteps = (lines: { depth: number; text: string; enabled: boolean }[]): string | null => {
  const out: string[] = [];
  let skip: number | null = null;
  let cond = false;
  for (const l of lines) {
    if (skip != null && l.depth > skip) continue;
    skip = null;
    if (!l.enabled) { skip = l.depth; continue; }
    if (/^(If|While|Else)\b/.test(l.text)) { cond = true; continue; }
    if (l.text && !out.includes(l.text)) out.push(l.text);
  }
  if (!out.length) return null;
  const more = out.length - 4;
  return out.slice(0, 4).join("; ") + (more > 0 ? `; and ${more} more` : "") + (cond ? " (depending on how things are at the time)" : "");
};

const NO_ROOM = "No room";
const fact = (label: string, value: string | number): ReportFact => ({ label, value: String(value) });
const table = (id: string, title: string, columns: string[], empty: string, group_by?: number, colors: number[] = []): ReportTable =>
  ({ id, title, columns: columns.map((name, i) => ({ name, ...(colors.includes(i) ? { color: true } : {}) })), rows: [], empty, group_by });
const t = (tb: ReportTable) => ({ type: "table" as const, ...tb });
const widths = (tb: ReportTable, w: number[]) => { tb.columns.forEach((c, i) => { c.width = w[i]; }); return tb; };

export function mockReport(kind: ReportKind, c: ReportCtx): Report {
  const p = c.project;
  const name = (id: number) => p.items.get(id)?.name ?? `#${id}`;
  const room = (id: number) => c.roomOf(id)?.name ?? NO_ROOM;
  const order = [...p.items.values()].filter((i) => i.kind === "room").map((r) => r.name);
  const byRoom = (a: string[], b: string[]) => (order.indexOf(a[0]) + 1 || 999) - (order.indexOf(b[0]) + 1 || 999) || a[1].localeCompare(b[1]);
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const generated = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`;
  const base = { kind, subject: p.name, generated, branding: c.branding, notes: [] as string[] };
  const sections: ReportSection[] = [];

  if (kind === "connections") {
    const wiring = table("connections", "Inputs and outputs", ["Room", "Device", "Connection", "Direction", "Type", "Connected to"], "No device in this project declares a connection.", 0);
    widths(wiring, [0, 18, 19, 9, 17, 37]);
    for (const r of c.connections) {
      const here = room(r.device.id);
      const peers = r.connection.connected_to.map((x) => {
        let s = x.connection ? `${x.device.name}: ${x.connection}` : x.device.name;
        if (room(x.device.id) !== here) s += ` (${room(x.device.id)})`;
        return s;
      });
      wiring.rows.push([here, r.device.name, r.connection.name, r.connection.role === "input" ? "Input" : "Output", [...new Set(r.connection.classes.map((x) => classLook(x).label.replace(/^IR in$/, "IR")))].join(", "), peers.join("; ")]);
    }
    wiring.rows.sort(byRoom);
    const net = table("network", "Network addresses", ["Room", "Device", "Kind", "Address", "Identifier", "Status"], "No device has a network address.", 0);
    widths(net, [0, 24, 16, 18, 30, 12]);
    for (const n of p.network) net.rows.push([room(n.device), name(n.device), n.address_type === 1 ? "IP" : n.address_type === 3 ? "Zigbee" : "Other", n.address, n.uuid, n.status]);
    for (const it of p.items.values()) {
      for (const [k, v] of Object.entries(it.properties)) if (/(^|\s)(ip address|ip|host|mac address)$/i.test(k)) net.rows.push([room(it.id), it.name, `Setting: ${k}`, v, "", ""]);
    }
    net.rows.sort(byRoom);
    const wired = wiring.rows.filter((r) => r[5]).length;
    sections.push({ title: "Inputs and outputs", intro: "Each device's connections and what each is wired to, by room.", blocks: [t(wiring)] });
    sections.push({ title: "Network addresses", intro: "How Director reaches each device: its identified network binding, and address settings in its driver.", blocks: [t(net)] });
    return { ...base, title: "Connections report", facts: [fact("Connections listed", wiring.rows.length), fact("Wired", wired), fact("Not wired", wiring.rows.length - wired), fact("Network addresses", net.rows.length)], sections };
  }

  if (kind === "programming") {
    const evs = c.events.filter((e) => e.lines.length)
      .map((e) => ({ ...e, room: room(e.device.id), name: e.event_name ?? `Event ${e.event}` }))
      .sort((a, b) => byRoom([a.room, a.device.name], [b.room, b.device.name]));
    const sum = widths(table("events", "Events with programming", ["Room", "Device", "Event", "Lines", "Disabled"], "Nothing in this project is programmed.", 0), [0, 40, 36, 12, 12]);
    for (const e of evs) sum.rows.push([e.room, e.device.name, e.name, String(e.lines.length), String(e.lines.filter((l) => !l.enabled).length)]);
    sections.push({ title: "Summary", blocks: [t(sum)] });
    for (const e of evs) {
      const title = e.room === NO_ROOM ? "Agents and other items" : e.room;
      if (sections[sections.length - 1].title !== title) sections.push({ title, blocks: [] });
      sections[sections.length - 1].blocks.push({ type: "script", title: e.name, subtitle: e.device.name, lines: e.lines.map((l) => ({ depth: l.depth, text: l.text, enabled: l.enabled })) });
    }
    return { ...base, title: "Programming report", facts: [fact("Events with programming", evs.length), fact("Lines", evs.reduce((n, e) => n + e.lines.length, 0))], sections };
  }

  if (kind === "lighting") {
    const loads = widths(table("loads", "Loads", ["Room", "Load", "Kind", "Model", "Driver"], "No lights in this project.", 0), [0, 24, 10, 30, 36]);
    for (const it of p.items.values()) {
      if (!/^(light_v2|light|outlet_light|fan)\.c4i$/i.test(it.driver ?? "")) continue;
      const dev = it.parent != null ? p.items.get(it.parent) : undefined;
      const cat = dev ? p.catalog.get(dev.id) : undefined;
      loads.rows.push([room(it.id), it.name, /fan/.test(it.driver!) ? "Fan" : "Light", cat ? `${cat.manufacturer} ${cat.model}` : "", dev?.driver ?? ""]);
    }
    loads.rows.sort(byRoom);
    // The fixture keypad's buttons, as its keypad_proxy would report them.
    const keypad = [...p.items.values()].find((i) => /keypad/i.test(i.driver ?? ""));
    const buttons = widths(table("keypad_buttons", "Keypad buttons", ["Room", "Keypad", "Position", "Name", "Slots", "LED", "On colour", "Off colour", "Engraving"], "No keypads in this project.", 0, [6, 7]), [0, 16, 8, 14, 6, 15, 12, 12, 17]);
    const engraving = widths(table("engraving", "Engraving", ["Room", "Keypad", "Position", "Slots", "Text"], "No keypad buttons to engrave.", 0), [0, 30, 12, 10, 48]);
    if (keypad) {
      const layout: [string, number, string, string, string][] = [
        ["Welcome", 1, "Follows connection", "0000ff", "WELCOME"], ["Cooking", 1, "Follows connection", "ffffff", ""],
        ["Dinner", 1, "Follows connection", "ff9a2e", ""], ["Pendants", 1, "Push/release", "0000ff", "ISLAND"], ["Off", 2, "Programmed", "ff0000", "ALL OFF"],
      ];
      let pos = 1;
      for (const [n, slots, led, on, eng] of layout) {
        buttons.rows.push([room(keypad.id), keypad.name, String(pos), n, String(slots), led, on, "000000", eng]);
        engraving.rows.push([room(keypad.id), keypad.name, String(pos), String(slots), eng || n]);
        pos += slots;
      }
    }
    const scenes = widths(table("scenes", "Scenes", ["Scene", "Room", "Light", "Steps"], "No Advanced Lighting scenes.", 0), [0, 22, 28, 50]);
    for (const s of [...c.scenes].sort((a, b) => a.name.localeCompare(b.name))) {
      for (const m of s.members) scenes.rows.push([s.name, room(m.device.id), m.device.name, m.steps.map((x) => x.text).join("; ")]);
    }
    sections.push({ title: "Loads", blocks: [t(loads)] });
    sections.push({ title: "Keypads", intro: "Position 1 is the top of the keypad.", blocks: [t(buttons)] });
    sections.push({ title: "Engraving list", intro: "The text for each keycap: the button's engraving, or its name where none is set. Export it as CSV to order keycaps.", blocks: [t(engraving)] });
    sections.push({ title: "Scenes", blocks: [t(scenes)] });
    return { ...base, title: "Lighting report", facts: [fact("Loads", loads.rows.length), fact("Keypads", keypad ? 1 : 0), fact("Scenes", c.scenes.length)], sections };
  }

  if (kind === "homeowner") {
    const rooms = [...p.items.values()].filter((i) => i.kind === "room");
    const prog = (id: number, ev: number) => { const e = c.events.find((x) => x.device.id === id && x.event === ev); return e ? plainSteps(e.lines) : null; };
    const keypad = [...p.items.values()].find((i) => /keypad/i.test(i.driver ?? ""));
    let things = 0, buttonCount = 0;
    for (const r of rooms) {
      const here = [...p.items.values()].filter((i) => i.kind === "device" && c.roomOf(i.id)?.id === r.id).sort((a, b) => a.name.localeCompare(b.name));
      if (!here.length) continue;
      const tb = widths(table(`room_${r.id}_things`, "In this room", ["Name", "What it is"], "Nothing is set up in this room."), [60, 40]);
      for (const d of here) tb.rows.push([d.name, plainKind(p.catalog.get(d.id)?.proxies[0] ?? d.driver ?? "")]);
      things += here.length;
      const blocks = [t(tb)];
      if (keypad && c.roomOf(keypad.id)?.id === r.id) {
        // The fixture keypad's layout (as in the lighting report); its programmed events are 1 and 3.
        const bt = widths(table(`room_${r.id}_buttons`, "Keypad buttons", ["Keypad", "Button", "What it does"], "", 0), [0, 28, 72]);
        const layout: [string, string, string | null][] = [
          ["WELCOME", "", prog(keypad.id, 1)], ["Cooking", "Controls Kitchen Lights", null], ["Dinner", "", null], ["ISLAND", "", null], ["ALL OFF", "", prog(keypad.id, 3)],
        ];
        for (const [label, link, press] of layout) {
          const what = [link, press && `Press: ${press}`].filter(Boolean).join(". ");
          bt.rows.push([keypad.name, label, what || "Not set up yet"]);
        }
        buttonCount += layout.length;
        blocks.push(t(bt));
      }
      const auto = widths(table(`room_${r.id}_automatic`, "Things that happen by themselves", ["Device", "When", "What happens"], ""), [22, 28, 50]);
      for (const e of c.events) {
        if (e.device.id === keypad?.id || e.device.id === 90 || c.roomOf(e.device.id)?.id !== r.id) continue;
        const s = plainSteps(e.lines);
        if (s) auto.rows.push([e.device.name, e.event_name ?? `Event ${e.event}`, s]);
      }
      if (auto.rows.length) blocks.push(t(auto));
      sections.push({ title: r.name, room: true, blocks });
    }
    const st = widths(table("scenes", "Lighting scenes", ["Scene", "What it sets"], "No lighting scenes are set up."), [28, 72]);
    for (const s of [...c.scenes].sort((a, b) => a.name.localeCompare(b.name))) {
      const level = (m: (typeof s.members)[number]) => { const x = /(\d+)%/.exec(m.steps[m.steps.length - 1]?.text ?? ""); return x ? (x[1] === "0" ? "off" : `${x[1]}%`) : "off"; };
      const byRoom = new Map<string, string[]>();
      for (const m of s.members) byRoom.set(room(m.device.id), [...(byRoom.get(room(m.device.id)) ?? []), `${m.device.name} ${level(m)}`]);
      st.rows.push([s.name, [...byRoom].map(([r, l]) => `${r}: ${l.join(", ")}`).join("; ") || "No lights yet"]);
    }
    sections.push({ title: "Lighting scenes", intro: "A scene sets several lights at once, from a keypad button, a touch screen or the app.", blocks: [t(st)] });
    const sch = widths(table("schedules", "Schedules", ["Name", "When", "What happens"], "Nothing runs on a schedule."), [24, 34, 42]);
    for (const e of [...(c.schedules ?? [])].sort((a, b) => a.name.localeCompare(b.name))) sch.rows.push([e.name, e.when, prog(90, e.id) ?? "Nothing yet"]);
    sections.push({ title: "Schedules", intro: "What the house does on its own at set times. Sunrise and sunset follow the house's location.", blocks: [t(sch)] });
    return { ...base, title: "Your home guide", facts: [fact("Rooms", sections.filter((s) => s.room).length), fact("Things set up", things), fact("Keypad buttons", buttonCount),
      fact("Lighting scenes", c.scenes.length), fact("Schedules", sch.rows.length)], sections };
  }

  // System
  const devices = [...p.items.values()].filter((i) => i.kind === "device");
  const ip = (id: number) => p.network.find((n) => n.device === id && n.address_type === 1)?.address ?? "";
  const ctrl = table("controllers", "Controllers", ["Controller", "Room", "Model", "Driver", "Address", "Role"], "No controller device found in the project.");
  for (const d of devices.filter((i) => /controller/i.test(i.driver ?? ""))) {
    ctrl.rows.push([d.name, room(d.id), p.catalog.get(d.id)?.model ?? "", d.driver ?? "", ip(d.id) || "192.168.1.30", "Primary (runs Director)"]);
  }
  const dev = widths(table("devices", "Devices", ["Room", "Device", "Manufacturer", "Model", "Driver", "Version", "IP address"], "No devices in this project.", 0), [0, 20, 14, 20, 24, 10, 12]);
  const drivers = new Map<string, [string, Set<string>, number]>();
  for (const d of devices) {
    const cat = p.catalog.get(d.id);
    dev.rows.push([room(d.id), d.name, cat?.manufacturer ?? "", cat?.model ?? "", d.driver ?? "", cat?.version ?? "", ip(d.id)]);
    if (!d.driver) continue;
    const e: [string, Set<string>, number] = drivers.get(d.driver) ?? [cat?.driver_name || d.name, new Set<string>(), 0];
    if (cat?.version) e[1].add(cat.version);
    e[2]++;
    drivers.set(d.driver, e);
  }
  dev.rows.sort(byRoom);
  const drv = table("drivers", "Drivers", ["Driver file", "Name", "Version", "Devices"], "No drivers in this project.");
  for (const [file, [n, v, count]] of [...drivers].sort((a, b) => a[0].localeCompare(b[0]))) drv.rows.push([file, n, [...v].join(", "), String(count)]);
  const z = c.zigbee;
  const zt = table("zigbee", "Zigbee meshes", ["Controller", "Room", "Server", "Channel", "PAN ID", "Access points", "Nodes", "Online", "Needs a look"], "No controller runs a Zigbee server.");
  for (const m of z.meshes) {
    zt.rows.push([m.name, m.room ?? "", m.server_state ?? "", String(m.channel ?? ""), m.pan_id ?? "", String(m.zaps.length), String(m.nodes.length),
      String(m.nodes.filter((n) => n.online).length), String(m.nodes.filter((n) => n.health !== "healthy").length)]);
  }
  const agents = table("agents", "Agents", ["Agent", "Driver", "Version"], "No agents in this project.");
  for (const a of [...p.items.values()].filter((i) => i.kind === "agent").sort((x, y) => x.name.localeCompare(y.name))) agents.rows.push([a.name, a.driver ?? "", ""]);
  sections.push({ title: "Controllers", blocks: [t(ctrl)] });
  sections.push({ title: "Devices", blocks: [t(dev)] });
  sections.push({ title: "Drivers", intro: "Each driver once, with the versions its devices run.", blocks: [t(drv)] });
  sections.push({ title: "Zigbee", blocks: [
    { type: "facts", facts: [fact("Devices with a Zigbee address", p.network.filter((n) => n.address_type === 3).length), fact("Meshes", z.summary.meshes),
      fact("Nodes", z.summary.nodes), fact("Online", z.summary.online), fact("Healthy / warning / critical", `${z.summary.healthy} / ${z.summary.warning} / ${z.summary.critical}`)] },
    t(zt)] });
  sections.push({ title: "Agents", blocks: [t(agents)] });
  return { ...base, title: "System report", notes: [...z.warnings], sections, facts: [
    fact("Director", "Main House (192.168.1.30)"), fact("OS version", "3.3.3.660628"), fact("Controller model", "EA5"), fact("Service tag", "C4EA5-21A0917"),
    fact("Rooms", [...p.items.values()].filter((i) => i.kind === "room").length), fact("Devices", devices.length),
    fact("Agents", agents.rows.length), fact("Connections made", p.bindings.length), fact("Events with programming", c.events.filter((e) => e.lines.length).length),
  ] };
}
