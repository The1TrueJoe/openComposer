/** Room › Navigator tools beyond the show/hide switches: a menu's display order, copying the
 *  room's menus to other rooms (Composer's "Apply To"), favorites, Custom Buttons menus and
 *  Refresh Navigators.
 *
 *  A menu's order and Custom Buttons menus are sent as Composer sends them. Favorites can be
 *  arranged here, but Composer has no per-room favorites edit (navigators save their own) and
 *  how one room's list is stored isn't known, so the backend refuses that op and its Save stays
 *  off (`SENDABLE`). What Composer does do for every room (add experience favorites, clear a
 *  user's, reset them all) is under "Every room". */

import * as Dialog from "@radix-ui/react-dialog";
import { ArrowDown, ArrowUp, Copy, LayoutPanelTop, RefreshCw, Star, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, type Outcome, type ButtonMenu, type CopyOutcome, type CustomButtonMenu, type FavoriteRef, type ItemDetail, type NavigatorMenu, type RoomNavigator, type TreeNode } from "../../api";
import { useDialog } from "../../components/Dialogs";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";

/** Which of these writes the backend sends. */
const SENDABLE = { order: true, favorites: false, buttons: true } as const;
const NOT_YET = "openComposer can't send one room's list: Composer has no per-room edit (the navigators save their own) and how a room's list is stored isn't known. Use “Every room” below.";

