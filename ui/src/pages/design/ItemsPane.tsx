import { FileUp } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import type { AddDriverArgs } from "../../api";
import type { Indexed } from "../../lib/project";
import { Tip } from "../../components/Dialogs";
import { Tabs } from "../../components/controls";
import { useDropFiles } from "../../lib/drop";
import type { Shell } from "../../lib/shell";
import { cx } from "../../lib/ui";
import type { Room } from "./AddToRoom";
import { Discovered } from "./Discovered";
import { DriverSearch, type Query } from "./DriverSearch";
import { importDriverFiles, pickDriverFiles, useAddDriver, useDriverSources } from "./driverSources";
import { isDriverFile } from "./drivers";
import { Locations } from "./Locations";
import { MyDrivers } from "./MyDrivers";

/** What "Add to room…" is handed: a driver file, and what to call the device by default. */
export interface AddTarget {
  filename: string;
  name: string;
  manufacturer: string;
  model: string;
  /** Where to install the file from when nothing at hand has it (a registry-only driver). */
  from?: string | null;
}

/** Ask where, then propose the add (and the install and identify it needs) as one card. */
export type Add = (d: AddTarget, opts?: {
  name?: string;
  identify?: AddDriverArgs["identify"];
  /** The device's IP, to say which one it will be identified as. */
  at?: string;
}) => Promise<void>;

type Tab = "locations" | "discovered" | "drivers" | "search";

const TABS: { id: Tab; label: string }[] = [
  { id: "locations", label: "Locations" },
  { id: "discovered", label: "Discovered" },
  { id: "drivers", label: "My Drivers" },
  { id: "search", label: "Search" },
];

/** Design's right pane, Composer's Items: location templates to add rooms with, devices on the
 *  network that aren't in the project yet, the drivers at hand (installed on the controller or
 *  in the library on this computer) by category, and a search that adds Control4's online
 *  database. Adding a driver installs the file first when it's needed (the backend fetches it
 *  from wherever it is). */
export function ItemsPane({ shell, idx, sel, room, rooms, focus, onAdded }: {
  shell: Shell;
  idx: Map<number, Indexed>;
  /** The tree's selection: where new rooms go by default. */
  sel: number | null;
  /** The room the selection is in: the default for "Add to room…". */
  room: { id: number; name: string } | null;
  rooms: Room[];
  /** Changes when something outside ("Add device" on a room) wants the driver search. */
  focus: number;
  onAdded: (id: number) => void;
}) {
  const [tab, setTab] = useState<Tab>(() => {
    try { return (localStorage.getItem("oc.items.tab") as Tab | null) ?? "discovered"; } catch { return "discovered"; }
  });
  useEffect(() => { try { localStorage.setItem("oc.items.tab", tab); } catch { /* not remembered */ } }, [tab]);
  const [query, setQuery] = useState<Query>({ text: "", type: null });
  const [picked, setPicked] = useState<string | null>(null);
  const [libRev, setLibRev] = useState(0);
  const { controller, local } = useDriverSources(shell, libRev);
  const { add, element } = useAddDriver(shell, rooms, room, onAdded);

  useEffect(() => { if (focus) setTab("search"); }, [focus]);

  /** Copy files into the library, then show them there. */
  const importPaths = useCallback(async (paths: string[]) => {
    const done = await importDriverFiles(paths);
    if (!done.changed) return;
    setLibRev((n) => n + 1);
    if (done.rooms.length) setTab("drivers");
    setPicked(done.rooms[0] ?? null);
  }, []);
  const pickAndImport = async (expect?: string) => importPaths(await pickDriverFiles(expect));

  const drop = useDropFiles(importPaths, isDriverFile);

  const searchFor = (type: string) => { setQuery({ text: "", type }); setPicked(null); setTab("search"); };

  return (
    <div ref={drop.ref} className={cx("add-pane", drop.over && "drop-over")} {...drop.handlers}>
      <Tabs className="detail-tabs items-tabs" value={tab} onChange={setTab} tabs={TABS}>
        <span className="spread" />
        <Tip text="Import driver files (.c4z, .c4i) into the library, or drop them here">
          <button className="icon-btn" aria-label="Import driver file" onClick={() => void pickAndImport()}><FileUp size={14} strokeWidth={1.8} /></button>
        </Tip>
      </Tabs>
      {tab === "locations" && <Locations shell={shell} idx={idx} sel={sel} onAdded={onAdded} />}
      {tab === "discovered" && <Discovered shell={shell} local={local} add={add} onFind={searchFor} />}
      {tab === "drivers" && (
        <MyDrivers shell={shell} local={local} controllerError={controller.error} loading={controller.loading && !controller.data}
                   picked={picked} onPick={setPicked} room={room} add={add} />
      )}
      {tab === "search" && (
        <DriverSearch shell={shell} local={local} controllerError={controller.error} query={query} onQuery={setQuery}
                      picked={picked} onPick={setPicked} room={room} add={add} focus={focus}
                      onImport={(filename) => pickAndImport(filename)} />
      )}
      {drop.over && <div className="drop-hint"><FileUp size={22} strokeWidth={1.5} />Drop .c4z or .c4i files to add them to the library</div>}
      {element}
    </div>
  );
}
