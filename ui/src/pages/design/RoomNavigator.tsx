/** A room's navigators: what its touch screens, on-screen menu and the app list in each menu
 *  (Watch, Listen, Lights…), set per device from the room's own lists, beside a preview drawn
 *  the way a navigator draws the room, on the room's wallpaper. `NavigatorScreen` is also the
 *  live room remote in Room controls. */

import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowDownUp, Blinds, Cctv, ChevronLeft, ChevronRight, Disc3, EyeOff, Film, Headphones, Image as ImageIcon, ImagePlus, Info, LayoutGrid, Lightbulb, MonitorPlay, Radio, Search,
  ShieldCheck, Sparkles, Thermometer, ToggleRight, Trash2, Tv, Waves, X, type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, type ConnectionRow, type ItemDetail, type LiveMenus, type NavigatorEntry, type Op, type RoomNavigator, type RoomWallpaper, type SourceContentItem, type TreeNode, type WallpaperItem } from "../../api";
import { SourceArt } from "../../components/art";
import { Switch } from "../../components/controls";
import { DriverIcon } from "../../components/icons";
import { Failure, Loading } from "../../components/shell";
import { roomSources } from "../../lib/control";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { MenuOrderDialog, NavigatorTools } from "./NavigatorTools";

export const MENU_ICON: Record<string, LucideIcon> = {
  OrderedWatchList: MonitorPlay, OrderedListenList: Headphones, OrderedLightList: Lightbulb, OrderedLightSceneList: Sparkles,
  OrderedComfortList: Thermometer, OrderedSecurityList: ShieldCheck, OrderedCameraList: Cctv, OrderedBlindList: Blinds,
  OrderedContactRelayList: ToggleRight, OrderedPoolList: Waves, OrderedMovieList: Film, OrderedMusicList: Disc3, OrderedTVList: Tv,
  OrderedRadioList: Radio,
};
const iconOf = (list: string) => MENU_ICON[list] ?? LayoutGrid;
const AV: Record<string, "watch" | "listen"> = { OrderedWatchList: "watch", OrderedListenList: "listen" };

// ---- wallpaper -------------------------------------------------------------------------------

// Asked once per room per run (it changes only when someone sets another); a change made here
// is put in straight away, and every screen showing the room follows.
const wallpapers = new Map<number, Promise<RoomWallpaper | null>>();
const wallpaperListeners = new Set<() => void>();

/** Put a room's wallpaper in at once (a change on its way), or forget it (`undefined`) to ask again. */
export function setWallpaperOf(room: number, w: RoomWallpaper | null | undefined) {
  if (w === undefined) wallpapers.delete(room);
  else wallpapers.set(room, Promise.resolve(w));
  wallpaperListeners.forEach((f) => f());
}

/** What the room shows: its wallpaper (a data URL) and setting; null when it has none, undefined while asking. */
export function useRoomWallpaper(room: number): RoomWallpaper | null | undefined {
  const [got, setGot] = useState<{ room: number; w: RoomWallpaper | null } | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const f = () => setTick((t) => t + 1);
    wallpaperListeners.add(f);
    return () => { wallpaperListeners.delete(f); };
  }, []);
  useEffect(() => {
    let gone = false;
    let p = wallpapers.get(room);
    if (!p) {
      p = api.roomWallpaper(room).then((r) => (r.wallpaper ? r : null), () => null);
      wallpapers.set(room, p);
    }
    void p.then((w) => { if (!gone) setGot({ room, w }); });
    return () => { gone = true; };
  }, [room, tick]);
  return got?.room === room ? got.w : undefined;
}

/** The room's navigator wallpaper (a data URL); null when it has none, undefined while asking. */
export function useWallpaper(room: number): string | null | undefined {
  const w = useRoomWallpaper(room);
  return w === undefined ? undefined : w?.wallpaper ?? null;
}

function useClock(): string {
  const now = () => new Date().toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const [t, setT] = useState(now);
  useEffect(() => {
    const h = window.setInterval(() => setT(now()), 15_000);
    return () => window.clearInterval(h);
  }, []);
  return t;
}

// ---- the screen ------------------------------------------------------------------------------

export interface ScreenItem {
  id: number;
  name: string;
  driver: string | null;
  /** A second line ("via Theater Matrix"). */
  note?: string;
  /** What's playing / selected now. */
  on?: boolean;
  title?: string;
  /** Its artwork key (list_source_content); the driver's icon without one. */
  art?: string | null;
  /** The apps, channels or stations it offers; picking it then shows them. */
  content?: SourceContentItem[];
}