function Frame({ title, open, onOpenChange, children, wide }: {
  title: string; open: boolean; onOpenChange: (open: boolean) => void; children: React.ReactNode; wide?: boolean;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className={cx("dlg", "navtool", wide && "wide")} aria-describedby={undefined}>
          <div className="navtool-head">
            <Dialog.Title className="dlg-title">{title}</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></Dialog.Close>
          </div>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Up and down buttons for row `i` of `n`. */
function Move({ i, n, label, move, disabled }: { i: number; n: number; label: string; move: (from: number, to: number) => void; disabled?: boolean }) {
  return (
    <span className="navtool-move">
      <button type="button" className="icon-btn" disabled={disabled || i === 0} onClick={() => move(i, i - 1)} aria-label={`Move ${label} up`}><ArrowUp size={13} strokeWidth={2} /></button>
      <button type="button" className="icon-btn" disabled={disabled || i === n - 1} onClick={() => move(i, i + 1)} aria-label={`Move ${label} down`}><ArrowDown size={13} strokeWidth={2} /></button>
    </span>
  );
}

const moved = <T,>(xs: T[], from: number, to: number) => {
  const next = [...xs];
  const [x] = next.splice(from, 1);
  next.splice(to, 0, x);
  return next;
};

function NotYet({ what }: { what: string }) {
  return <p className="navtab-note"><span>{what} can be arranged here, but {NOT_YET}</span></p>;
}

// ---- a menu's order ----------------------------------------------------------------------------

/** The order a menu lists its devices in, hidden ones included (they keep their place). */
export function MenuOrderDialog({ room, menu, shell, open, onOpenChange }: {
  room: ItemDetail; menu: NavigatorMenu; shell: Shell; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const [rows, setRows] = useState(menu.entries);
  useEffect(() => { if (open) setRows(menu.entries); }, [open, menu]);
  const changed = rows.some((e, i) => e.id !== menu.entries[i]?.id);
  const save = async () => {
    const o = await shell.propose([{ op: "set_room_menu_order", room: room.id, list: menu.list, devices: rows.map((e) => e.id) }]);
    if (o?.status === "applied") onOpenChange(false);
  };
  return (
    <Frame title={`Order of ${menu.label} in ${room.name}`} open={open} onOpenChange={onOpenChange}>
      <p className="dlg-desc">Navigators list the menu top to bottom. Hidden devices go after the shown ones.</p>
      {!SENDABLE.order && <NotYet what="The order" />}
      <ol className="navtool-list">
        {rows.map((e, i) => (
          <li key={e.id} className={cx("navtool-row", e.hidden && "off")}>
            <span className="navtool-pos">{i + 1}</span>
            <span className="navtool-text"><b>{e.name}</b>{e.room_id !== room.id && e.room && <small>{e.room}</small>}</span>
            {e.hidden && <span className="tag">hidden</span>}
            <Move i={i} n={rows.length} label={e.name} move={(f, t) => setRows((r) => moved(r, f, t))} />
          </li>
        ))}
      </ol>
      <div className="dlg-row">
        <button type="button" className="act" disabled={!changed} onClick={() => setRows(menu.entries)}>Reset</button>
        <span className="grow" />
        <Dialog.Close asChild><button type="button" className="act">Cancel</button></Dialog.Close>
        <button type="button" className="act primary" disabled={!shell.writable || !changed || !SENDABLE.order} title={SENDABLE.order ? undefined : NOT_YET} onClick={() => void save()}>Save order</button>
      </div>
    </Frame>
  );
}

// ---- Apply To ----------------------------------------------------------------------------------

/** Floors (and the rooms on them) as the tree has them. */
function floorsOf(tree: TreeNode | null | undefined): { floor: TreeNode; rooms: TreeNode[] }[] {
  const out: { floor: TreeNode; rooms: TreeNode[] }[] = [];
  const walk = (n: TreeNode) => {
    const rooms = n.children.filter((c) => c.kind === "room");
    if (rooms.length) out.push({ floor: n, rooms });
    n.children.filter((c) => c.kind !== "room").forEach(walk);
  };
  if (tree) walk(tree);
  return out;
}

/** Copy this room's menus to other rooms in one approval: each device both rooms list takes this
 *  room's shown or hidden setting. */
export function ApplyToDialog({ room, nav, shell, open, onOpenChange }: {
  room: ItemDetail; nav: RoomNavigator; shell: Shell; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const tree = useLoad(() => (open ? api.tree() : Promise.resolve(null)), [open, shell.rev]);
  const menus = nav.menus.filter((m) => m.entries.length);
  const [lists, setLists] = useState<Set<string>>(new Set());
  const [rooms, setRooms] = useState<Set<number>>(new Set());
  const [order, setOrder] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (open) { setLists(new Set(menus.map((m) => m.list))); setRooms(new Set()); setOrder(false); } }, [open, nav]);
  const floors = useMemo(() => floorsOf(tree.data?.tree).map((f) => ({ ...f, rooms: f.rooms.filter((r) => r.id !== room.id) })).filter((f) => f.rooms.length), [tree.data, room.id]);
  const toggle = <T,>(set: Set<T>, xs: T[], on: boolean) => { const next = new Set(set); xs.forEach((x) => (on ? next.add(x) : next.delete(x))); return next; };
  const all = floors.flatMap((f) => f.rooms.map((r) => r.id));

  const apply = async () => {
    setBusy(true);
    const o = (await shell.settle(api.copyRoomNavigator(room.id, [...rooms], lists.size === menus.length ? [] : [...lists], order))) as CopyOutcome | null;
    setBusy(false);
    if (o?.skipped?.length) toast.message(`Not copied to ${o.skipped.map((s) => s.name).join(", ")}: Director hasn't stored menus for ${o.skipped.length === 1 ? "it" : "them"} yet.`);
    if (o && (o.status === "applied" || o.status === "unchanged")) onOpenChange(false);
  };

  return (
    <Frame title={`Apply ${room.name}'s menus to other rooms`} open={open} onOpenChange={onOpenChange} wide>
      <p className="dlg-desc">Each device both rooms list is shown or hidden there as it is here. Devices only the other room lists keep their setting.</p>
      <div className="navtool-cols">
        <section>
          <div className="navtool-sub">Menus</div>
          {menus.map((m) => (
            <label key={m.list} className="navtool-check">
              <input type="checkbox" checked={lists.has(m.list)} onChange={(e) => setLists((s) => toggle(s, [m.list], e.target.checked))} />{m.label}
            </label>
          ))}
          <label className={cx("navtool-check", !SENDABLE.order && "disabled")} title={SENDABLE.order ? undefined : NOT_YET}>
            <input type="checkbox" checked={order} disabled={!SENDABLE.order} onChange={(e) => setOrder(e.target.checked)} />Display order too
          </label>
        </section>
        <section>
          <div className="navtool-sub">
            Rooms<span className="grow" />
            {all.length > 0 && <button type="button" className="link small" onClick={() => setRooms(rooms.size === all.length ? new Set() : new Set(all))}>{rooms.size === all.length ? "None" : "All"}</button>}
          </div>
          {!tree.data ? (tree.error ? <Failure error={tree.error} retry={tree.reload} /> : <Loading what="Reading the rooms" />) : floors.length === 0 ? <p className="dim small">There are no other rooms.</p> : (
            floors.map(({ floor, rooms: rs }) => {
              const ids = rs.map((r) => r.id), every = ids.every((i) => rooms.has(i));
              return (
                <div key={floor.id} className="navtool-floor">
                  <label className="navtool-check strong">
                    <input type="checkbox" checked={every} ref={(el) => { if (el) el.indeterminate = !every && ids.some((i) => rooms.has(i)); }}
                           onChange={(e) => setRooms((s) => toggle(s, ids, e.target.checked))} />{floor.name}
                  </label>
                  {rs.map((r) => (
                    <label key={r.id} className="navtool-check indent">
                      <input type="checkbox" checked={rooms.has(r.id)} onChange={(e) => setRooms((s) => toggle(s, [r.id], e.target.checked))} />{r.name}
                    </label>
                  ))}
                </div>
              );
            })
          )}
        </section>
      </div>
      <div className="dlg-row">
        <Dialog.Close asChild><button type="button" className="act">Cancel</button></Dialog.Close>
        <button type="button" className="act primary" disabled={!shell.writable || busy || !rooms.size || !lists.size} onClick={() => void apply()}>
          {busy ? "Applying…" : rooms.size ? `Apply to ${rooms.size} room${rooms.size === 1 ? "" : "s"}` : "Apply"}
        </button>
      </div>
    </Frame>
  );
}

// ---- favorites ---------------------------------------------------------------------------------

/** What UPDATE_FAVORITES can add, as the agent names them, with their labels. */
const EXPERIENCES: [string, string][] = [
  ["watch", "Watch"], ["listen", "Listen"], ["lights", "Lights"], ["comfort", "Comfort"], ["shades", "Shades"], ["security", "Security"],
  ["intercom", "Intercom"], ["wakeup", "Wake up"], ["goodnight", "Good night"], ["history", "History"], ["services", "Services"], ["custom_buttons", "Custom buttons"],
];

/** Composer's favorites actions for every room: add experience favorites, clear one user's, reset them all. */
function EveryRoomFavorites({ shell, users, done }: { shell: Shell; users: string[]; done: () => void }) {
  const { confirm } = useDialog();
  const [picked, setPicked] = useState<Set<string>>(() => new Set(["watch", "listen", "lights"]));
  const [user, setUser] = useState("primaryuser");
  const [busy, setBusy] = useState(false);
  const who = useMemo(() => [...new Set(["primaryuser", ...users])], [users]);
  const run = async (p: () => Promise<Outcome>) => {
    setBusy(true);
    const o = await shell.settle(p());
    setBusy(false);
    if (o?.status === "applied") done();
  };
  const add = () => {
    // Every one checked: no filter, as Composer sends it.
    const list = picked.size === EXPERIENCES.length ? [] : EXPERIENCES.map(([k]) => k).filter((k) => picked.has(k));
    void run(() => api.updateFavorites(list));
  };
  const clearUser = async () => {
    const ok = await confirm({
      title: `Clear ${user === "primaryuser" ? "the default user's" : `“${user}”'s`} favorites?`,
      description: "Their favorites go from every room. This can't be undone, and no restore point covers it.",
      confirmLabel: "Clear favorites", danger: true,
    });
    if (ok) void run(() => api.clearUserFavorites(user));
  };
  const reset = async () => {
    const ok = await confirm({
      title: "Reset every user's favorites?",
      description: "Every user's favorites are cleared in every room, and each room's navigator icons go back to their defaults. This can't be undone, and no restore point covers it.",
      confirmLabel: "Reset favorites", danger: true,
    });
    if (ok) void run(() => api.resetFavorites());
  };
  const why = shell.writable ? undefined : `${shell.director?.name ?? "This Director"} is read-only`;
  return (
    <fieldset className="navtool-form">
      <legend>Every room</legend>
      <span className="navtool-sub">Add experience favorites to the rooms they apply to</span>
      <div className="navtool-grid">
        {EXPERIENCES.map(([k, label]) => (
          <label key={k} className="navtool-check">
            <input type="checkbox" checked={picked.has(k)} onChange={() => setPicked((p) => { const n = new Set(p); if (n.has(k)) n.delete(k); else n.add(k); return n; })} />{label}
          </label>
        ))}
      </div>
      <div className="dlg-row">
        <button type="button" className="act small quiet" onClick={() => setPicked(new Set(picked.size === EXPERIENCES.length ? [] : EXPERIENCES.map(([k]) => k)))}>
          {picked.size === EXPERIENCES.length ? "Select none" : "Select all"}</button>
        <button type="button" className="act" disabled={!!why || busy || picked.size === 0} title={why} onClick={add}>Add to every room</button>
      </div>
      <div className="navtool-add">
        <select value={user} onChange={(e) => setUser(e.target.value)} aria-label="User whose favorites to clear">
          {who.map((u) => <option key={u} value={u}>{u === "primaryuser" ? "Default user (primaryuser)" : u}</option>)}
        </select>
        <button type="button" className="act danger" disabled={!!why || busy} title={why} onClick={() => void clearUser()}>Clear their favorites…</button>
      </div>
      <div className="dlg-row">
        <span className="dim small grow">Clears every user's favorites and resets each room's icons. Can't be undone.</span>
        <button type="button" className="act danger" disabled={!!why || busy} title={why} onClick={() => void reset()}>Reset all favorites…</button>
      </div>
    </fieldset>
  );
}

// The menus the controller names on a device favorite.
const FAVORITE_MENUS = new Set(["watch", "listen", "security"]);
/** Just what an op carries. */
const ref = (f: FavoriteRef): FavoriteRef => ({ id: f.id, room: f.room, path: f.path, ...(f.menu ? { menu: f.menu } : {}) });
const menuOf = (label: string) => (FAVORITE_MENUS.has(label.toLowerCase()) ? { menu: label.toLowerCase() } : {});

/** A room's favorites, in order, with its shown devices to add. Kept per room on the controller. */
export function FavoritesDialog({ room, nav, shell, open, onOpenChange }: {
  room: ItemDetail; nav: RoomNavigator; shell: Shell; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const favs = useLoad(() => (open ? api.favorites(room.id) : Promise.resolve(null)), [open, room.id, shell.rev]);
  const read: FavoriteRef[] = useMemo(() => favs.data?.favorites.map(ref) ?? [], [favs.data]);
  const [rows, setRows] = useState<(FavoriteRef & { name: string })[]>([]);
  const [add, setAdd] = useState("");
  useEffect(() => setRows(favs.data?.favorites.map((f) => ({ ...ref(f), name: f.name })) ?? []), [favs.data]);
  const changed = rows.length !== read.length || rows.some((f, i) => f.path !== read[i].path);
  // This room's shown devices, as device favorites in the menu they are shown in.
  const offer = useMemo(() => {
    const seen = new Set<number>();
    return nav.menus.flatMap((m) => m.entries.filter((e) => !e.hidden && !seen.has(e.id) && seen.add(e.id))
      .map((e) => ({ id: "", room: room.id, path: `/v1/rooms/${room.id}/items/${e.id}`, ...menuOf(m.label), name: e.name })))
      .filter((f) => !rows.some((r) => r.path === f.path));
  }, [nav, room.id, rows]);
  const save = async () => {
    const o = await shell.propose([{ op: "set_favorites", room: room.id, favorites: rows.map(ref), before: read }]);
    if (o?.status === "applied") onOpenChange(false);
  };

  return (
    <Frame title="Favorites" open={open} onOpenChange={onOpenChange}>
      <p className="dlg-desc">What {room.name}'s touch screens and apps pin, in order: devices, menus, wake up and good night, lighting scenes.</p>
      {!SENDABLE.favorites && <p className="navtab-note"><span>This room's list is shown as the controller keeps it. {NOT_YET}</span></p>}
      {!favs.data ? (favs.error ? <Failure error={favs.error} retry={favs.reload} /> : <Loading what="Reading the favorites" />) : (
        <>
          {rows.length === 0 ? <p className="dim small">No favorites yet.</p> : (
            <ol className="navtool-list">
              {rows.map((f, i) => (
                <li key={f.path} className="navtool-row">
                  <Star size={13} strokeWidth={2} className="navtool-star" />
                  <span className="navtool-text"><b>{f.name || f.path}</b><small>{f.menu ?? f.path}</small></span>
                  {SENDABLE.favorites && <>
                    <Move i={i} n={rows.length} label={f.name || f.path} move={(a, b) => setRows((r) => moved(r, a, b))} />
                    <button type="button" className="icon-btn" onClick={() => setRows((r) => r.filter((_, j) => j !== i))} aria-label={`Remove ${f.name || f.path}`}><Trash2 size={13} strokeWidth={2} /></button>
                  </>}
                </li>
              ))}
            </ol>
          )}
          {offer.length > 0 && SENDABLE.favorites && (
            <div className="navtool-add">
              <select value={add} onChange={(e) => setAdd(e.target.value)} aria-label={`A device in ${room.name} to add`}>
                <option value="">Add from {room.name}…</option>
                {offer.map((f) => <option key={f.path} value={f.path}>{f.name}</option>)}
              </select>
              <button type="button" className="act" disabled={!add} onClick={() => { const f = offer.find((x) => x.path === add); if (f) setRows((r) => [...r, f]); setAdd(""); }}>Add</button>
            </div>
          )}
        </>
      )}
      <EveryRoomFavorites shell={shell} users={favs.data?.users ?? []} done={favs.reload} />
      <div className="dlg-row">
        <Dialog.Close asChild><button type="button" className="act">Close</button></Dialog.Close>
        {SENDABLE.favorites && <button type="button" className="act primary" disabled={!shell.writable || !changed} onClick={() => void save()}>Save favorites</button>}
      </div>
    </Frame>
  );
}

// ---- Custom Buttons ----------------------------------------------------------------------------

const blankMenu = (room: number | null, n: number): ButtonMenu => ({ room, name: "", buttons: Array.from({ length: n }, () => "") });

/** The Custom Buttons agent's menus for this room and every room, and a new one to add. */
export function CustomButtonsDialog({ room, shell, open, onOpenChange }: {
  room: ItemDetail; shell: Shell; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const cb = useLoad(() => (open ? api.customButtons() : Promise.resolve(null)), [open, shell.rev]);
  const dialog = useDialog();
  const max = cb.data?.limits.buttons ?? 6;
  const [draft, setDraft] = useState<ButtonMenu>(blankMenu(room.id, max));
  const [editing, setEditing] = useState<CustomButtonMenu | null>(null);
  useEffect(() => { if (open) { setDraft(blankMenu(room.id, max)); setEditing(null); } }, [open, room.id, max]);
  const agent = cb.data?.agent ?? null;
  const here = (cb.data?.menus ?? []).filter((m) => m.room == null || m.room === room.id);
  const nameMax = cb.data?.limits.name ?? 30;
  const valid = draft.name.trim() !== "" && draft.buttons.some((b) => b.trim());
  const menu = { ...draft, name: draft.name.trim(), buttons: draft.buttons.map((b) => b.trim()) };

  const save = async () => {
    if (!agent) return;
    const op = editing
      ? { op: "modify_button_menu" as const, agent: agent.id, room: editing.room, name: editing.name, menu }
      : { op: "add_button_menu" as const, agent: agent.id, menu };
    const o = await shell.propose([op]);
    if (o?.status === "applied") { setDraft(blankMenu(room.id, max)); setEditing(null); cb.reload(); }
  };
  const remove = async (m: ButtonMenu) => {
    if (!agent) return;
    if (!(await dialog.confirm({ title: `Remove “${m.name}”?`, description: "Programming on its buttons goes with it.", confirmLabel: "Remove", danger: true }))) return;
    const o = await shell.propose([{ op: "remove_button_menu", agent: agent.id, room: m.room, name: m.name }]);
    if (o?.status === "applied") cb.reload();
  };

  return (
    <Frame title={`Custom buttons in ${room.name}`} open={open} onOpenChange={onOpenChange}>
      <p className="dlg-desc">Menus of up to {max} buttons navigators open from the room menu, up to {cb.data?.limits.menus ?? 4} per room. Each button has a Press and a Release event on the agent for programming.</p>
      {!cb.data ? (cb.error ? <Failure error={cb.error} retry={cb.reload} /> : <Loading what="Reading the Custom Buttons agent" />) : !agent ? (
        <p className="navtab-note"><span>This project has no Custom Buttons agent. Add it from the Agents list first.</span></p>
      ) : (
        <>
          {!cb.data.readable && <p className="navtab-note"><span>{agent.name}'s menus couldn't be read, so the ones it has aren't listed here.</span></p>}
          {here.length > 0 && (
            <ul className="navtool-list">
              {here.map((m) => (
                <li key={`${m.room}:${m.name}`} className="navtool-row">
                  <LayoutPanelTop size={13} strokeWidth={2} />
                  <span className="navtool-text"><b>{m.name}</b><small>{m.room == null ? "Every room" : room.name} · {m.events.map((b) => b.name).join(", ")}</small></span>
                  {m.events.length > 0 && <button type="button" className="link small" title="Program what a button does when pressed"
                    onClick={() => shell.program({ device: agent.id, event: m.events[0].press_event })}>Program</button>}
                  <button type="button" className="link small" onClick={() => { setEditing(m); setDraft({ ...m, buttons: Array.from({ length: max }, (_, i) => m.buttons[i] ?? "") }); }}>Edit</button>
                  <button type="button" className="icon-btn" disabled={!shell.writable || !SENDABLE.buttons} onClick={() => void remove(m)} aria-label={`Remove ${m.name}`}><Trash2 size={13} strokeWidth={2} /></button>
                </li>
              ))}
            </ul>
          )}
          <fieldset className="navtool-form">
            <legend>{editing ? `Change “${editing.name}”` : "New menu"}</legend>
            <label>Name<input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="Driveway" maxLength={nameMax} /></label>
            <div className="navtool-scope" role="radiogroup" aria-label="Where it shows">
              <label className="navtool-check"><input type="radio" checked={draft.room != null} disabled={!!editing} onChange={() => setDraft({ ...draft, room: room.id })} />{room.name}</label>
              <label className="navtool-check"><input type="radio" checked={draft.room == null} disabled={!!editing} onChange={() => setDraft({ ...draft, room: null })} />Every room</label>
            </div>
            <div className="navtool-buttons">
              {draft.buttons.map((b, i) => (
                <input key={i} value={b} onChange={(e) => setDraft({ ...draft, buttons: draft.buttons.map((x, j) => (j === i ? e.target.value : x)) })}
                       placeholder={`Button ${i + 1}`} aria-label={`Button ${i + 1}`} maxLength={30} />
              ))}
            </div>
          </fieldset>
        </>
      )}
      <div className="dlg-row">
        {editing && <button type="button" className="act" onClick={() => { setEditing(null); setDraft(blankMenu(room.id, max)); }}>New menu instead</button>}
        <span className="grow" />
        <Dialog.Close asChild><button type="button" className="act">Close</button></Dialog.Close>
        <button type="button" className="act primary" disabled={!agent || !shell.writable || !valid || !SENDABLE.buttons} title={SENDABLE.buttons ? undefined : NOT_YET} onClick={() => void save()}>
          {editing ? "Save menu" : "Add menu"}
        </button>
      </div>
    </Frame>
  );
}

// ---- the tools row -----------------------------------------------------------------------------

/** Under the room's menus: Apply To, favorites, Custom Buttons and Refresh Navigators. */
export function NavigatorTools({ room, nav, shell }: { room: ItemDetail; nav: RoomNavigator; shell: Shell }) {
  const [open, setOpen] = useState<"apply" | "favorites" | "buttons" | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const set = (k: typeof open) => (o: boolean) => setOpen(o ? k : null);
  const refresh = async () => {
    setRefreshing(true);
    await shell.settle(api.refreshNavigators());
    setRefreshing(false);
  };
  return (
    <div className="navtab-tools">
      <button type="button" className="navtab-tool" onClick={() => setOpen("apply")} title={`Copy ${room.name}'s menus to other rooms`}><Copy size={13} strokeWidth={2} />Apply to rooms…</button>
      <button type="button" className="navtab-tool" onClick={() => setOpen("favorites")}><Star size={13} strokeWidth={2} />Favorites…</button>
      <button type="button" className="navtab-tool" onClick={() => setOpen("buttons")}><LayoutPanelTop size={13} strokeWidth={2} />Custom buttons…</button>
      <button type="button" className="navtab-tool" disabled={!shell.writable || refreshing} onClick={() => void refresh()}
              title="Have every touch screen, remote, on-screen menu and app load its settings again, so changes show at once">
        <RefreshCw size={13} strokeWidth={2} className={cx(refreshing && "navtab-spin")} />{refreshing ? "Refreshing…" : "Refresh navigators"}
      </button>
      <ApplyToDialog room={room} nav={nav} shell={shell} open={open === "apply"} onOpenChange={set("apply")} />
      <FavoritesDialog room={room} nav={nav} shell={shell} open={open === "favorites"} onOpenChange={set("favorites")} />
      <CustomButtonsDialog room={room} shell={shell} open={open === "buttons"} onOpenChange={set("buttons")} />
    </div>
  );
}
