/** The project move for the browser-only fixture backend (`mock.ts`), shaped like
 *  crates/opencomposer-core/src/migration.rs: the fixture house's EA-5 moving onto the cabin's CORE 3. */

import type {
  Channel, MigrationArgs, MigrationOutcome, MigrationPlan, MigrationStep, PortMove, Report, ReportSection, ReportTable, SavedDirector,
} from "../api/types";

const VERSIONS: Record<string, string> = { "d-main": "3.4.3.741215", "d-cabin": "4.3.0.766019" };

/** The EA-5's wired ports and what the CORE 3 offers of each kind. */
const PORTS: { kind: string; id: number; name: string; links: string[]; options: [number, string][] }[] = [
  { kind: "IR", id: 400, name: "IR OUT 1", links: ["Family Room TV › IR Sensor"], options: [[400, "IR OUT 1"], [401, "IR OUT 2"], [402, "IR OUT 3"], [403, "IR OUT 4"]] },
  { kind: "IR", id: 401, name: "IR OUT 2", links: ["Apple TV › IR Sensor"], options: [[400, "IR OUT 1"], [401, "IR OUT 2"], [402, "IR OUT 3"], [403, "IR OUT 4"]] },
  { kind: "Serial", id: 13, name: "SERIAL 1", links: ["Denon AVR-X3800H › RS-232"], options: [[13, "SERIAL 1"], [14, "SERIAL 2"]] },
  { kind: "Relay", id: 200, name: "RELAY 1", links: ["Garage Door › Relay"], options: [[200, "RELAY 1"]] },
  { kind: "Contact", id: 100, name: "CONTACT 1", links: ["Garage Door › Closed Sensor"], options: [[100, "CONTACT 1"]] },
  { kind: "Contact", id: 101, name: "CONTACT 2", links: ["Gate › Contact Sensor"], options: [[100, "CONTACT 1"]] },
  { kind: "HDMI", id: 4070, name: "HDMI (Audio/Video)", links: ["Family Room TV › HDMI 2"], options: [[4070, "HDMI OUT"]] },
];

const STATIONS: Channel[] = [
  { id: 1, device: 812, kind: "audio", name: "KBCO", channel: "97.3", genre: "Rock", description: "", audio_only: true },
  { id: 2, device: 812, kind: "audio", name: "KUVO", channel: "89.3", genre: "Jazz", description: "", audio_only: true },
  { id: 3, device: 812, kind: "audio", name: "KCFR", channel: "90.1", genre: "News", description: "", audio_only: true },
];

function ports(choices: Record<number, number | null>): PortMove[] {
  return PORTS.map((p): PortMove => {
    const options = p.options.map(([id, name]) => ({ id, name }));
    const chosen = Object.prototype.hasOwnProperty.call(choices, p.id) ? choices[p.id] : undefined;
    const taken = new Set(PORTS.filter((q) => q !== p && q.kind === p.kind && q.id < p.id).map((q) => q.id));
    const same = options.find((o) => o.id === p.id);
    const base = { kind: p.kind, from_id: p.id, from_name: p.name, links: p.links, options, suggestion: null };
    if (chosen === null) return { ...base, to_id: null, to_name: null, status: "reassign", reason: "left on the old device (chosen)", suggestion: options[0] ?? null };
    if (chosen !== undefined) {
      const o = options.find((x) => x.id === chosen);
      return { ...base, to_id: chosen, to_name: o?.name ?? `#${chosen}`, status: "moved", reason: "chosen" };
    }
    if (same) return { ...base, to_id: same.id, to_name: same.name, status: "same", reason: "same id and name" };
    const free = options.find((o) => !taken.has(o.id) && !PORTS.some((q) => q.kind === p.kind && q.id === o.id));
    if (free) return { ...base, to_id: free.id, to_name: free.name, status: "check", reason: "the only one of its kind" };
    return { ...base, to_id: null, to_name: null, status: "reassign", reason: `the new driver has no free ${p.kind.toUpperCase()} input`, suggestion: options[0] ?? null };
  });
}