export interface ScreenMenu {
  list: string;
  label: string;
  items: ScreenItem[];
  /** Makes this menu's devices buttons (Watch: select it); without it they are only shown. */
  pick?: (item: ScreenItem) => void;
  /** Plays an app, channel or station a device offers. */
  play?: (item: ScreenItem, content: SourceContentItem) => void;
  /** The menu's own drawing once opened (the touch screen's light and thermostat tiles), in place of the item list. */
  body?: React.ReactNode;
}

const CONTENT_LABEL: Record<SourceContentItem["kind"], [string, string]> = {
  app: ["app", "apps"], channel: ["channel", "channels"], station: ["station", "stations"], favorite: ["favorite", "favorites"],
};

/** "4 apps", "12 channels", "3 apps, 6 channels". */
export function contentSummary(list: SourceContentItem[]): string {
  const n = new Map<SourceContentItem["kind"], number>();
  for (const c of list) n.set(c.kind, (n.get(c.kind) ?? 0) + 1);
  return [...n].map(([k, v]) => `${v} ${CONTENT_LABEL[k][v === 1 ? 0 : 1]}`).join(", ");
}

/** A room the way a navigator shows it: the wallpaper, the room's name and the time, a tile per
 *  menu that has something in it, and the menu's devices once one is opened. */
