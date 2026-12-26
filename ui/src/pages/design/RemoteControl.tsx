/** A room's virtual remotes: an SR-250, SR-260, Halo or Neeo Remote, drawn here (no photos or
 *  logos), that controls the room the way one bound to it would. Every key goes to the room
 *  (lib/remotes.ts says which command); the SR remotes' screens list the room's menus as text,
 *  and the Halo's and Neeo's screens are the room's navigator. Presses are the user's own, so they
 *  are sent at once and logged with Director's reply; read-only Directors show the remote but
 *  can't press it. The settings of the room's own remotes are changed through approvals. */

import * as Dialog from "@radix-ui/react-dialog";
import {
  ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Circle, FastForward, House, Info, Mic, Pause, Play, Power, RefreshCw, Rewind,
  SkipBack, SkipForward, Square, Tv, Undo2, Volume2, VolumeX, X,
} from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type BoundRemote, type CommandDef, type CommandParam, type Favorite, type ItemDetail, type PropertyView, type RemoteModel, type RoomRemoteInfo, type TreeNode } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select, Spinner, Tabs } from "../../components/controls";
import { ReadOnlyLock } from "../../components/shell";
import { commandsOf, isOn, numberOf, parseVariables, ROOM_COMMANDS, stateOf, truthy, type Available, type LiveVar } from "../../lib/control";
import { commandFor, defaultModel, dimmedWhy, KEYS, keyOfEvent, MODELS, modelInfo, moveHighlight, rememberModel } from "../../lib/remotes";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { Fit, POLL_MS, SentLog, useHeld, useRoomMenus, useSender } from "./DeviceControl";
import { NavigatorScreen, useWallpaper, type ScreenItem, type ScreenMenu } from "./RoomNavigator";

/** A handheld remote, for menus and buttons (lucide has none). */
export function RemoteIcon({ size = 16, strokeWidth = 1.8, className }: { size?: number; strokeWidth?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={strokeWidth} strokeLinecap="round"
         strokeLinejoin="round" className={className} aria-hidden="true">
      <rect x="7" y="2" width="10" height="20" rx="3.5" />
      <circle cx="12" cy="9" r="2.2" />
      <path d="M10 15h.01M14 15h.01M10 18h.01M14 18h.01" />
    </svg>
  );
}