export function mockMigrationPlan(a: MigrationArgs, directors: SavedDirector[], active: string | null, backups: string[]): MigrationPlan {
  const target = directors.find((d) => d.id === a.target);
  if (!target) throw `no Director “${a.target}”; add it in Directors first`;
  const sourceId = a.source === "live" ? active : a.source.startsWith("live:") ? a.source.slice(5) : null;
  if (sourceId === target.id) throw "the project is already on that Director; pick the controller it moves to";
  const source = directors.find((d) => d.id === sourceId);
  const backup = a.source.startsWith("backup:") ? a.source.slice(7) : null;
  if (backup && !backups.includes(backup)) throw `no backup “${backup}” in the library`;
  const from = source ? VERSIONS[source.id] ?? "3.4.3.741215" : "3.4.3.741215";
  const to = VERSIONS[target.id] ?? "3.3.3.660783";
  const order = (v: string) => v.split(".").slice(0, 3).map(Number).reduce((n, x) => n * 1000 + x, 0);
  const verdict = order(to) < order(from) ? "older" : order(to) === order(from) ? "same" : "upgrade";
  const live = !!source;
  const model = a.target_model ?? (target.id === "d-cabin" ? "control4_core3.c4i" : null);
  const mp = ports(a.ports ?? {});
  const channels = live && a.channels !== false ? [{ device: 812, name: "FM Radio", channels: STATIONS }] : [];
  const plan: MigrationPlan = {
    source_label: source ? `live ${source.name} (${source.host})` : `backup ${backup}`,
    source_project: "Main House",
    target: { name: target.name, address: target.host, version: to, model, usn: "c4:control4_core3-C4-CORE3-000FFF445566", search_type: "c4:control4_core3", project: "Lake Cabin", devices: 3 },
    os: {
      from, to, verdict,
      notes: verdict === "upgrade" ? [
        `The new controller upgrades the project to OS ${to.split(".").slice(0, 3).join(".")} as it loads it. It can't go back onto OS ${from.split(".").slice(0, 3).join(".")} afterwards; the backups taken first can.`,
        "Touch screens and remotes need OS 4 firmware to talk to the new controller.",
        "openComposer needs a 2048-bit client certificate for OS 4.2 and later.",
      ] : [],
    },
    refused: verdict === "older" ? `${target.name} runs OS ${to}, older than the project's OS ${from}. A project can't be loaded onto an older OS: update the new controller to OS ${from} or later first.` : null,
    warnings: [`${target.name} already has a project (3 devices). It's backed up first, then replaced.`],
    confirm_name: target.name,
    controller: model ? { device: 30, name: "Main House EA-5", room: 9, from_driver: "control4_ea5.c4i", from_model: "EA-5", to_driver: model, to_model: model === "control4_core3.c4i" ? "CORE 3" : model, to_name: model === "control4_core3.c4i" ? "Control4 CORE 3" : model } : null,
    ports: model ? mp : [],
    rebinds: [{ device: 30, name: "Main House EA-5", what: "network identity (moves to the new CORE 3 device)", from: "c4:control4_ea5-C4-EA5-000FFF112233", to: "c4:control4_core3-C4-CORE3-000FFF445566", automatic: true }],
    drivers: [
      { filename: "ecobee_thermostat.c4z", devices: 2, state: "upload", from: live ? "the old controller" : "the backup" },
      { filename: "lutron_caseta.c4z", devices: 9, state: "on_target", from: null },
    ],
    channels,
    checklist: [
      { key: "zigbee", title: "Zigbee mesh", detail: "14 Zigbee devices joined the old controller's mesh. The mesh lives in the controller, not the project.", todo: "Each device has to rejoin the new controller (reset it and identify it again), unless the dealer moves the mesh with Control4's mesh migration tool before the old controller is switched off." },
      { key: "media", title: "Media database", detail: channels.length ? "3 tuner channels are copied by the move." : "A backup doesn't hold the channel lists in a form openComposer reads: move from the live controller to copy them, or enter them again.", todo: "Stored music and movies, cover art and playlists stay on the old controller: scan the media storage again on the new one." },
      { key: "licences", title: "Driver licences", detail: "Licensed by the old controller's MAC address: “Thermostat”, “Upstairs Thermostat”.", todo: "Move each licence to the new controller in the vendor's portal (Driver Central and others transfer licences by MAC), then check the drivers' status." },
      { key: "account", title: "4Sight and account registration", detail: "The subscription and registration belong to the customer's account and the controller, not the project.", todo: "Register the new controller to the customer's account in the dealer portal and move the 4Sight subscription to it." },
      { key: "remote", title: "Remote access", detail: "Remote access is set up per controller.", todo: "Turn remote access on again for the new controller once it's registered." },
      { key: "navigators", title: "Touch screens and remotes", detail: "4 touch screens or remotes in the project. The move ends with Refresh Navigators.", todo: "Check each one connects to the new controller; one that still looks for the old controller needs identifying again, and Zigbee remotes rejoin with the mesh.", untested: true },
      { key: "old_controller", title: "The old controller device", detail: "“Main House EA-5 (old)” stays in the project with whatever didn't move.", todo: "Remove it once everything works on the new controller." },
    ],
    steps: [
      { kind: "backup", title: `Back up ${target.name} (project, driver files, databases)` },
      { kind: "upload", title: "Upload 1 custom driver file" },
      { kind: "load", title: "Clear the project and load this one" },
      ...(model ? [
        { kind: "add_controller" as const, title: `Add the ${model === "control4_core3.c4i" ? "CORE 3" : model} controller device` },
        { kind: "rewire" as const, title: "Move the wiring and the controller's identity onto it" },
      ] : [{ kind: "identity" as const, title: "Rebind the controller's identity" }]),
      ...(channels.length ? [{ kind: "channels" as const, title: "Copy the channel lists" }] : []),
      { kind: "refresh", title: "Refresh Navigators" },
    ],
  };
  return plan;
}

