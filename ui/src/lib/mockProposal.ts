// The browser preview's stand-in for reading a proposal PDF: one invented quote, already
// matched against the preview's driver list. Not a parser; the real one is crates/c4-proposal.

import type { PlanDriver, PlanItem, PlanKind, PlanSummary, ProposalPlan } from "../api/types";

const pick = (filename: string, name: string, manufacturer: string, model: string, score: number, reason: string, install = false): PlanDriver =>
  ({ filename, name, manufacturer, model, source: install ? "control4" : "library", install_from: install ? "online" : null, score, reason });

let n = 0;
function item(name: string, manufacturer: string, model: string, kind: PlanKind, o: Partial<PlanItem> = {}): PlanItem {
  const driver = o.driver ?? null;
  return {
    id: `i${++n}`, name, manufacturer, model, description: o.description ?? "", quantity: o.quantity ?? 1, kind, buttons: o.buttons ?? null,
    driver, candidates: o.candidates ?? (driver ? [driver] : []), confidence: o.confidence ?? (driver ? "high" : "none"),
    skip: o.skip ?? false, page: o.page ?? 1, line: o.line ?? `${manufacturer} ${model} ${o.description ?? ""}`.trim(),
  };
}

export function mockProposalPlan(source: string): PlanSummary {
  n = 0;
  const sony = pick("sony_bravia_ip.c4z", "Sony BRAVIA IP", "Sony", "BRAVIA XR (2021+)", 0.85, "model family XBR, same maker");
  const denon = pick("denon_avr_x3800h.c4z", "Denon AVR-X3800H", "Denon", "AVR-X3800H", 1.4, "model AVR-X3800H listed by the driver");
  const anthem = pick("anthem_mrx1140.c4z", "Anthem MRX", "Anthem", "MRX 540/740/1140", 0.4, "a receiver, other maker");
  const apple = pick("apple_tv_ip.c4z", "Apple TV (IP)", "Apple", "Apple TV 4K", 0.95, "model Apple TV 4K in the driver's name", true);
  const ecobee = pick("ecobee_thermostat.c4z", "ecobee Thermostat", "ecobee", "Smart Thermostat Premium", 0.55, "same maker, a thermostat", true);
  const lg = pick("lg_webos_tv.c4z", "LG webOS TV", "LG", "OLED C3/G3/C4 series", 0.4, "same maker, a TV");
  const plan: ProposalPlan = {
    source, read_by: "tables",
    rooms: [
      { name: "Living Room", items: [
        item("Sony TV", "Sony", "XBR-65X900H", "tv", { description: "65in 4K LED TV", driver: sony, candidates: [sony, lg] }),
        item("Denon Receiver", "Denon", "AVR-X3800H", "receiver", { description: "9.4 channel AV receiver", driver: denon, candidates: [denon, anthem] }),
        item("Apple TV 4K", "Apple", "MXH02LL/A", "video_source", { description: "Apple TV 4K", driver: apple }),
        item("Triad Speakers", "Triad", "InWall Bronze LCR", "speaker", { description: "in-wall speakers", quantity: 3, skip: true }),
        item("Wall mount", "", "", "passive", { description: "Full-motion wall mount", skip: true }),
      ] },
      { name: "Kitchen", items: [
        item("6-button keypad", "Control4", "C4-KD120", "keypad", { description: "Keypad Dimmer, 6 buttons", quantity: 2, buttons: 6,
          driver: pick("control4_dimmer_gen3.c4i", "Dimmer (Gen 3)", "Control4", "C4-DIM-Gen3", 0.4, "same maker, lighting"), confidence: "low" }),
        item("ecobee Thermostat", "ecobee", "EB-STATE6-01", "thermostat", { description: "Smart thermostat", driver: ecobee, confidence: "medium" }),
        item("In-ceiling Speakers", "Episode", "ES-500-IC-6", "speaker", { description: "6.5in in-ceiling, pair", quantity: 2, skip: true }),
      ] },
      { name: "Equipment Rack", items: [
        item("Controller", "Control4", "C4-CORE3", "controller", { description: "CORE 3 controller", skip: true }),
        item("Audio Matrix Amplifier", "Triad", "TS-PAMP8-100", "amplifier", { description: "8-zone amplifier" }),
        item("WattBox Power", "WattBox", "WB-800-IPVM-12", "power", { description: "IP power conditioner" }),
      ] },
    ],
    connections: [
      { id: "c1", kind: "video", from: "i3", from_unit: 1, to: "i2", to_unit: 1, room: null, output: null, label: "Apple TV 4K to Denon Receiver",
        reason: "a source and the receiver in Living Room", accepted: false },
      { id: "c2", kind: "video", from: "i2", from_unit: 1, to: "i1", to_unit: 1, room: null, output: null, label: "Denon Receiver to Sony TV",
        reason: "the receiver feeds the room's display", accepted: false },
      { id: "c3", kind: "zone", from: "i10", from_unit: 1, to: null, to_unit: 1, room: "Kitchen", output: 1, label: "Audio Matrix Amplifier output 1 to Kitchen",
        reason: "Kitchen has speakers and no receiver or amplifier of its own", accepted: false },
    ],
    notes: [
      "The controller (C4-CORE3) isn't added: it's the controller this project runs on.",
      "2 items have no driver yet: pick one from the list or search for one.",
    ],
  };
  return summarize(plan);
}

export function summarize(plan: ProposalPlan): PlanSummary {
  const all = plan.rooms.flatMap((r) => r.items);
  return { plan, rooms: plan.rooms.length, items: all.length,
    loadable: all.filter((i) => !i.skip && i.driver).length, unmatched: all.filter((i) => !i.skip && !i.driver).length };
}
