/** The menu for one project item: the same commands from the tree and from the inspector's
 *  head (right-click, or its ⋮ button), from lib/itemCommands. */

import type { KindLabel } from "../../api";
import type { Runs } from "../../components/itemMenu";
import type { ItemCtx } from "../../lib/itemCommands";
import { parentKindFor } from "../../lib/project";
import { copy } from "../../lib/ui";
import type { ItemActions } from "./Inspector";
import { RemoteIcon } from "./RemoteControl";
import { TabletIcon } from "./TouchScreen";

interface Item { id: number; name: string; kind: KindLabel }

/** What only the Design page has, beside the item actions the inspector also gets. */
export interface TreeExtras {
  /** Rename many in this room (null: the whole project). */
  renameMany?: (room: number | null) => void;
  swap?: (id: number) => void;
  repoint?: (id: number) => void;
  addAgent?: () => void;
  proposal?: () => void;
  clear?: () => void;
}

const controllable = (k: KindLabel) => k === "device" || k === "proxy" || k === "room";

export function treeCtx(t: Item, writable: boolean): ItemCtx {
  return {
    writable, kind: t.kind, id: t.id, label: t.name,
    has: [controllable(t.kind) && "controllable", parentKindFor(t.kind) && "movable"].filter((x): x is string => !!x),
  };
}

/** `room`: the room the item is in (or is), for Rename many. */
export function treeRuns(t: Item, a: ItemActions & TreeExtras, room: number | null): Runs {
  const x = a.renameMany, s = a.swap, r = a.repoint;
  return {
    "tree:control": () => a.control(t.id),
    "tree:remote": () => a.remote(t.id),
    "tree:touch": () => a.touch(t.id),
    "tree:addAgent": a.addAgent,
    "tree:proposal": a.proposal,
    "tree:addRoom": () => a.addRoom(t.id),
    "tree:addDevice": () => a.addDevice(t.id),
    "tree:rename": () => a.rename(t.id, t.name),
    "tree:renameMany": x && (() => x(room)),
    "tree:copySettings": () => a.copySettings(t.id),
    "tree:swap": s && (() => s(t.id)),
    "tree:repoint": r && (() => r(t.id)),
    "tree:move": () => a.move(t.id, t.name, t.kind),
    "tree:copyName": () => void copy(t.name),
    "tree:copyId": () => void copy(String(t.id)),
    "tree:clear": a.clear,
    "tree:remove": () => a.remove(t.id, t.name, t.kind),
  };
}

export const TREE_ICONS = {
  "tree:remote": <RemoteIcon size={14} strokeWidth={1.8} />,
  "tree:touch": <TabletIcon size={14} />,
};