export function NavigatorScreen({ name, wallpaper, menus, status, corner, footer, open, onOpen, disabled, className }: {
  name: string;
  /** A data URL; null draws the default backdrop; undefined while it loads. */
  wallpaper: string | null | undefined;
  menus: ScreenMenu[];
  status?: string;
  /** Beside the clock (Room off). */
  corner?: React.ReactNode;
  /** Under the menus (volume). */
  footer?: React.ReactNode;
  /** The open menu, when the caller keeps it. */
  open?: string | null;
  onOpen?: (list: string | null) => void;
  disabled?: boolean;
  className?: string;
}) {
  const [own, setOwn] = useState<string | null>(null);
  // The source whose apps, channels or stations are showing, in the open menu.
  const [inside, setInside] = useState<number | null>(null);
  const current = open === undefined ? own : open;
  const go = (l: string | null) => { setInside(null); (onOpen ?? setOwn)(l); };
  const shown = menus.filter((m) => m.items.length > 0);
  const menu = shown.find((m) => m.list === current) ?? null;
  const source = menu?.items.find((it) => it.id === inside && it.content?.length) ?? null;
  const clock = useClock();
  const Icon = menu ? iconOf(menu.list) : LayoutGrid;
  return (
    <div className={cx("nav-screen", wallpaper === undefined && "loading", wallpaper ? "custom" : "stock", className)}
         style={wallpaper ? { backgroundImage: `url("${wallpaper}")` } : undefined} aria-label={`${name} as its navigators show it`}>
      <div className="nav-top">
        {source && menu ? (
          <button type="button" className="nav-back" onClick={() => setInside(null)}><ChevronLeft size={18} strokeWidth={2.2} />{menu.label}</button>
        ) : menu ? (
          <button type="button" className="nav-back" onClick={() => go(null)}><ChevronLeft size={18} strokeWidth={2.2} />{name}</button>
        ) : (
          <div className="nav-room"><b>{name}</b>{status && <span>{status}</span>}</div>
        )}
        <span className="grow" />
        {corner}
        <span className="nav-clock">{clock}</span>
      </div>
      {source && menu ? (
        <div className="nav-menu">
          <div className="nav-menu-title">
            <span className="nav-title-art"><SourceArt art={source.art} driver={source.driver} size={20} /></span>
            {source.name}<span>{contentSummary(source.content!)}</span>
          </div>
          <div className="nav-content">
            {source.content!.map((c) => (
              <button key={c.key} type="button" className="nav-chip" disabled={disabled || !menu.play} title={c.detail ? `${c.name} · ${c.detail}` : c.name}
                      onClick={() => menu.play?.(source, c)}>
                <span className="nav-chip-art">
                  <SourceArt art={c.artwork} size={64} fallback={<span className="nav-chip-mark">{c.number ?? c.name.slice(0, 1).toUpperCase()}</span>} />
                </span>
                <span className="nav-chip-name">{c.number && c.kind !== "app" ? `${c.number} ${c.name}` : c.name}</span>
              </button>
            ))}
          </div>
        </div>
      ) : menu?.body ? (
        <div className="nav-menu">
          <div className="nav-menu-title"><Icon size={18} strokeWidth={2} />{menu.label}<span>{menu.items.length}</span></div>
          {menu.body}
        </div>
      ) : menu ? (
        <div className="nav-menu">
          <div className="nav-menu-title"><Icon size={18} strokeWidth={2} />{menu.label}<span>{menu.items.length}</span></div>
          <div className="nav-items">
            {menu.items.map((it) => {
              const offers = it.content?.length ? contentSummary(it.content) : null;
              const body = <>
                <span className={cx("nav-item-ic", it.art && "art")}>
                  {it.art ? <SourceArt art={it.art} driver={it.driver} size={22} /> : <DriverIcon driver={it.driver} kind="proxy" proxy={it.driver?.replace(/\.c4[iz]$/i, "")} size={22} />}
                </span>
                <span className="nav-item-text"><b>{it.name}</b>{(it.note || offers) && <small>{[it.note, offers].filter(Boolean).join(" · ")}</small>}</span>
                {offers && menu.pick && <ChevronRight className="nav-item-more" size={16} strokeWidth={2.2} aria-hidden="true" />}
              </>;
              return menu.pick
                ? <button key={it.id} type="button" className={cx("nav-item", it.on && "on")} disabled={disabled} aria-pressed={it.on} title={it.title}
                          onClick={() => { menu.pick!(it); if (offers) setInside(it.id); }}>{body}</button>
                : <div key={it.id} className={cx("nav-item", it.on && "on")} title={it.title}>{body}</div>;
            })}
          </div>
        </div>
      ) : (
        <div className="nav-home">
          {shown.length ? shown.map((m) => {
            const I = iconOf(m.list);
            return (
              <button key={m.list} type="button" className="nav-tile" onClick={() => go(m.list)}>
                <I size={30} strokeWidth={1.6} /><span>{m.label}</span>
              </button>
            );
          }) : <p className="nav-empty">This room's menus show nothing yet.</p>}
        </div>
      )}
      {footer && <div className="nav-bottom">{footer}</div>}
    </div>
  );
}

// ---- what the navigators list ----------------------------------------------------------------

// The controller's built-in sources come without names.
const SPECIAL: Record<string, string> = {
  SPECIAL_COMFORT_WEATHER: "Weather", SPECIAL_SECURITY_CAMERAS: "Cameras", SPECIAL_SECURITY_CONTACTS: "Contacts & sensors",
};

// Lists the controller hands out as menus; the rest (Movies, Music…) it doesn't.
const LIVE_LISTS = new Set(["OrderedWatchList", "OrderedListenList", "OrderedLightList", "OrderedComfortList", "OrderedSecurityList", "OrderedCameraList", "OrderedContactRelayList", "OrderedBlindList", "OrderedPoolList"]);

/** The room's menus as the controller hands them to navigators; null when it can't be asked. */
export function useLiveMenus(room: number, rev?: number) {
  return useLoad(() => api.roomLiveMenus(room).catch(() => null), [room, rev]);
}

/** The screen's menus. With the controller's own lists (`live`) these are what its navigators
 *  show, with changes still on their way (`pending`: `list:device` → hidden) laid over them;
 *  without, the room's visible entries that `reaches` lets through. */
export function screenMenus(nav: RoomNavigator, live: LiveMenus | null | undefined, room: number, opts: {
  pending?: Map<string, boolean>; reaches?: (list: string, id: number) => boolean;
} = {}): ScreenMenu[] {
  const pending = opts.pending ?? new Map<string, boolean>(), reaches = opts.reaches ?? (() => true);
  const item = (e: NavigatorEntry): ScreenItem => ({ id: e.id, name: e.name, driver: e.driver, note: e.room_id !== room ? e.room ?? undefined : undefined });
  return nav.menus.map((m) => {
    const hiddenOf = (e: NavigatorEntry) => pending.get(`${m.list}:${e.id}`) ?? e.hidden;
    const lm = live?.menus.find((x) => x.list === m.list);
    if (!live) return { list: m.list, label: m.label, items: m.entries.filter((e) => !hiddenOf(e) && reaches(m.list, e.id)).map(item) };
    const items: ScreenItem[] = [];
    for (const src of lm?.sources ?? []) {
      const e = m.entries.find((x) => x.id === src.id);
      if (e && pending.get(`${m.list}:${e.id}`) === true) continue;
      const name = e?.name ?? src.name ?? (src.kind ? SPECIAL[src.kind] : undefined);
      if (name) items.push(e ? item(e) : { id: src.id, name, driver: null });
    }
    // Just switched on: shown at once, where the controller will put it once it catches up.
    for (const [k, hidden] of pending) {
      const [list, id] = k.split(":");
      const e = list === m.list && !hidden ? m.entries.find((x) => x.id === Number(id)) : undefined;
      if (e && reaches(m.list, e.id) && !items.some((x) => x.id === e.id)) items.push(item(e));
    }
    return { list: m.list, label: m.label, items };
  });
}

// ---- which sources reach the room ------------------------------------------------------------

/** Ids with an AV path to the room's end-points, a device and its proxies counted as one. */
function reachable(room: ItemDetail, rows: ConnectionRow[], tree: TreeNode | null | undefined) {
  const s = roomSources(room, rows, tree);
  const family = new Map<number, number[]>();
  const walk = (n: TreeNode, parent?: TreeNode) => {
    const kin = [n.id, ...(n.proxy ? [n.proxy] : []), ...n.children.filter((c) => c.kind === "proxy").map((c) => c.id)];
    if (parent && n.kind === "proxy") kin.push(parent.id);
    for (const k of kin) family.set(k, [...new Set([...(family.get(k) ?? []), ...kin])]);
    n.children.forEach((c) => walk(c, n));
  };
  if (tree) walk(tree);
  const grow = (ids: number[]) => new Set(ids.flatMap((i) => family.get(i) ?? [i]));
  return { watch: grow(s.watch.map((x) => x.id)), listen: grow(s.listen.map((x) => x.id)) };
}

// ---- the wallpaper picker ----------------------------------------------------------------------

const thumbs = new Map<string, Promise<string | null>>();
function useThumb(path: string | null): string | null | undefined {
  const [got, setGot] = useState<{ path: string | null; url: string | null } | null>(null);
  useEffect(() => {
    if (!path) return;
    let gone = false;
    let p = thumbs.get(path);
    if (!p) {
      p = api.wallpaperImage(path).then((r) => r.image, () => null);
      thumbs.set(path, p);
    }
    void p.then((url) => { if (!gone) setGot({ path, url }); });
    return () => { gone = true; };
  }, [path]);
  if (!path) return null;
  return got?.path === path ? got.url : undefined;
}

function Thumb({ path }: { path: string }) {
  const url = useThumb(path);
  return <span className={cx("wp-img", url === undefined && "loading")} style={url ? { backgroundImage: `url("${url}")` } : undefined} />;
}

/** "3.0-l-ginkgo.jpg" → "ginkgo"; an added image keeps its file name. */
const wallpaperLabel = (path: string | null) => {
  if (!path) return "None";
  const file = path.split("/").pop() ?? path, m = /^3\.0-[a-z]-(.+)\.\w+$/.exec(file);
  return m ? m[1] : file;
};

/** A picture as a navigator wallpaper: 1920×1080 (16:9), cropped to fill, as a JPEG data URL. */
async function asWallpaper(file: File): Promise<string> {
  const bmp = await createImageBitmap(file);
  const [W, H] = [1920, 1080];
  const c = document.createElement("canvas");
  c.width = W;
  c.height = H;
  const k = Math.max(W / bmp.width, H / bmp.height), w = bmp.width * k, h = bmp.height * k;
  c.getContext("2d")!.drawImage(bmp, (W - w) / 2, (H - h) / 2, w, h);
  bmp.close();
  return c.toDataURL("image/jpeg", 0.88);
}

/** A file name the controller takes, not already among `taken`. */
function wallpaperName(file: string, taken: string[]): string {
  const stem = file.replace(/\.[^.]+$/, "").replace(/[^\w .-]+/g, "-").replace(/^[.\s-]+|[\s-]+$/g, "").slice(0, 80).trim() || "wallpaper";
  for (let i = 1; ; i++) {
    const n = `${stem}${i > 1 ? `-${i}` : ""}.jpg`;
    if (!taken.some((t) => t.toLowerCase() === n.toLowerCase())) return n;
  }
}

/** Choose a room's wallpaper with the room drawn on it: Control4's own, one added to the
 *  controller, or a new picture (added when you use it). Nothing changes until "Use". */
function WallpaperDialog({ room, shell, menus, open, onOpenChange }: {
  room: ItemDetail; shell: Shell; menus: ScreenMenu[]; open: boolean; onOpenChange: (open: boolean) => void;
}) {
  const w = useRoomWallpaper(room.id);
  const list = useLoad(() => (open ? api.wallpapers() : Promise.resolve(null)), [open, shell.rev]);
  const current = w?.current ?? null;
  // The pick (a path, or null for none) and a new picture not on the controller yet.
  const [sel, setSel] = useState<string | null>(current);
  const [fresh, setFresh] = useState<{ name: string; data: string } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  useEffect(() => { if (open) { setSel(current); setFresh(null); setConfirm(null); } }, [open, current]);
  const freshPath = fresh && `/media/wallpaper/onscreen/custom/${fresh.name}`;
  const isFresh = !!fresh && sel === freshPath;
  const thumb = useThumb(isFresh ? null : sel);
  const shown = isFresh ? fresh!.data : sel ? thumb : null;
  const can = shell.writable && !busy;
  const changed = sel !== current;

  const pickFile = async (file: File) => {
    setBusy("file");
    try {
      const data = await asWallpaper(file);
      const name = wallpaperName(file.name, (list.data?.custom ?? []).map((x) => x.name));
      setFresh({ name, data });
      setSel(`/media/wallpaper/onscreen/custom/${name}`);
    } catch {
      void shell.settle(Promise.reject(`“${file.name}” couldn't be read as a picture`));
    } finally {
      setBusy(null);
    }
  };

  // The dialog closes and the room shows it straight away; put back if it doesn't go through.
  const use = async () => {
    if (!changed) return onOpenChange(false);
    const was = w ?? null, image = shown ?? null, path = sel, adding = isFresh ? fresh : null;
    onOpenChange(false);
    setWallpaperOf(room.id, path ? { room: room.id, wallpaper: image, path: path.replace(/^\/media/, ""), current: path } : null);
    const o = await shell.settle(adding ? api.addWallpaper(adding.name, adding.data, room.id) : api.setRoomWallpaper(room.id, path));
    if (o?.status === "applied") {
      if (adding && path) thumbs.set(path, Promise.resolve(adding.data));
    } else setWallpaperOf(room.id, was);
  };

  const remove = async (it: WallpaperItem) => {
    if (confirm !== it.path) return setConfirm(it.path);
    setConfirm(null);
    setBusy(it.path);
    const o = await shell.settle(api.removeWallpaper(it.name));
    setBusy(null);
    if (o?.status === "applied") {
      thumbs.delete(it.path);
      if (current === it.path) setWallpaperOf(room.id, null);
      if (sel === it.path) setSel(null);
      list.reload();
    }
  };

  const tile = (key: string, path: string | null, label: string, img: React.ReactNode, opts: { del?: WallpaperItem; badge?: string; title?: string } = {}) => (
    <div key={key} className={cx("wp-cell", busy === path && "busy")}>
      <button type="button" className={cx("wp-tile", sel === path && "on")} aria-pressed={sel === path} onClick={() => setSel(path)} title={opts.title ?? label}>
        {img}
        <span className="wp-name">{label}</span>
        {(opts.badge || current === path) && <span className="wp-badge">{opts.badge ?? "Current"}</span>}
      </button>
      {opts.del && (
        <button type="button" className={cx("wp-del", confirm === path && "confirm")} disabled={!can} onClick={() => void remove(opts.del!)} onBlur={() => setConfirm(null)}
                title={`Delete ${opts.del.name} from the controller${current === path ? `; ${room.name} goes back to none` : ""}`} aria-label={`Delete ${opts.del.name}`}>
          {confirm === path ? "Delete?" : <Trash2 size={12} strokeWidth={2} />}
        </button>
      )}
    </div>
  );

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg wpd" aria-describedby={undefined}>
          <div className="wpd-head">
            <Dialog.Title className="dlg-title">Wallpaper for {room.name}</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <div className="wpd-body">
            <div className="wpd-choices">
              {!list.data ? (list.error ? <Failure error={list.error} retry={list.reload} /> : <Loading what="Reading the controller's wallpapers" />) : (
                <>
                  <div className="wp-sub">Your images<span className="dim">added to this controller; any room can use them</span></div>
                  <div className="wp-grid">
                    {list.data.custom.map((it) => tile(it.path, it.path, it.label, <Thumb path={it.path} />, { del: it, title: it.name }))}
                    {fresh && freshPath && tile(freshPath, freshPath, fresh.name, <span className="wp-img" style={{ backgroundImage: `url("${fresh.data}")` }} />, { badge: "New", title: `${fresh.name}: added to the controller when you use it` })}
                    <label className={cx("wp-tile", "wp-add", !shell.writable && "disabled", busy === "file" && "busy")} title="A JPEG or PNG, cropped to 16:9 (1920×1080)">
                      <span className="wp-img"><ImagePlus size={20} strokeWidth={1.7} /></span><span className="wp-name">{busy === "file" ? "Reading…" : "Add image…"}</span>
                      <input type="file" accept="image/jpeg,image/png" hidden disabled={!shell.writable} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; if (f) void pickFile(f); }} />
                    </label>
                  </div>
                  <div className="wp-sub">Control4</div>
                  <div className="wp-grid">
                    {tile("none", null, "None", <span className="wp-img wp-none-img" />, { title: "No wallpaper: navigators draw their default backdrop" })}
                    {list.data.stock.map((it) => tile(it.path, it.path, it.label, <Thumb path={it.path} />, { title: it.name }))}
                  </div>
                </>
              )}
            </div>
            <aside className="wpd-side">
              <NavigatorScreen name={room.name} wallpaper={shown} menus={menus} />
              <div className="wpd-pick"><b>{isFresh ? fresh!.name : wallpaperLabel(sel)}</b>{isFresh && <span className="dim small">New: added to the controller when you use it</span>}</div>
              {!shell.writable && <p className="dim small flush-p">{shell.director?.name ?? "This Director"} is read-only: you can look, not change it.</p>}
              <span className="grow" />
              <div className="dlg-row">
                <Dialog.Close asChild><button type="button" className="act">Cancel</button></Dialog.Close>
                <button type="button" className="act primary" disabled={!can || !changed} onClick={() => void use()}>{isFresh ? "Add and use" : "Use wallpaper"}</button>
              </div>
            </aside>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

