/** The drivers at hand and adding one to a room, shared by Design's Items pane and the Drivers
 *  page (My drivers, Search): one way to list them and one "Add to room…". */

import { useCallback, useMemo } from "react";
import { toast } from "sonner";
import { api, errText, type LibraryDriver } from "../../api";
import { importedDrivers, roomDrivers } from "../../lib/agentChoices";
import { baseName, pickFiles } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { plural, useLoad } from "../../lib/ui";
import { useAddToRoom, type Room } from "./AddToRoom";
import { fromController, fromLibrary, isDriverFile, type Local } from "./drivers";
import type { Add } from "./ItemsPane";

/** The controller's drivers and the library's, read again when the project or `libRev` changes. */
export function useDriverSources(shell: Shell, libRev: number) {
  const controller = useLoad(() => api.controllerDrivers(), [shell.rev, shell.director?.id]);
  const library = useLoad(() => api.libraryDrivers(), [libRev]);
  const local: Local = useMemo(() => {
    const rooms = roomDrivers(controller.data?.drivers ?? [], library.data?.drivers ?? []);
    return { agents: rooms.agents, controller: controller.data ? rooms.controller.map(fromController) : null, library: rooms.library.map(fromLibrary) };
  }, [controller.data, library.data]);
  return { controller, local };
}

/** Ask which room and what name, then propose the add (and the install and identify it needs)
 *  as one approval. `element` is the dialog, to render once. */
export function useAddDriver(shell: Shell, rooms: Room[], room: { id: number; name: string } | null, onAdded: (id: number) => void) {
  const { ask, element } = useAddToRoom(rooms);
  const add: Add = useCallback(async (d, opts) => {
    const what = [d.manufacturer, d.model].filter(Boolean).join(" ") || d.name;
    const steps = [opts?.identify && `identified as the device at ${opts.at ?? opts.identify.address}`].filter(Boolean);
    const answer = await ask({
      title: `Add ${d.name}`,
      description: `${d.filename}${steps.length ? `, ${steps.join(", ")}` : ""}. If the controller doesn't have the file yet, installing it (from the library, another Director, Control4's database or the registry) is part of the same approval.`,
      name: opts?.name ?? d.name,
      room: room?.id ?? null,
    });
    if (!answer) return;
    const where = rooms.find((r) => r.id === answer.room)?.name ?? `room #${answer.room}`;
    const o = await shell.addDriver({ room: answer.room, filename: d.filename, name: answer.name, identify: opts?.identify, from: d.from ?? undefined, reason: `Add the ${what} to ${where}.` });
    const id = o?.status === "applied" ? o.created_item_ids[0] : undefined;
    if (id != null) onAdded(id);
  }, [ask, onAdded, room, rooms, shell]);
  return { add, element };
}

export async function importDriverFiles(paths: string[]) {
  const files = paths.filter(isDriverFile);
  if (!files.length) {
    if (paths.length) toast.error("Only driver files (.c4z or .c4i) can be imported.");
    return importedDrivers([]);
  }
  const done: LibraryDriver[] = [];
  for (const p of files) {
    try {
      const file = await api.importDriver(p);
      done.push(file);
      if (!file.is_agent) continue;
      if (file.has_agent_proxy && /\.c4z$/i.test(file.filename)) {
        toast.success(`${file.filename} is in the library. Check availability in Design by right-clicking the project and choosing Add agent…`);
      } else {
        toast.warning(`${file.filename} is in the library. Add agent requires a .c4z agent with a single self proxy.`);
      }
    } catch (e) {
      toast.error(`${baseName(p)}: ${errText(e)}`);
    }
  }
  const result = importedDrivers(done);
  const { rooms } = result;
  if (rooms.length) toast.success(rooms.length === 1 ? `${rooms[0]} is in the library` : `${plural(rooms.length, "driver file")} are in the library`);
  return result;
}

/** Ask for driver files: one named file (`expect`), or any number. */
export function pickDriverFiles(expect?: string): Promise<string[]> {
  return pickFiles({ title: expect ? `Choose ${expect}` : "Import driver files", extensions: ["c4z", "c4i"], multiple: !expect, expect });
}
