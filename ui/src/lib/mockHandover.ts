// The project handover check on the fixture house (crates/c4-ops/src/handover.rs), for the
// browser build and its screenshots.

import type { DoctorStatus, HandoverCheck, HandoverFinding, HandoverResult } from "../api";

const WORD = { pass: "Pass", warn: "Warning", fail: "Problem", skip: "Not checked" } as const;

type Path = (id: number) => string;

function check(id: string, title: string, bad: DoctorStatus, pass: string, found: string, findings: HandoverFinding[]): HandoverCheck {
  return { id, title, status: findings.length ? bad : "pass", summary: findings.length ? found : pass, detail: findings.map((f) => f.text), findings };
}

function checks(path: Path, unused: string[]): HandoverCheck[] {
  return [
    check("network_address", "Network addresses", "warn", "Every network device has an address.",
      "1 device without a network address: they can't be controlled until they're identified.", [
        { key: "network_address:52", items: [52], text: `${path(52)} has never been identified, so it has no network address.`,
          jump: { label: "Identify", view: "design", item: 52, tab: "network" } },
      ]),
    check("control_inputs", "Control connections", "warn", "Every wired device has its control connection.", "", []),
    check("room_sources", "Room sources", "warn", "Every room has something to watch or listen to.",
      "1 room with nothing to watch or listen to. Leave a room that is meant to have none.", [
        { key: "room_sources:11", items: [11], text: `${path(11)} has no audio or video source to pick.`,
          jump: { label: "Open the room", view: "design", item: 11, tab: "connections" } },
      ]),
    check("removed_devices", "Programming on removed devices", "fail", "No programming uses a device that was removed.",
      "1 programming line uses a device that is no longer in the project; they do nothing when they run.", [
        { key: "removed_devices:32:3:7", items: [32, 77], text: `${path(32)} › Button 2 Pressed: “Turn on Garage Lights” uses #77, which is no longer in the project.`,
          jump: { label: "Open in Programming", view: "programming", event: { device: 32, event: 3 } } },
      ]),
    check("empty_programming", "Empty programming", "warn", "Every programmed event does something.", "2 events and blocks that do nothing.", [
      { key: "empty_programming:41:1", items: [41], text: `${path(41)} › On has nothing that runs: only comments, empty blocks or turned-off lines.`,
        jump: { label: "Open in Programming", view: "programming", event: { device: 41, event: 1 } } },
      { key: "empty_programming:23:2:4", items: [23], text: `${path(23)} › Off: the If “If Living TV is on” has nothing inside it.`,
        jump: { label: "Open in Programming", view: "programming", event: { device: 23, event: 2 } } },
    ]),
    check("unused_drivers", "Unused driver files", "warn", "Every driver file on the controller is in use.",
      `${unused.length} driver file${unused.length === 1 ? "" : "s"} on the controller that no device uses. Delete them, or keep the ones you'll add a device for.`,
      unused.map((f) => ({ key: `unused_drivers:${f.toLowerCase()}`, items: [], text: `${f} is on the controller but no device uses it.`,
        jump: { label: "Open Drivers", view: "drivers" }, op: { op: "remove_driver_file", filename: f } }))),
    check("keypad_buttons", "Keypad buttons", "warn", "Every keypad button does something.", "", []),
  ];
}

export function handover(path: Path, unused: string[], only: string[]): HandoverResult {
  const all = checks(path, unused).filter((c) => !only.length || only.includes(c.id));
  const overall: DoctorStatus = all.some((c) => c.status === "fail") ? "fail" : all.some((c) => c.status === "warn") ? "warn" : "pass";
  const found = all.reduce((n, c) => n + c.findings.length, 0);
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return {
    overall, checks: all, director: "Main House EA-5", project: "Main House", ran_at: d.toISOString(),
    report: {
      kind: "handover", title: "Project handover check", subject: "Main House",
      generated: `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`,
      branding: { dealer: null, contact: null, logo: null },
      facts: [
        { label: "Controller", value: "Main House EA-5" }, { label: "Result", value: WORD[overall] },
        { label: "Findings", value: String(found) },
        { label: "Checks passed", value: String(all.filter((c) => c.status === "pass").length) },
        { label: "Not checked", value: "0" },
      ],
      sections: [
        { title: "Checks", intro: "What is left to finish in the project before it is handed over. Each check only reads.", blocks: [{
          type: "table", id: "checks", title: "Checks", empty: "Nothing to list.",
          columns: [{ name: "Check", width: 3 }, { name: "Result", width: 2 }, { name: "What it found", width: 9 }],
          rows: all.map((c) => [c.title, WORD[c.status], c.summary]),
        }] },
        { title: "Findings", blocks: [{
          type: "table", id: "findings", title: "Findings", empty: "Nothing to finish.", group_by: 0,
          columns: [{ name: "Check", width: 3 }, { name: "Finding", width: 9 }, { name: "Where to fix it", width: 3 }],
          rows: all.flatMap((c) => c.findings.map((f) => [c.title, f.text, f.op ? "Delete it (approve the change)" : f.jump?.label ?? ""])),
        }] },
      ],
      notes: [],
    },
  };
}
