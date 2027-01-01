import assert from "node:assert/strict";
import type { AgentCatalog } from "../api/types.ts";
import { agentChoices } from "./agentChoices.ts";

const catalog: AgentCatalog = {
  agents: [
    { title: "Timer", kind: "timer", driver: "timer.c4i", id: null },
    { title: "Scheduler", kind: "scheduler", driver: "scheduler.c4i", id: 9 },
  ],
  driver_agents: [
    { title: "Timer", driver: "timer.c4z", from_library: false, id: null },
    { title: "Reports", driver: "reports.c4z", from_library: true, id: null },
    { title: "Web service", driver: "service.c4z", from_library: false, id: 78 },
  ],
};
const choices = agentChoices(catalog);
assert.deepEqual(choices.map((c) => c.label), ["Reports", "Timer", "Timer"]);
assert.equal(new Set(choices.map((c) => c.id)).size, 3);
assert.match(choices[0].detail, /Install from library/);
assert.deepEqual(choices.map((c) => c.change), [
  { op: "add_driver_agent", driver: "reports.c4z", name: "Reports", from_library: true },
  { op: "add_agent", kind: "timer", name: "Timer" },
  { op: "add_driver_agent", driver: "timer.c4z", name: "Timer", from_library: false },
]);
assert.deepEqual(agentChoices({ agents: catalog.agents, driver_error: "offline" }), [choices[1]]);
assert.deepEqual(agentChoices({ agents: [] }), []);
console.log("Agent picker checks passed.");
