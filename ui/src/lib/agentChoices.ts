/** Turn the agent catalog into project additions. Titles can repeat across packages. */
import type { AgentCatalog, ControllerDriver, LibraryDriver, Op } from "../api/types.ts";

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
  for (const { title, driver, from_library, source, id } of catalog.driver_agents ?? []) {
    const origin = source === "composer" ? "Install from Composer folder" : from_library ? "Install from library" : "On controller";
    if (id == null) choices.push({
      id: `package:${driver}`, label: title,
      detail: `${origin} · ${driver}`,
      change: { op: "add_driver_agent", driver, name: title, from_library },
    });
  }
  return choices.sort((a, b) => a.label.localeCompare(b.label) || a.id.localeCompare(b.id));
}

/** Reserve names through online search and discovery as well as the local pickers.
 *  An installed package takes precedence over one in the library. */
export function roomDrivers<T extends Pick<LibraryDriver, "filename" | "is_agent">>(controller: ControllerDriver[], library: T[]) {
  const agents = new Set(library.filter((d) => d.is_agent).map((d) => d.filename.toLowerCase()));
  for (const d of controller) {
    const file = d.filename.toLowerCase();
    if (d.isAgent) agents.add(file);
    else agents.delete(file);
  }
  return {
    agents,
    controller: controller.filter((d) => !agents.has(d.filename.toLowerCase())),
    library: library.filter((d) => !d.is_agent && !agents.has(d.filename.toLowerCase())),
  };
}

/** Refresh the library after any successful import. Only room drivers can be selected here. */
export function importedDrivers(files: Pick<LibraryDriver, "filename" | "is_agent">[]) {
  const latest = new Map(files.map((d) => [d.filename.toLowerCase(), d]));
  return { changed: latest.size > 0, rooms: [...latest.values()].filter((d) => !d.is_agent).map((d) => d.filename) };
}