export function RemoteControl({ room, shell, onClose }: { room: number | null; shell: Shell; onClose: () => void }) {
  return (
    <Dialog.Root open={room != null} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg control remote" aria-describedby={undefined}
                        onOpenAutoFocus={(e) => { e.preventDefault(); (e.currentTarget as HTMLElement | null)?.focus(); }}>
          {room != null && <Loader key={room} id={room} shell={shell} onClose={onClose} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Loader({ id, shell, onClose }: { id: number; shell: Shell; onClose: () => void }) {
  const room = useLoad(() => api.item(id), [id]);
  const info = useLoad(() => api.roomRemoteInfo(id).catch(() => null), [id, shell.rev]);
  if (!room.data) {
    return (
      <>
        <Dialog.Title className="sr-only">Remote</Dialog.Title>
        {room.error ? <div className="control-body"><p className="err">{room.error}</p></div> : <div className="loading"><Spinner size="lg" /><span>Reading the room…</span></div>}
      </>
    );
  }
  return <Stage room={room.data} info={info.data ?? null} shell={shell} onClose={onClose} />;
}

// ---- pressing keys ---------------------------------------------------------------------------

interface Ctx {
  press: (k: string) => void;
  disabled: boolean;
  why?: string;
  /** Why a key is dimmed (its source doesn't list it), or null. */
  dim: (k: string) => string | null;
  /** What a key sends, for its tooltip. */
  tip: (k: string) => string;
  /** The key a keyboard shortcut just pressed, drawn pressed for a moment. */
  flash: string | null;
}
const RemoteCtx = createContext<Ctx | null>(null);

/** One key. Sends when pressed, like a real one; volume, channel, page and arrows repeat while held. */
function RK({ k, className, label, children }: { k: string; className?: string; label?: string; children?: React.ReactNode }) {
  const c = useContext(RemoteCtx)!;
  const [down, setDown] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const repeat = KEYS[k]?.repeat;
  const dim = c.dim(k);
  const name = label ?? KEYS[k]?.label ?? k;
  const start = () => {
    if (c.disabled) return;
    setDown(true);
    c.press(k);
    if (repeat) {
      const again = () => { c.press(k); timer.current = window.setTimeout(again, 260); };
      timer.current = window.setTimeout(again, 450);
    }
  };
  const stop = () => { clearTimeout(timer.current); setDown(false); };
  return (
    <button type="button" className={cx("rm-key", className, (down || c.flash === k) && "pressed", dim && "dim")} aria-label={name}
            title={c.why ?? (dim ? `${name}: ${dim}` : `${name}: ${c.tip(k)}`)} disabled={c.disabled}
            onPointerDown={(e) => { if (e.button !== 0) return; e.currentTarget.setPointerCapture(e.pointerId); start(); }}
            onPointerUp={stop} onPointerCancel={stop} onLostPointerCapture={stop}
            onKeyDown={(e) => { if ((e.key === "Enter" || e.key === " ") && !e.repeat) { e.preventDefault(); e.stopPropagation(); start(); } }}
            onKeyUp={(e) => { if (e.key === "Enter" || e.key === " ") { e.stopPropagation(); stop(); } }}
            onBlur={stop} onContextMenu={(e) => e.preventDefault()}>
      {children}
    </button>
  );
}

const I = { size: 13, strokeWidth: 2.2 } as const;

// ---- the stage -------------------------------------------------------------------------------

type SrScreen = { list: string | null; at: number } | null;

/** The Halo's colour mode: 2, 4, 6 and 8 become the colour keys. */
const COLOR_OF: Record<string, string> = { 2: "red", 4: "green", 6: "yellow", 8: "blue" };

const roomDef = (name: string): CommandDef => ROOM_COMMANDS.find((d) => d.name === name) ?? { name, description: `${name} in NAME`, params: [] };

/** A Neeo-style driver property, Yes/No. */
const yes = (props: PropertyView[] | undefined, name: string, fallback: boolean) => {
  const v = props?.find((p) => p.name === name)?.value;
  return v == null ? fallback : /^(yes|true|1)$/i.test(v.trim());
};

/** What a Neeo's remote-focused button fires: one of the room's event-only keys. */
const ROOM_ACTION: Record<string, string> = {
  "Custom 1": "custom_1", "Custom 2": "custom_2", "Custom 3": "custom_3",
  "Red Button": "red", "Green Button": "green", "Yellow Button": "yellow", "Blue Button": "blue",
};

function Stage({ room, info, shell, onClose }: { room: ItemDetail; info: RoomRemoteInfo | null; shell: Shell; onClose: () => void }) {
  const writable = shell.writable;
  const why = writable ? undefined : `${shell.director?.name ?? "This Director"} is read-only: the remote can't be pressed.`;

  // Live state: the room's variables, re-read every few seconds while the remote is open.
  const [vars, setVars] = useState<LiveVar[]>([]);
  const [stateError, setStateError] = useState<string | null>(null);
  const read = useCallback(async () => {
    try {
      setVars(parseVariables((await api.deviceState(room.id)).variables, room.id));
      setStateError(null);
    } catch (e) {
      setStateError(errText(e));
    }
  }, [room.id]);
  useEffect(() => {
    void read();
    const t = setInterval(() => { if (!document.hidden) void read(); }, POLL_MS);
    return () => clearInterval(t);
  }, [read]);
  const { log, setLog, send } = useSender(read);

  const v = (n: string) => stateOf(vars, n);
  const video = numberOf(v("CURRENT_VIDEO_DEVICE")) ?? 0, audio = numberOf(v("CURRENT_AUDIO_DEVICE")) ?? 0;
  const [picked, hold] = useHeld<{ kind: "watch" | "listen"; id: number } | null>(null);
  const on = picked ? true : v("POWER_STATE") == null ? null : isOn(v("POWER_STATE"));
  const watching = picked?.kind === "watch" ? picked.id : picked ? 0 : video;
  const listening = picked?.kind === "listen" ? picked.id : picked ? 0 : (video ? 0 : audio);
  const selected = watching || listening || (numberOf(v("CURRENT_SELECTED_DEVICE")) ?? 0);
  const volume = numberOf(v("CURRENT_VOLUME"));
  const muted = isOn(v("IS_MUTED"));

  // The selected source's own commands: which forwarded keys it lists.
  const [source, setSource] = useState<{ id: number; name: string; available: Available[] | null } | null>(null);
  useEffect(() => {
    if (!selected) { setSource(null); return; }
    let gone = false;
    (async () => {
      try {
        const d = await api.item(selected);
        const proxies = d.kind === "device" ? await Promise.all(d.children.filter((c) => c.kind === "proxy").map((c) => api.item(c.id))) : [];
        const available = commandsOf([d, ...proxies]).filter((a) => !a.evidence);
        if (!gone) setSource({ id: selected, name: d.name, available: available.length ? available : null });
      } catch {
        if (!gone) setSource({ id: selected, name: `#${selected}`, available: null });
      }
    })();
    return () => { gone = true; };
  }, [selected]);

  // Which remote: the user's pick, else the last one picked for this room, else the room's own.
  const bound = info?.remotes ?? [];
  const [chosen, setChosen] = useState<RemoteModel | null>(null);
  const model = chosen ?? defaultModel(room.id, bound.map((b) => b.model));
  const choose = (m: RemoteModel) => { setChosen(m); rememberModel(room.id, m); setSr(null); setNavOpen(null); setNote(null); };
  const own = bound.find((b) => b.model === model) ?? null;
  const touch = modelInfo(model).touch;

  // A Neeo's own settings (Confirm Room Off, its five buttons…) come from its driver properties.
  const ownProps = useLoad(() => (own && touch ? api.item(own.id).then((d) => d.properties) : Promise.resolve(null)), [own?.id, touch, shell.rev]);

  const pickSource = (kind: "watch" | "listen", s: ScreenItem) => {
    const def = roomDef(kind === "watch" ? "SELECT_VIDEO_DEVICE" : "SELECT_AUDIO_DEVICE");
    hold({ kind, id: s.id });
    void send({ target: room.id, targetName: room.name, role: "room", def, evidence: null }, [{ name: "deviceid", type: "INTEGER", value: String(s.id) }]);
  };
  const { menus, error: menuError, hints, nameOf: listedName, loaded } = useRoomMenus(room, { watching, listening, why, pick: pickSource, onPlay: (kind, s) => hold({ kind, id: s.id }) });
  const shown = menus.filter((m) => m.items.length > 0);
  // The source's own name once it's read, even before the room's lists are.
  const nameOf = (id: number) => (source?.id === id ? source.name : listedName(id));
  const playing = !on ? null : watching ? nameOf(watching) : listening ? nameOf(listening) : null;
  const status = on == null ? "State not reported" : !on ? "Off" : playing ? `${watching ? "Watching" : "Listening to"} ${playing}` : "On";

  // A line on the remote's screen for a moment (what a key did that shows nowhere else).
  const [note, setNote] = useState<string | null>(null);
  const noteTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => clearTimeout(noteTimer.current), []);
  const say = (t: string) => { setNote(t); clearTimeout(noteTimer.current); noteTimer.current = window.setTimeout(() => setNote(null), 2600); };

  const sendKey = (k: string, params: CommandParam[] = []) => {
    const name = commandFor(k, model);
    void send({ target: room.id, targetName: room.name, role: "room", def: roomDef(name), evidence: null }, params);
  };

  // SR screens: home, the list of menus, or one menu's items; the d-pad works the list while it's open.
  const [sr, setSr] = useState<SrScreen>(null);
  // A menu opened before the room's lists are read shows empty until they are.
  const srMenu: ScreenMenu | null = sr?.list ? shown.find((m) => m.list === sr.list) ?? menus.find((m) => m.list === sr.list) ?? { list: sr.list, label: sr.list === "OrderedListenList" ? "Listen" : "Watch", items: [] } : null;
  const srRows = sr == null ? [] : srMenu
    ? srMenu.items.map((it, i) => ({ key: `${it.id}`, label: it.name, on: !!it.on, i }))
    : shown.map((m, i) => ({ key: m.list, label: m.label, on: false, i }));
  const srOpen = (list: string | null, at = 0) => setSr({ list, at });
  const srPick = (at: number) => {
    if (!sr) return;
    if (!srMenu) { const m = shown[at]; if (m) srOpen(m.list, Math.max(0, m.items.findIndex((x) => x.on))); return; }
    const it = srMenu.items[at];
    if (!it) return;
    if (srMenu.pick) { srMenu.pick(it); setSr(null); } else say(`${it.name}: use a touch screen or the app`);
  };
  const srTakes = (k: string): boolean => {
    if (!sr) return false;
    if (k === "up" || k === "down") { setSr({ ...sr, at: moveHighlight(sr.at, k === "up" ? -1 : 1, srRows.length) }); return true; }
    if (k === "ok" || k === "right") { srPick(sr.at); return true; }
    if (k === "back" || k === "left") {
      setSr(sr.list ? { list: null, at: Math.max(0, shown.findIndex((m) => m.list === sr.list)) } : null);
      return true;
    }
    return false;
  };

  // Touch screens: the open navigator menu; a Neeo asks before turning the room off.
  const [navOpen, setNavOpen] = useState<string | null>(null);
  const [confirmOff, setConfirmOff] = useState(false);
  const [colors, setColors] = useState(false);

  const avKind = (k: string): "watch" | "listen" => (k === "watch" ? "watch" : "listen");
  const press = (k: string) => {
    if (!writable) return;
    if (!touch && srTakes(k)) return;
    if (k === "list") { srOpen(null, 0); return; }
    if (k === "home") { setNavOpen(null); return; }
    if (k === "colors") { setColors((c) => !c); return; }
    if (k === "mic") { say("Voice needs the remote itself"); return; }
    if (model === "halo" && colors && COLOR_OF[k]) { sendKey(COLOR_OF[k]); return; }
    if (k === "room_off" && model === "neeo" && yes(ownProps.data ?? undefined, "Confirm Room Off", true) && on !== false) { setConfirmOff(true); return; }
    if (k === "watch" || k === "listen") {
      const list = k === "watch" ? "OrderedWatchList" : "OrderedListenList";
      if (touch) { setNavOpen(list); return; }
      const behavior = own?.settings.button_behavior ?? "ShowDeviceList";
      if (behavior === "NoAction") { say(`${KEYS[k].label} does nothing on this remote`); return; }
      if (behavior === "ShowDeviceList") {
        const m = shown.find((x) => x.list === list);
        if (m || !loaded) { srOpen(list, m ? Math.max(0, m.items.findIndex((x) => x.on)) : 0); return; }
        say(`Nothing to ${avKind(k)} in ${room.name}`);
        return;
      }
    }
    if (k === "control4") say("Opens the on-screen navigator");
    if (KEYS[k]?.route === "event") say(`${KEYS[k].label}: the room's programming for it runs`);
    sendKey(k);
  };
  const pressRef = useRef(press);
  pressRef.current = press;
  const keyRef = useRef<(e: KeyboardEvent) => void>(() => {});
  useEffect(() => {
    const h = (e: KeyboardEvent) => keyRef.current(e);
    document.addEventListener("keydown", h);
    return () => document.removeEventListener("keydown", h);
  }, []);

  const [flash, setFlash] = useState<string | null>(null);
  const flashTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => clearTimeout(flashTimer.current), []);
  // Keyboard shortcuts anywhere in the dialog (focus stays inside it while it's open).
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    const t = e.target as HTMLElement;
    if (t.closest("input, textarea, select, [contenteditable=true], [role=listbox], [role=combobox]")) return;
    if ((e.key === "Enter" || e.key === " ") && t.closest("button, a, [role=tab]")) return;
    const k = keyOfEvent(e);
    if (!k || e.repeat) return;
    e.preventDefault();
    setFlash(k);
    clearTimeout(flashTimer.current);
    flashTimer.current = window.setTimeout(() => setFlash(null), 160);
    pressRef.current(k);
  };
  keyRef.current = onKey;

  const ctx: Ctx = useMemo(() => ({
    press: (k) => pressRef.current(k),
    disabled: !writable, why, flash,
    dim: (k) => COLOR_OF[k] && colors && model === "halo" ? null : dimmedWhy(k, source?.available ?? null, source?.name ?? null),
    tip: (k) => {
      const d = KEYS[k];
      if (k === "list") return "Lists the room's menus on the screen";
      if (k === "home") return "Back to the screen's home";
      if (k === "colors") return "Turns 2, 4, 6 and 8 into the red, green, yellow and blue keys";
      if (k === "mic") return "Voice, on the remote itself";
      if (!d) return "";
      const cmd = commandFor(k, model);
      if (d.route === "select") return `Watch and Listen: the room's last source (${cmd}), or the list on the screen`;
      if (d.route === "event") return `${cmd} to ${room.name}: fires the room's ${d.label} event for its programming`;
      if (d.route === "forward") return `${cmd} to ${room.name}, which passes it on to ${source?.name ?? "its current source"}`;
      return `${cmd} to ${room.name}`;
    },
  }), [writable, why, flash, colors, model, source, room.name]);

  // The touch screens' tiles: the room's menus, its favorites, Custom Buttons screens, a Neeo's
  // own buttons and On Screen when the room has an on-screen navigator.
  const favs = useLoad(() => (touch ? api.favorites(room.id).catch(() => null) : Promise.resolve(null)), [room.id, touch]);
  const touchMenus: ScreenMenu[] = useMemo(() => {
    if (!touch) return [];
    const out: ScreenMenu[] = [];
    const avIds = (list: string) => new Set(menus.find((m) => m.list === list)?.items.map((x) => x.id) ?? []);
    const watchIds = avIds("OrderedWatchList"), listenIds = avIds("OrderedListenList");
    const fl: Favorite[] = favs.data?.favorites ?? [];
    if (fl.length) {
      out.push({
        list: "oc:favorites", label: "Favorites",
        items: fl.map((f, i) => ({ id: f.item ?? -(i + 1), name: f.name, driver: null, on: f.item != null && f.item === selected, title: f.path })),
        pick: (it) => { if (watchIds.has(it.id)) pickSource("watch", it); else if (listenIds.has(it.id)) pickSource("listen", it); else say(`${it.name}: opens on the remote's screen`); },
      });
    }
    out.push(...menus);
    const agent = info?.custom_buttons.agent;
    for (const sc of info?.custom_buttons.screens ?? []) {
      out.push({
        list: `cb:${sc.id}`, label: sc.name || "Custom Buttons",
        items: sc.buttons.map((b) => ({ id: b.id, name: b.name, driver: null, title: `PRESS_BUTTON and RELEASE_BUTTON (ID ${b.id}) to ${agent?.name ?? "the Custom Buttons agent"}; not yet checked on a controller` })),
        pick: (it) => {
          if (!agent) return;
          const a: Available = { target: agent.id, targetName: agent.name, role: "agent", def: { name: "PRESS_BUTTON", description: "", params: [] }, evidence: null };
          const p = [{ name: "ID", type: "INTEGER", value: String(it.id) }];
          void send(a, p).then(() => send({ ...a, def: { ...a.def, name: "RELEASE_BUTTON" } }, p));
        },
      });
    }
    if (model === "neeo" && ownProps.data) {
      const items: ScreenItem[] = [];
      for (let n = 1; n <= 5; n++) {
        const name = ownProps.data.find((p) => p.name === `Button ${n} Name`)?.value?.trim();
        const act = ownProps.data.find((p) => p.name === `Button ${n} Room Action`)?.value ?? "None";
        if (name) items.push({ id: n, name, driver: null, note: act !== "None" ? act : undefined, title: ROOM_ACTION[act] ? `Fires ${commandFor(ROOM_ACTION[act], model)} in ${room.name}` : "Fires only the remote's own event" });
      }
      if (items.length) {
        out.push({ list: "oc:remote-buttons", label: "Remote buttons", items, pick: (it) => {
          const act = ownProps.data?.find((p) => p.name === `Button ${it.id} Room Action`)?.value ?? "None";
          if (ROOM_ACTION[act]) sendKey(ROOM_ACTION[act]); else say(`${it.name}: only the remote's own event`);
        } });
      }
    }
    const onscreen = room.connections.some((c) => c.classes.some((x) => /ONSCREEN/i.test(x)) && c.connected_to.length > 0);
    if (onscreen && yes(ownProps.data ?? undefined, "Show On Screen as Favorite", true)) {
      out.push({ list: "oc:onscreen", label: "On Screen", items: [{ id: 1, name: "Open on the TV", driver: null, title: `CONTROL4 to ${room.name}` }], pick: () => { say("Opens the on-screen navigator"); sendKey("control4"); } });
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [touch, menus, favs.data, info, model, ownProps.data, selected, room]);

  const wallpaper = useWallpaper(room.id);
  const clock = useClock();
  const screen = touch ? (
    <div className="rm-touch">
      <NavigatorScreen name={room.name} wallpaper={wallpaper} menus={touchMenus} open={navOpen} onOpen={setNavOpen} disabled={!writable} status={status} />
      {confirmOff && (
        <div className="rm-confirm" role="alertdialog" aria-label="Turn the room off">
          <b>Turn off {room.name}?</b>
          <div>
            <button type="button" onClick={() => setConfirmOff(false)}>Cancel</button>
            <button type="button" className="off" onClick={() => { setConfirmOff(false); sendKey("room_off"); }}>Turn off</button>
          </div>
        </div>
      )}
      {note && <div className="rm-toast">{note}</div>}
    </div>
  ) : (
    <SrDisplay color={model === "sr260"} room={room.name} status={status} clock={clock} note={note}
      heading={sr ? (srMenu ? srMenu.label : "Menus") : null}
      rows={srRows}
      at={sr?.at ?? 0} onRow={(i) => srPick(i)} reading={!loaded}
      volume={model === "sr260" && own?.settings.discrete_volume_bar !== false && truthy(v("HAS_DISCRETE_VOLUME")) && volume != null && volume >= 0 ? volume : null}
      muted={muted} />
  );

  const Body = { sr250: Sr250, sr260: Sr260, halo: Halo, neeo: Neeo }[model];
  return (
    <>
      <div className="control-head">
        <span className="insp-ic"><RemoteIcon size={22} /></span>
        <div className="control-title">
          <Dialog.Title className="dlg-title">{room.name} remote</Dialog.Title>
          <span className="dim small">{[room.path, own?.name].filter(Boolean).join(" · ")}</span>
        </div>
        <span className="grow" />
        <Tip text="Read the state now">
          <button className="icon-btn" aria-label="Refresh state" onClick={() => void read()}><RefreshCw size={14} strokeWidth={1.8} /></button>
        </Tip>
        <Dialog.Close asChild><button className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></button></Dialog.Close>
      </div>
      {!writable && (
        <div className="control-banner">
          <ReadOnlyLock name={shell.director?.name} />
          <span>{why} Switch it to “approve each write” in Settings › Directors to press it.</span>
        </div>
      )}
      <Tabs className="detail-tabs control-tabs" value={model} onChange={choose} tabs={MODELS.map((m) => ({
        id: m.id, label: <>{m.title}{bound.some((b) => b.model === m.id) && <span className="rc-count" title="This room has one">in room</span>}</>,
      }))} />
      <div className="control-body stage">
        <div className="rc-stage fit">
          <div className="rc-main">
            <RemoteCtx.Provider value={ctx}>
              <Fit>{() => <Body screen={screen} colors={colors} />}</Fit>
            </RemoteCtx.Provider>
          </div>
          <aside className="rc-side">
            <section className="control-card">
              <div className="control-card-head"><span>{room.name}</span><span className="spread dim small">{stateError ? "" : `every ${POLL_MS / 1000} s`}</span></div>
              {stateError ? <p className="err small flush-p">{stateError}</p> : (
                <div className="rm-facts">
                  <span>Power</span><b>{on == null ? "not reported" : on ? "On" : "Off"}</b>
                  <span>Source</span><b>{selected ? source?.name ?? nameOf(selected) : "none"}</b>
                  <span>Volume</span><b>{volume != null && volume >= 0 ? volume : "not reported"}{muted ? ", muted" : ""}</b>
                </div>
              )}
              {menuError && <p className="err small flush-p">Couldn't read the room's connections: {menuError}</p>}
              {hints.map((h) => <p key={h} className="dim small flush-p">{h}</p>)}
            </section>
            <RemoteSettings room={room} bound={bound} shell={shell} />
            <SentLog log={log} clear={() => setLog([])} />
            <p className="dim small flush-p rc-note">
              Keys: arrows, Enter, Backspace for Back, + and - for volume, M for mute, digits.
              {source?.available ? ` Dimmed keys aren't in ${source.name}'s command list; the room still passes them on.` : ""}
              {model === "halo" ? " The Halo's screen is drawn from the same room data as the Neeo's: no Halo driver was available to check it against." : ""}
            </p>
          </aside>
        </div>
      </div>
      <div className="control-foot">
        <span className="dim small">Each key goes straight to the room, which passes playback and navigation keys to its source. No approval card: presses change no project data.</span>
        <button className="act" onClick={onClose}>Done</button>
      </div>
    </>
  );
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

// ---- the SR remotes' text screen -----------------------------------------------------------------

function SrDisplay({ color, room, status, clock, note, heading, rows, at, onRow, volume, muted, reading }: {
  color: boolean; room: string; status: string; clock: string; note: string | null; heading: string | null; reading: boolean;
  rows: { key: string; label: string; on: boolean; i: number }[]; at: number; onRow: (i: number) => void; volume: number | null; muted: boolean;
}) {
  // Four lines, as the remotes have: the highlighted row stays in view.
  const first = Math.max(0, Math.min(at - 1, rows.length - 4));
  return (
    <div className={cx("rm-display", color ? "color" : "oled")} aria-label={`${room} on the remote's screen`}>
      <div className="rm-display-top"><b>{heading ?? room}</b><span>{clock}</span></div>
      {heading ? (
        <ul className="rm-display-list">
          {rows.slice(first, first + 4).map((r) => (
            <li key={r.key} className={cx(r.i === at && "at", r.on && "on")} onClick={() => onRow(r.i)}>{r.label}</li>
          ))}
          {!rows.length && <li className="none">{reading ? "Reading…" : "Nothing here"}</li>}
        </ul>
      ) : (
        <div className="rm-display-home">
          <span>{note ?? status}</span>
          <small>{note ? "" : "LIST for the room's menus"}</small>
        </div>
      )}
      {volume != null && (
        <div className="rm-display-vol" aria-label={`Volume ${volume}`}>
          {muted ? <VolumeX size={10} strokeWidth={2.4} /> : <Volume2 size={10} strokeWidth={2.4} />}
          <i style={{ width: `${Math.max(0, Math.min(100, volume))}%` }} />
        </div>
      )}
      {heading && note && <div className="rm-display-note">{note}</div>}
    </div>
  );
}

// ---- the bodies --------------------------------------------------------------------------------

interface BodyProps { screen: React.ReactNode; colors: boolean }

const Dpad = ({ ring }: { ring?: boolean }) => (
  <div className={cx("rm-dpad", ring && "ring")}>
    <RK k="up" className="up"><ChevronUp {...I} /></RK>
    <RK k="left" className="left"><ChevronLeft {...I} /></RK>
    <RK k="ok" className="ok">{ring ? "" : "OK"}</RK>
    <RK k="right" className="right"><ChevronRight {...I} /></RK>
    <RK k="down" className="down"><ChevronDown {...I} /></RK>
  </div>
);

const Rocker = ({ kind }: { kind: "vol" | "ch" }) => (
  <div className={cx("rm-rocker", kind)}>
    <RK k={kind === "vol" ? "volume_up" : "channel_up"}>+</RK>
    <span>{kind === "vol" ? "VOL" : "CH"}</span>
    <RK k={kind === "vol" ? "volume_down" : "channel_down"}>-</RK>
  </div>
);

const LETTERS = ["", "", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ"];
const Numbers = ({ letters, last }: { letters?: boolean; last: [React.ReactNode, React.ReactNode] }) => (
  <div className="rm-grid3 rm-num">
    {[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => <RK key={n} k={String(n)}>{n}{letters && LETTERS[n] && <small>{LETTERS[n]}</small>}</RK>)}
    {last[0]}
    <RK k="0">0</RK>
    {last[1]}
  </div>
);

function Sr260({ screen }: BodyProps) {
  return (
    <div className="rm-body sr260" aria-label="SR-260">
      <div className="rm-row end"><RK k="room_off" className="power"><Power {...I} />OFF</RK></div>
      <div className="rm-screen sr">{screen}</div>
      <div className="rm-row spread">
        <RK k="watch" className="wide">WATCH</RK>
        <RK k="control4" className="c4" label="Control4 (on-screen navigator)"><Tv {...I} /></RK>
        <RK k="listen" className="wide">LISTEN</RK>
      </div>
      <div className="rm-row">
        <RK k="list" label="List">LIST</RK>
        <RK k="custom_1" label="Custom 1">•</RK><RK k="custom_2" label="Custom 2">••</RK><RK k="custom_3" label="Custom 3">•••</RK>
      </div>
      <div className="rm-row">
        <RK k="guide">GUIDE</RK><RK k="page_up"><ChevronUp {...I} />PG</RK><RK k="page_down">PG<ChevronDown {...I} /></RK><RK k="prev">PREV</RK>
      </div>
      <div className="rm-nav"><Rocker kind="vol" /><Dpad /><Rocker kind="ch" /></div>
      <div className="rm-row">
        <RK k="mute"><VolumeX {...I} /></RK><RK k="info">INFO</RK><RK k="menu">MENU</RK><RK k="back">BACK</RK>
      </div>
      <div className="rm-transport">
        <RK k="rewind"><Rewind {...I} /></RK><RK k="dvr">DVR</RK><RK k="fast_forward"><FastForward {...I} /></RK>
        <RK k="skip_back"><SkipBack {...I} /></RK><RK k="play"><Play {...I} /></RK><RK k="skip_forward"><SkipForward {...I} /></RK>
        <RK k="record" className="rec"><Circle {...I} /></RK><RK k="pause"><Pause {...I} /></RK><RK k="stop"><Square {...I} /></RK>
      </div>
      <div className="rm-colors"><RK k="red" className="red" /><RK k="green" className="green" /><RK k="yellow" className="yellow" /><RK k="blue" className="blue" /></div>
      <Numbers last={[<RK key="s" k="star">*</RK>, <RK key="p" k="pound">#</RK>]} />
      <span className="rm-model">SR-260</span>
    </div>
  );
}

function Sr250({ screen }: BodyProps) {
  return (
    <div className="rm-body sr250" aria-label="SR-250">
      <div className="rm-row end"><RK k="room_off" className="power"><Power {...I} />ROOM OFF</RK></div>
      <div className="rm-screen sr">{screen}</div>
      <div className="rm-cluster">
        <RK k="watch" className="arc watch">WATCH</RK>
        <RK k="listen" className="arc listen">LISTEN</RK>
        <RK k="red" className="dot red" /><RK k="blue" className="dot blue" />
        <RK k="green" className="dot green" /><RK k="yellow" className="dot yellow" />
        <RK k="control4" className="four" label="Control4 (on-screen navigator)">4</RK>
      </div>
      <div className="rm-row center"><RK k="list" className="small" label="List">LIST</RK></div>
      <div className="rm-row">
        <RK k="guide">GUIDE</RK><RK k="prev">PREV</RK><RK k="page_up"><ChevronUp {...I} />PG</RK><RK k="page_down">PG<ChevronDown {...I} /></RK>
      </div>
      <div className="rm-nav"><Rocker kind="vol" /><Dpad /><Rocker kind="ch" /></div>
      <div className="rm-row">
        <RK k="mute"><VolumeX {...I} /></RK><RK k="info">INFO</RK><RK k="menu">MENU</RK><RK k="back" label="Cancel">CNCL</RK>
      </div>
      <div className="rm-transport">
        <RK k="play"><Play {...I} /></RK><RK k="skip_back"><SkipBack {...I} /></RK><RK k="skip_forward"><SkipForward {...I} /></RK>
        <RK k="pause"><Pause {...I} /></RK><RK k="rewind"><Rewind {...I} /></RK><RK k="fast_forward"><FastForward {...I} /></RK>
        <RK k="dvr">DVR</RK><RK k="stop"><Square {...I} /></RK><RK k="record" className="rec"><Circle {...I} /></RK>
      </div>
      <Numbers letters last={[<RK key="s" k="star">*<small>.</small></RK>, <RK key="p" k="pound">#<small>-</small></RK>]} />
      <span className="rm-model">SR-250</span>
    </div>
  );
}

function Halo({ screen, colors }: BodyProps) {
  const dot = (n: number, c: string) => <RK key={n} k={String(n)} className={cx(colors && `glow ${c}`)}>{n}</RK>;
  return (
    <div className="rm-body halo" aria-label="Halo">
      <div className="rm-edge"><RK k="room_off" className="edge" label="Room off"><Power {...I} /></RK></div>
      <div className="rm-sensor" aria-hidden="true" />
      <div className="rm-screen touch halo">{screen}</div>
      <div className="rm-row thin"><RK k="custom_1" className="bar" label="Custom 1" /><RK k="custom_2" className="bar" label="Custom 2" /><RK k="custom_3" className="bar" label="Custom 3" /></div>
      <div className="rm-row spread"><RK k="watch" className="wide">WATCH</RK><RK k="home" label="Home"><House {...I} /></RK><RK k="listen" className="wide">LISTEN</RK></div>
      <div className="rm-row spread"><RK k="back"><Undo2 {...I} /></RK><RK k="control4" label="On-screen navigator"><Tv {...I} /></RK><RK k="menu">MENU</RK></div>
      <div className="rm-nav"><Rocker kind="vol" /><Dpad ring /><Rocker kind="ch" /></div>
      <div className="rm-row spread"><RK k="mute"><VolumeX {...I} /></RK><RK k="mic" label="Voice"><Mic {...I} /></RK><RK k="prev">PREV</RK></div>
      <div className="rm-row spread"><RK k="page_up"><ChevronUp {...I} />PG</RK><RK k="guide">GUIDE</RK><RK k="page_down">PG<ChevronDown {...I} /></RK></div>
      <div className="rm-transport">
        <RK k="rewind"><Rewind {...I} /></RK><RK k="dvr">DVR</RK><RK k="fast_forward"><FastForward {...I} /></RK>
        <RK k="skip_back"><SkipBack {...I} /></RK><RK k="play"><Play {...I} /></RK><RK k="skip_forward"><SkipForward {...I} /></RK>
        <RK k="record" className="rec"><Circle {...I} /></RK><RK k="pause"><Pause {...I} /></RK><RK k="stop"><Square {...I} /></RK>
      </div>
      <div className="rm-grid3 rm-num">
        <RK k="1">1</RK>{dot(2, "red")}<RK k="3">3</RK>
        {dot(4, "green")}<RK k="5">5</RK>{dot(6, "yellow")}
        <RK k="7">7</RK>{dot(8, "blue")}<RK k="9">9</RK>
        <RK k="info"><Info {...I} /></RK><RK k="0">0</RK>
        <RK k="colors" className={cx("dots", colors && "on")} label="Colour keys"><i /><i /><i /><i /></RK>
      </div>
      <span className="rm-model">Halo</span>
    </div>
  );
}

function Neeo({ screen }: BodyProps) {
  return (
    <div className="rm-body neeo" aria-label="Neeo Remote">
      <div className="rm-screen touch neeo">{screen}</div>
      <div className="rm-row spread"><RK k="mute"><VolumeX {...I} /></RK><RK k="home" label="Home"><House {...I} /></RK><RK k="room_off" className="power" label="Power (room off)"><Power {...I} /></RK></div>
      <div className="rm-square">
        <Rocker kind="vol" />
        <div className="rm-square-mid">
          <RK k="menu" className="small">MENU</RK>
          <Dpad ring />
          <RK k="back" className="small">BACK</RK>
        </div>
        <Rocker kind="ch" />
      </div>
      <div className="rm-plain" aria-hidden="true" />
    </div>
  );
}

// ---- the room's own remotes: their settings ------------------------------------------------------

/** The settings of the remotes bound to the room. An SR remote's are commands Director sends it
 *  (DEFAULT_ROOM, SET_BUTTON_BEHAVIOR…, as Composer's Properties page does); a Neeo's or Halo's
 *  are its driver properties. Each change waits for approval. */
function RemoteSettings({ room, bound, shell }: { room: ItemDetail; bound: BoundRemote[]; shell: Shell }) {
  const [pick, setPick] = useState<number | null>(null);
  const r = bound.find((b) => b.id === pick) ?? bound[0];
  return (
    <section className="control-card">
      <div className="control-card-head"><RemoteIcon size={13} />Remotes in {room.name}</div>
      {!r ? (
        <p className="dim small flush-p">The project has no SR-250, SR-260, Neeo or Halo in this room. The remote here still controls the room.</p>
      ) : (
        <>
          {bound.length > 1 && (
            <Select value={String(r.id)} onValueChange={(v) => setPick(Number(v))} label="Remote"
              options={bound.map((b) => ({ value: String(b.id), label: `${b.name} (${modelInfo(b.model).title})` }))} />
          )}
          {bound.length === 1 && <p className="small flush-p"><b>{r.name}</b> <span className="dim">{modelInfo(r.model).title} · #{r.id}</span></p>}
          {r.model === "sr250" || r.model === "sr260" ? <SrSettings key={r.id} r={r} room={room} shell={shell} /> : <DriverSettings key={r.id} r={r} shell={shell} />}
        </>
      )}
    </section>
  );
}

const BEHAVIOR = [
  { value: "ShowDeviceList", label: "List the sources" },
  { value: "SelectMRU", label: "Pick the last source" },
  { value: "NoAction", label: "Do nothing" },
] as const;

function SrSettings({ r, room, shell }: { r: BoundRemote; room: ItemDetail; shell: Shell }) {
  const vars = useLoad(() => api.deviceState(r.id).then((s) => parseVariables(s.variables, r.id)).catch(() => null), [r.id, shell.rev]);
  const tree = useLoad(() => api.tree().catch(() => null), [shell.rev]);
  const v = (n: string) => stateOf(vars.data ?? [], n);
  // Blank while reading; "unknown" only when the remote doesn't have the variable.
  const unknown = vars.data === undefined ? "Reading…" : vars.data === null ? "couldn't read" : "unknown";
  const w = shell.writable;
  const sr260 = r.model === "sr260";
  const cmd = (command: string, params: CommandParam[], what: string) =>
    void shell.propose([{ op: "send_command", device: r.id, command, params }], `${r.name}: ${what}.`);
  const rooms = useMemo(() => {
    const out: { value: string; label: string }[] = [];
    const walk = (n: TreeNode) => { if (n.kind === "room") out.push({ value: String(n.id), label: n.name }); n.children.forEach(walk); };
    if (tree.data?.tree) walk(tree.data.tree);
    return out;
  }, [tree.data]);
  const motion = sr260
    ? [{ value: "0", label: "Off" }, { value: "3", label: "Low" }, { value: "2", label: "Medium" }, { value: "1", label: "High" }]
    : [{ value: "0", label: "Off" }, { value: "1", label: "On" }];
  return (
    <div className="rm-settings">
      <label>Watch and Listen</label>
      <Select value={r.settings.button_behavior ?? "ShowDeviceList"} disabled={!w} label="Watch and Listen buttons" options={BEHAVIOR}
        onValueChange={(b) => cmd("SET_BUTTON_BEHAVIOR", [{ name: "BEHAVIOR", type: "INTEGER", value: b }], `Watch and Listen ${BEHAVIOR.find((x) => x.value === b)?.label.toLowerCase()}`)} />
      <label>Home room</label>
      <Select value={String(room.id)} disabled={!w || !rooms.length} label="Home room" options={rooms.length ? rooms : [{ value: String(room.id), label: room.name }]}
        onValueChange={(id) => cmd("DEFAULT_ROOM", [{ name: "DEFAULT_ROOM", type: "INTEGER", value: id }], `home room ${rooms.find((x) => x.value === id)?.label ?? id}`)} />
      {sr260 && <>
        <label>Volume bar</label>
        <Select value={r.settings.discrete_volume_bar === false ? "False" : "True"} disabled={!w} label="Volume bar"
          options={[{ value: "True", label: "Shown" }, { value: "False", label: "Hidden" }]}
          onValueChange={(x) => cmd("SET_DISPLAY_VOLUME_BAR", [{ name: "enabled", type: "STRING", value: x }], `volume bar ${x === "True" ? "shown" : "hidden"}`)} />
      </>}
      <label>Wake on motion</label>
      <Select value={v("WAKE_ON_MOTION") ?? ""} placeholder={unknown} disabled={!w} label="Wake on motion" options={motion}
        onValueChange={(x) => cmd("SET_WAKE_ON_MOTION", [{ name: "level", type: "INTEGER", value: x }], `wake on motion ${motion.find((m) => m.value === x)?.label.toLowerCase()}`)} />
      <NumSetting label="Display backlight" value={v("DISPLAY_BACKLIGHT_LEVEL")} placeholder={unknown} disabled={!w} onSet={(x) => cmd("SET_BACKLIGHT_LEVEL", [{ name: "LEVEL", type: "INTEGER", value: x }], `display backlight ${x}`)} />
      <NumSetting label="Awake time (s)" value={v("AWAKE_TIME")} placeholder={unknown} disabled={!w} onSet={(x) => cmd("SET_LIST_TIMEOUT", [{ name: "TIMEOUT", type: "INTEGER", value: x }], `awake time ${x} s`)} />
      <NumSetting label="Check-in interval" value={v("CHECKING_INTERVAL_TIME")} placeholder={unknown} disabled={!w} onSet={(x) => cmd("SET_CHECK_IN_INTERVAL_TIMEOUT", [{ name: "TIMEOUT", type: "INTEGER", value: x }], `check-in interval ${x}`)} />
      {v("BATTERY_LEVEL") != null && <><label>Battery</label><span className="small">{v("BATTERY_LEVEL")}%</span></>}
    </div>
  );
}

function NumSetting({ label, value, placeholder, disabled, onSet }: { label: string; value: string | null; placeholder: string; disabled: boolean; onSet: (v: string) => void }) {
  const [text, setText] = useState(value ?? "");
  useEffect(() => setText(value ?? ""), [value]);
  const ok = /^\d+$/.test(text.trim()) && text.trim() !== (value ?? "");
  return (
    <>
      <label>{label}</label>
      <span className="rm-num-set">
        <input type="number" min={0} value={text} placeholder={placeholder} disabled={disabled} aria-label={label} onChange={(e) => setText(e.target.value)}
               onKeyDown={(e) => { if (e.key === "Enter" && ok) onSet(text.trim()); }} />
        <button className="act small" disabled={disabled || !ok} onClick={() => onSet(text.trim())}>Set</button>
      </span>
    </>
  );
}

// Facts a Neeo shows but nobody sets, and properties left out.
const DRIVER_FACTS = ["Battery Level", "Firmware Version", "Last Communication", "Remote ID"];
const DRIVER_SKIP = /^(Debug Mode|Edit Remote ID|Remote ID Warning|Assigned User Selector)$/;

/** A Neeo's or Halo's settings: its driver's properties, each change approved as a property change. */
function DriverSettings({ r, shell }: { r: BoundRemote; shell: Shell }) {
  const d = useLoad(() => api.item(r.id), [r.id, shell.rev]);
  const w = shell.writable;
  if (d.error) return <p className="err small flush-p">{d.error}</p>;
  if (!d.data) return <p className="dim small flush-p">Reading {r.name}…</p>;
  const props = d.data.properties;
  const editable = props.filter((p) => !p.readonly && !DRIVER_SKIP.test(p.name));
  const facts = props.filter((p) => DRIVER_FACTS.includes(p.name) && p.value);
  const set = (p: PropertyView, value: string) => void shell.propose([{ op: "set_property", device: r.id, name: p.name, value }], `${r.name}: ${p.name} ${value}.`);
  return (
    <div className="rm-settings">
      {editable.map((p) => p.options?.length ? (
        <SettingRow key={p.name} label={p.name}>
          <Select value={p.value} disabled={!w} label={p.name} options={p.options.map((o) => ({ value: o, label: o }))} onValueChange={(x) => set(p, x)} />
        </SettingRow>
      ) : (
        <TextSetting key={p.name} p={p} disabled={!w} onSet={(x) => set(p, x)} />
      ))}
      {facts.map((p) => <SettingRow key={p.name} label={p.name}><span className="small mono">{p.value}</span></SettingRow>)}
      {!editable.length && <p className="dim small flush-p">Its driver has no settings to change.</p>}
      {r.model === "halo" && <p className="dim small flush-p">No Halo driver was available to check these against: they are whatever its driver lists.</p>}
    </div>
  );
}

const SettingRow = ({ label, children }: { label: string; children: React.ReactNode }) => <><label>{label}</label>{children}</>;

function TextSetting({ p, disabled, onSet }: { p: PropertyView; disabled: boolean; onSet: (v: string) => void }) {
  const [text, setText] = useState(p.value);
  useEffect(() => setText(p.value), [p.value]);
  return (
    <SettingRow label={p.name}>
      <span className="rm-num-set">
        <input value={text} disabled={disabled} aria-label={p.name} onChange={(e) => setText(e.target.value)}
               onKeyDown={(e) => { if (e.key === "Enter" && text !== p.value) onSet(text); }} />
        <button className="act small" disabled={disabled || text === p.value} onClick={() => onSet(text)}>Set</button>
      </span>
    </SettingRow>
  );
}