const tbl = (id: string, title: string, columns: string[], rows: string[][]): { type: "table" } & ReportTable =>
  ({ type: "table", id, title, columns: columns.map((name) => ({ name })), rows, empty: "Nothing to list." });

/** The printable summary, as crates/opencomposer-core/src/migration.rs `report` lays it out. */
export function mockMigrationReport(plan: MigrationPlan, outcome: MigrationOutcome | null, branding: Report["branding"]): Report {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const sections: ReportSection[] = [];
  sections.push(outcome
    ? { title: "What was done", blocks: [tbl("steps", "Steps", ["Step", "Result", "Detail"], outcome.steps.map((s) => [s.title, s.status, s.detail]))] }
    : { title: "What will be done", intro: "Nothing is written until the move is approved.", blocks: [tbl("steps", "Steps", ["Step"], plan.steps.map((s) => [s.title]))] });
  if (plan.os.notes.length) sections.push({ title: "OS versions", blocks: [tbl("os", "OS versions", ["Note"], plan.os.notes.map((n) => [n]))] });
  if (plan.ports.length) {
    sections.push({ title: "Ports", intro: "Connections on the old controller and where they go on the new one.", blocks: [tbl("ports", "Ports", ["Kind", "Old port", "New port", "Wired to"],
      plan.ports.map((m) => [m.kind, m.from_name, m.to_name ? (m.status === "check" ? `${m.to_name} (check)` : m.to_name) : m.suggestion ? `Reassign (suggested: ${m.suggestion.name})` : "Reassign", m.links.join(", ")]))] });
  }
  sections.push({ title: "Identities and addresses", blocks: [tbl("rebinds", "Identities and addresses", ["Device", "What", "From", "To", "Done by the move"], plan.rebinds.map((r) => [r.name, r.what, r.from, r.to, r.automatic ? "Yes" : "No"]))] });
  const drivers = plan.drivers.filter((d) => d.state !== "on_target");
  if (drivers.length) sections.push({ title: "Custom drivers", blocks: [tbl("drivers", "Custom drivers", ["Driver file", "Devices", "Status"], drivers.map((d) => [d.filename, String(d.devices), d.state === "upload" ? `Uploaded from ${d.from}` : "No copy found"]))] });
  if (plan.channels.length) sections.push({ title: "Channel lists", blocks: [tbl("channels", "Channel lists", ["Tuner", "Channels"], plan.channels.map((c) => [c.name, String(c.channels.length)]))] });
  if (outcome && (outcome.lost_connections.length || outcome.lost_items.length)) {
    sections.push({ title: "Didn't survive the load", blocks: [tbl("lost", "Didn't survive the load", ["What", ""], [...outcome.lost_items.map((i) => ["Item", i]), ...outcome.lost_connections.map((c) => ["Connection", c])])] });
  }
  sections.push({ title: "Still to do", intro: "What a project move can't do by itself.", blocks: [tbl("checklist", "Still to do", ["", "What", "To do"], plan.checklist.map((c) => [c.untested ? `${c.title} (untested in openComposer)` : c.title, c.detail, c.todo]))] });
  return {
    kind: "migration", title: "Project move", subject: plan.source_project,
    generated: `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`,
    branding,
    facts: [
      { label: "From", value: `${plan.source_label} (OS ${plan.os.from})` },
      { label: "To", value: `${plan.target.name} at ${plan.target.address} (OS ${plan.os.to})` },
      ...(plan.controller ? [{ label: "Controller", value: `${plan.controller.from_model} becomes ${plan.controller.to_model}` }] : []),
      ...(outcome?.target_backup ? [{ label: "Backup taken first", value: outcome.target_backup }] : []),
    ],
    sections,
    notes: [...(plan.refused ? [plan.refused] : []), ...plan.warnings],
  };
}

/** The steps as the backend reports them, one at a time. */
export function migrationSteps(plan: MigrationPlan): MigrationStep[] {
  return plan.steps.map((s) => ({ kind: s.kind, title: s.title, status: "pending", detail: "" }));
}
