import assert from "node:assert/strict";
import type { AgentCatalog } from "../api/types.ts";
import { agentChoices, importedDrivers, roomDrivers } from "./agentChoices.ts";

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
const [folder] = agentChoices({ agents: [], driver_agents: [
  { title: "Activity", driver: "activity.c4z", source: "composer", from_library: true, id: null },
] });
assert.match(folder.detail, /Composer folder/);
const lamp = { filename: "lamp.c4z" };
const agent = { filename: "Service.c4z", is_agent: true };
const room = { filename: "service.c4z" };
assert.deepEqual(roomDrivers([{ filename: "SERVICE.c4z", isAgent: true }, lamp], [agent, room, lamp]), {
  agents: new Set(["service.c4z"]), controller: [lamp], library: [lamp],
});
assert.deepEqual(roomDrivers([], [agent, lamp]), { agents: new Set(["service.c4z"]), controller: [], library: [lamp] });
assert.deepEqual(roomDrivers([room], [agent]), { agents: new Set(), controller: [room], library: [] });
assert.deepEqual(importedDrivers([]), { changed: false, rooms: [] });
assert.deepEqual(importedDrivers([agent]), { changed: true, rooms: [] });
assert.deepEqual(importedDrivers([room, agent, lamp]), { changed: true, rooms: ["lamp.c4z"] });
assert.deepEqual(importedDrivers([agent, room]), { changed: true, rooms: ["service.c4z"] });
console.log("Agent picker checks passed.");