// ---- the tab ---------------------------------------------------------------------------------

/** Room › Navigator: the room as its navigators draw it, its menus beside it, and for the menu
 *  picked, each device with a switch to show or hide it there. */
export function RoomNavigatorTab({ d, shell, onSelect, onTouch }: { d: ItemDetail; shell: Shell; onSelect: (id: number) => void; onTouch?: () => void }) {
  const nav = useLoad(() => api.roomNavigator(d.id), [d.id, shell.rev]);
  const av = useLoad(() => Promise.all([api.connections(), api.tree().catch(() => null)]).then(([r, t]) => reachable(d, r.connections, t?.tree)), [d.id, shell.rev]);
  const rw = useRoomWallpaper(d.id);
  const wallpaper = rw === undefined ? undefined : rw?.wallpaper ?? null;
  const live = useLiveMenus(d.id, shell.rev);
  // Changes sent but not yet back in the project: `list:device` → hidden.
  const [pending, setPending] = useState<Map<string, boolean>>(new Map());
  const [pick, setPick] = useState<string | null>(null);
  const [q, setQ] = useState("");
  const [preview, setPreview] = useState<string | null>(null);
  const [showStranded, setShowStranded] = useState(false);
  const [wpOpen, setWpOpen] = useState(false);
  const [orderOpen, setOrderOpen] = useState(false);
  const w = shell.writable;

  // Once the project shows a change, the real value takes over.
  useEffect(() => {
    if (!nav.data) return;
    setPending((m) => {
      const next = new Map([...m].filter(([k, v]) => {
        const [list, id] = k.split(":");
        const e = nav.data!.menus.find((x) => x.list === list)?.entries.find((x) => x.id === Number(id));
        return e ? e.hidden !== v : false;
      }));
      return next.size === m.size ? m : next;
    });
  }, [nav.data]);

  const data = nav.data;
  const hiddenOf = (list: string, e: NavigatorEntry) => pending.get(`${list}:${e.id}`) ?? e.hidden;
  const noPath = (list: string, id: number) => {
    const k = AV[list];
    return !!k && !!av.data && !av.data[k].has(id);
  };
  const menus = data?.menus.filter((m) => m.entries.length) ?? [];
  const current = menus.find((m) => m.list === pick) ?? menus[0] ?? null;

  const set = (list: string, entries: NavigatorEntry[], hidden: boolean) => {
    const changing = entries.filter((e) => hiddenOf(list, e) !== hidden);
    if (!changing.length) return;
    const ops: Op[] = changing.map((e) => ({ op: "set_room_visibility", room: d.id, list, device: e.id, hidden }));
    setPending((m) => new Map([...m, ...changing.map((e) => [`${list}:${e.id}`, hidden] as const)]));
    const undo = () => setPending((m) => new Map([...m].filter(([k]) => !changing.some((e) => k === `${list}:${e.id}`))));
    shell.propose(ops).then((o) => { if (!o || o.status !== "applied") undo(); }, undo);
  };

  // The preview follows the switches at once: the controller's own lists when it can be asked,
  // else the visible entries that reach the room.
  const screen = useMemo(() => data ? screenMenus(data, live.data, d.id, { pending, reaches: (l, id) => !noPath(l, id) }) : [], [data, live.data, pending, av.data, d.id]);
  // Shown, but the controller's list for the menu leaves it out.
  const unlisted = (list: string, e: NavigatorEntry) => {
    const lm = live.data?.menus;
    if (!lm || !LIVE_LISTS.has(list) || pending.has(`${list}:${e.id}`) || hiddenOf(list, e)) return false;
    return !(lm.find((x) => x.list === list)?.sources.some((x) => x.id === e.id) ?? false);
  };

  if (!data) return nav.error ? <Failure error={nav.error} retry={nav.reload} /> : <Loading />;

  const choose = (list: string | null) => {
    setPreview(list);
    if (list) { setPick(list); setQ(""); }
  };
  const needle = q.trim().toLowerCase();
  const rows = (current?.entries ?? []).filter((e) => !needle || e.name.toLowerCase().includes(needle) || (e.room ?? "").toLowerCase().includes(needle));
  // Watch and Listen: what reaches the room first; what can't stays out of the way. Other menus by room.
  const isAv = !!current && !!AV[current.list] && !!av.data;
  const reaches = rows.filter((e) => !current || !noPath(current.list, e.id)), stranded = rows.filter((e) => !!current && noPath(current.list, e.id));
  const here = (isAv ? reaches : rows).filter((e) => e.room_id === d.id), elsewhere = (isAv ? reaches : rows).filter((e) => e.room_id !== d.id);
  const countShown = (list: string, es: NavigatorEntry[]) => es.filter((e) => !hiddenOf(list, e) && !noPath(list, e.id)).length;
  const CurIcon = current ? iconOf(current.list) : LayoutGrid;

  const group = (title: string, es: NavigatorEntry[], fold?: { open: boolean; toggle: () => void; why: string }) => current && es.length > 0 && (
    <section className={cx("navset-group", fold && "fold", fold && !fold.open && "shut")}>
      <div className="navset-group-head">
        {fold
          ? <button type="button" className="navset-fold" aria-expanded={fold.open} onClick={fold.toggle} title={fold.why}><ChevronRight size={13} strokeWidth={2.2} />{title}<span className="navset-count">{es.length}</span></button>
          : <span>{title}<span className="navset-count">{countShown(current.list, es)}/{es.length}</span></span>}
        <span className="grow" />
        {(!fold || fold.open) && w && (es.every((e) => !hiddenOf(current.list, e))
          ? <button type="button" className="link small" onClick={() => set(current.list, es, true)}>Hide all</button>
          : <button type="button" className="link small" onClick={() => set(current.list, es, false)}>Show all</button>)}
      </div>
      {(!fold || fold.open) && es.map((e) => {
        const hidden = hiddenOf(current.list, e), blocked = noPath(current.list, e.id), busy = pending.has(`${current.list}:${e.id}`);
        return (
          <div key={e.id} className={cx("navset-row", hidden && "off", busy && "busy")}>
            <DriverIcon driver={e.driver} kind={e.kind} proxy={e.driver?.replace(/\.c4[iz]$/i, "")} size={16} />
            <span className="navset-text">
              <button type="button" className="navset-name" onClick={() => onSelect(e.id)} title="Open it in the project">{e.name}</button>
              {e.room_id !== d.id && e.room && <small>{e.room}</small>}
            </span>
            {!blocked && unlisted(current.list, e) && <span className="tag warn" title={`Switched on, but the controller doesn't list it in ${d.name}'s ${current.label} menu, so navigators don't show it`}>not listed</span>}
            {blocked && !isAv && <span className="tag warn" title={`No ${AV[current.list] === "watch" ? "video" : "audio"} path from it to ${d.name}'s end-points in Connections, so navigators can't list it here even when shown`}>no AV path</span>}
            <Switch checked={!hidden} disabled={!w} label={`Show ${e.name} in ${current.label}`} onCheckedChange={(on) => set(current.list, [e], !on)} />
          </div>
        );
      })}
    </section>
  );

  const notes = [
    data.hidden && { warn: true, text: `${d.name} is hidden from navigators (ROOM_HIDDEN), so nothing here shows until it's unhidden. Hidden rooms have no wallpaper.` },
    !data.stored && { warn: false, text: `Director hasn't stored menus for ${d.name} yet; they fill in as devices are added.` },
    !w && { warn: false, text: `${shell.director?.name ?? "This Director"} is read-only: you can look, not change anything.` },
    !live.data && live.data !== undefined && { warn: false, text: "The controller's own menus couldn't be read; the preview is worked out from the project." },
  ].filter(Boolean) as { warn: boolean; text: string }[];

  return (
    <div className="navtab-wrap">
      <div className="navtab">
        {notes.length > 0 && (
          <div className="navtab-notes">
            {notes.map((n) => <p key={n.text} className={cx("navtab-note", n.warn && "warn")}>{n.warn ? <EyeOff size={13} strokeWidth={2} /> : <Info size={13} strokeWidth={2} />}{n.text}</p>)}
          </div>
        )}
        <div className="navtab-side">
          <div className="navtab-screen">
            <NavigatorScreen name={d.name} wallpaper={wallpaper} menus={screen} open={preview} onOpen={choose} />
            <button type="button" className="navtab-wp" onClick={() => setWpOpen(true)} disabled={rw === undefined} title="Choose this room's wallpaper">
              <ImageIcon size={13} strokeWidth={2} />{rw === undefined ? "Wallpaper…" : wallpaperLabel(rw?.current ?? null)}
            </button>
          </div>
          {onTouch && <button type="button" className="act small navtab-touch" onClick={onTouch} title="Tap through the room's screen in practice, or send the taps live">Try it as a touch screen…</button>}
          {menus.length > 0 && (
            <div className="navtab-menus" role="tablist" aria-label="Menus">
              {menus.map((m) => {
                const I = iconOf(m.list), n = countShown(m.list, m.entries);
                return (
                  <button key={m.list} type="button" role="tab" aria-selected={current?.list === m.list} className={cx("navtab-menu", current?.list === m.list && "on", n === 0 && "empty")}
                          onClick={() => choose(m.list)} title={n === 0 ? `Nothing in ${m.label} is shown, so navigators leave the menu out` : undefined}>
                    <I size={15} strokeWidth={1.9} /><span className="navtab-menu-label">{m.label}</span><span className="navtab-menu-n">{n}/{m.entries.length}</span>
                  </button>
                );
              })}
            </div>
          )}
          <NavigatorTools room={d} nav={data} shell={shell} />
        </div>
        <section className="navtab-list">
          {!current ? <p className="dim small pad">No menu in {d.name} lists any devices yet.</p> : (
            <>
              <header className="navtab-list-head">
                <CurIcon size={16} strokeWidth={1.9} />
                <b>{current.label}</b>
                <span className="dim small">{countShown(current.list, current.entries)} of {current.entries.length} shown</span>
                <span className="grow" />
                {current.entries.length > 1 && (
                  <button type="button" className="act small" onClick={() => setOrderOpen(true)} title={`The order navigators list ${current.label} in`}>
                    <ArrowDownUp size={12} strokeWidth={2} />Order…
                  </button>
                )}
                {current.entries.length > 6 && (
                  <label className="navset-search"><Search size={12} strokeWidth={2} /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find" aria-label={`Find in ${current.label}`} /></label>
                )}
              </header>
              <div className="navset-list">
                {group(`In ${d.name}`, here)}
                {group("Other rooms", elsewhere)}
                {isAv && group(`No AV path to ${d.name}`, stranded, {
                  open: showStranded, toggle: () => setShowStranded((x) => !x),
                  why: `Nothing connects these to ${d.name}'s ${AV[current.list] === "watch" ? "video" : "audio"} end-points, so navigators can't list them here whatever the switch says`,
                })}
                {!rows.length && <p className="dim small pad">Nothing matches “{q}”.</p>}
              </div>
            </>
          )}
        </section>
      </div>
      <WallpaperDialog room={d} shell={shell} menus={screen} open={wpOpen} onOpenChange={setWpOpen} />
      {current && <MenuOrderDialog room={d} menu={current} shell={shell} open={orderOpen} onOpenChange={setOrderOpen} />}
    </div>
  );
}
