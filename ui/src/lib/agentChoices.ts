/** Turn the agent catalog into project additions. Titles can repeat across packages. */
import type { AgentCatalog, Op } from "../api/types.ts";

interface Choice {
  id: string;
  label: string;
  detail: string;
  change: Extract<Op, { op: "add_agent" | "add_driver_agent" }>;
}

export function agentChoices(catalog: AgentCatalog): Choice[] {
  const choices: Choice[] = [];
  for (const { kind, title, driver, id } of catalog.agents) {
    if (id == null) choices.push({
      id: `builtin:${kind}`, label: title, detail: `Built in · ${driver}`,
      change: { op: "add_agent", kind, name: title },
    });
  }
  for (const { title, driver, from_library, id } of catalog.driver_agents ?? []) {
    if (id == null) choices.push({
      id: `package:${driver}`, label: title,
      detail: `${from_library ? "Install from library" : "On controller"} · ${driver}`,
      change: { op: "add_driver_agent", driver, name: title, from_library },
    });
  }
  return choices.sort((a, b) => a.label.localeCompare(b.label) || a.id.localeCompare(b.id));
}
