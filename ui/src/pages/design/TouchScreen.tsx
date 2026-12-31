/** A room's touch screen: the room as a touch panel or the on-screen navigator presents it,
 *  built from the project's own rooms and lists (Watch, Listen, Lights, Comfort, Security…) with
 *  the house's names, and worked by tapping it.
 *
 *  Practice (the default) sends nothing: a tap changes only the picture, and the log lists what
 *  Live would have sent. Live sends each tap at once through `send_command`, the path Room
 *  controls uses, and says so on and around the screen. Tap markers and the large and full
 *  screen sizes are for showing it to others on a shared screen. Not here: menus' settings
 *  (Room › Navigator) and the handheld remotes (RemoteControl.tsx). */

import * as Dialog from "@radix-ui/react-dialog";
import {
  Blinds, Cctv, ChevronDown, ChevronUp, CircleDot, Expand, LayoutGrid, Flame, Lightbulb, Maximize2, Minimize2, Minus, MousePointerClick, Plus, Power, ShieldCheck, Snowflake,
  Sparkles, Square, Thermometer, ToggleRight, Volume2, VolumeX, X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type CommandParam, type ItemDetail, type SourceContentItem } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Switch } from "../../components/controls";
import { ReadOnlyLock } from "../../components/shell";
import { commandsOf, fillParams, findCommand, isOn, numberOf, parseVariables, roomCommands, stateOf, type Available, type LiveVar } from "../../lib/control";
import type { Shell } from "../../lib/shell";
import {
  isBuiltIn, levelPress, lightOf, lightTap, modePresses, NO_PRACTICE, relayPresses, scenePress, setpointPress, shadePress, simDevice, simLight, simOff, simPick,
  stateLine, tapKindOf, thermostatOf, type DeviceSim, type Practice, type Press, type ShadeMove, type TapKind,
} from "../../lib/touch";
import { cx, useLoad } from "../../lib/ui";
import { POLL_MS, SentLog, useHeld, useRoomMenus, useSender } from "./DeviceControl";
import { NavigatorScreen, useWallpaper, type ScreenItem, type ScreenMenu } from "./RoomNavigator";

/** Tiles read every device in the open menu; a little slower than one panel's state. */
const TILE_POLL_MS = 5000;
/** How long a tap marker stays. */
const MARK_MS = 750;
/** A menu lists at most this many devices with live state; the rest are drawn without it. */
const MAX_TILES = 48;

type PressFn = (p: Press | null, picture?: () => void) => void;

export function TouchScreen({ room, shell, onClose }: { room: number | null; shell: Shell; onClose: () => void }) {
  const [large, setLarge] = useState(false);
  return (
    <Dialog.Root open={room != null} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className={cx("dlg control touch", large && "large")} aria-describedby={undefined}
                        onOpenAutoFocus={(e) => { e.preventDefault(); (e.currentTarget as HTMLElement | null)?.focus(); }}>
          {room != null && <Loader key={room} id={room} shell={shell} large={large} setLarge={setLarge} onClose={onClose} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Loader({ id, ...rest }: { id: number; shell: Shell; large: boolean; setLarge: (v: boolean) => void; onClose: () => void }) {
  const room = useLoad(() => api.item(id), [id]);
  if (!room.data) {
    return (
      <>
        <Dialog.Title className="sr-only">Touch screen</Dialog.Title>
        {room.error ? <div className="control-body"><p className="err">{room.error}</p></div> : <div className="loading"><Spinner size="lg" /><span>Reading the room…</span></div>}
      </>
    );
  }
  return <Stage room={room.data} {...rest} />;
}

function Stage({ room, shell, large, setLarge, onClose }: { room: ItemDetail; shell: Shell; large: boolean; setLarge: (v: boolean) => void; onClose: () => void }) {
  const writable = shell.writable;
  const [mode, setMode] = useState<"practice" | "live">("practice");
  const live = mode === "live" && writable;
  const [taps, setTaps] = useState(false);
  const [sim, setSim] = useState<Practice>(NO_PRACTICE);
  const [open, setOpen] = useState<string | null>(null);
  const wallpaper = useWallpaper(room.id);
  const director = shell.director?.name ?? "this Director";

  // Each mode starts from the room as it really is.
  const switchMode = (m: "practice" | "live") => { setMode(m); setSim(NO_PRACTICE); };
  useEffect(() => { if (!writable) setMode("practice"); }, [writable]);

  // ---- the room's own state ----
  const [roomVars, setRoomVars] = useState<LiveVar[]>([]);
  const readRoom = useCallback(async () => {
    try {
      setRoomVars(parseVariables((await api.deviceState(room.id)).variables, room.id));
    } catch { /* drawn as not reported */ }
  }, [room.id]);
  useEffect(() => {
    void readRoom();
    if (!live) return;
    const t = setInterval(() => { if (!document.hidden) void readRoom(); }, POLL_MS);
    return () => clearInterval(t);
  }, [readRoom, live]);

  // Reads after a send: the room now, the open menu's tiles on their next tick.
  const [tick, setTick] = useState(0);
  const afterSend = useCallback(() => { void readRoom(); setTick((t) => t + 1); }, [readRoom]);
  const { log, setLog, send } = useSender(afterSend);
  const practiceSeq = useRef(0);
  const press: PressFn = useCallback((p, picture) => {
    if (!p) return;
    if (live) { void send(p.a, p.params); return; }
    picture?.();
    const n = -(++practiceSeq.current);
    setLog((l) => [{ n, at: new Date().toISOString(), target: p.a.targetName, command: p.a.def.name, params: p.params, state: "ok" as const, reply: "practice, not sent", count: 1 }, ...l].slice(0, 40));
  }, [live, send, setLog]);

  const rv = (n: string) => stateOf(roomVars, n);
  const video = numberOf(rv("CURRENT_VIDEO_DEVICE")) ?? 0, audio = numberOf(rv("CURRENT_AUDIO_DEVICE")) ?? 0;
  const [held, hold] = useHeld<{ kind: "watch" | "listen"; id: number } | null>(null);
  const realOn = held ? true : rv("POWER_STATE") == null ? null : isOn(rv("POWER_STATE"));
  const realWatch = held?.kind === "watch" ? held.id : held ? 0 : video;
  const realListen = held?.kind === "listen" ? held.id : held ? 0 : (video ? 0 : audio);
  const watching = live ? realWatch : sim.watching ?? realWatch;
  const listening = live ? realListen : sim.listening ?? realListen;
  const on = live ? realOn : sim.off != null ? !sim.off : realOn;
  const realVolume = numberOf(rv("CURRENT_VOLUME"));
  const volume = live ? realVolume : sim.volume ?? realVolume;
  const muted = live ? isOn(rv("IS_MUTED")) : sim.muted ?? isOn(rv("IS_MUTED"));

  const roomAv = useMemo(() => roomCommands(room), [room]);
  const rf = (...n: string[]) => findCommand(roomAv, ...n);
  const roomPress = (a: Available | undefined, params: CommandParam[] = []): Press | null => (a ? { a, params } : null);

  const pick = (kind: "watch" | "listen", s: ScreenItem) => {
    const a = rf(kind === "watch" ? "SELECT_VIDEO_DEVICE" : "SELECT_AUDIO_DEVICE");
    if (!a) return;
    if (live) hold({ kind, id: s.id });
    const params = fillParams(a.def, [[/device/i, () => String(s.id)]], [{ name: "deviceid", type: "INTEGER", value: String(s.id) }]);
    press({ a, params }, () => setSim((p) => simPick(p, kind, s.id)));
  };
  const rm = useRoomMenus(room, { watching, listening, pick, onPlay: (kind, s) => { if (live) hold({ kind, id: s.id }); } });

  // An app, channel or station in practice: the steps playing it would send, logged, not sent.
  const practicePlay = (kind: "watch" | "listen", it: ScreenItem, c: SourceContentItem) => {
    const steps = c.steps.length ? c.steps : [{ device: room.id, command: kind === "watch" ? "SELECT_VIDEO_DEVICE" : "SELECT_AUDIO_DEVICE", params: [{ name: "deviceid", type: "INTEGER", value: String(it.id) }] }];
    steps.forEach((st, i) => {
      const a: Available = { target: st.device, targetName: st.device === room.id ? room.name : rm.nameOf(st.device), role: "device", def: { name: st.command, description: "", params: [] }, evidence: null };
      press({ a, params: st.params }, i === 0 ? () => setSim((p) => simPick(p, kind, it.id)) : undefined);
    });
  };

  const onSim = useCallback((id: number, c: DeviceSim) => setSim((p) => simDevice(p, id, c)), []);
  const menus: ScreenMenu[] = rm.menus.map((m): ScreenMenu => {
    const kind = tapKindOf(m.list);
    if (kind === "watch" || kind === "listen") return live ? m : { ...m, play: (it: ScreenItem, c: SourceContentItem) => practicePlay(kind, it, c) };
    return { ...m, body: <Tiles key={m.list} kind={kind} items={m.items} live={live} tick={tick} sims={sim.devices} onSim={onSim} press={press} /> };
  });
  const playing = !on ? null : watching ? rm.nameOf(watching) : listening ? rm.nameOf(listening) : null;
  const status = on == null ? "State not reported" : !on ? "Off" : playing ? `${watching ? "Watching" : "Listening to"} ${playing}` : "On";

  // ---- volume and room off ----
  const step = (d: 1 | -1) => press(roomPress(rf(d > 0 ? "PULSE_VOL_UP" : "PULSE_VOL_DOWN")),
    () => setSim((p) => ({ ...p, volume: Math.max(0, Math.min(100, (p.volume ?? realVolume ?? 40) + d)) })));
  const mute = () => press(roomPress(rf("MUTE_TOGGLE") ?? (muted ? rf("MUTE_OFF") : rf("MUTE_ON"))), () => setSim((p) => ({ ...p, muted: !muted })));
  const off = () => press(roomPress(rf("ROOM_OFF")), () => setSim(simOff));

  // ---- taps, sizes ----
  const frame = useRef<HTMLDivElement>(null);
  const [marks, setMarks] = useState<{ id: number; x: number; y: number }[]>([]);
  const markSeq = useRef(0);
  const mark = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!taps) return;
    const r = e.currentTarget.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const m = { id: ++markSeq.current, x: ((e.clientX - r.left) / r.width) * 100, y: ((e.clientY - r.top) / r.height) * 100 };
    setMarks((ms) => [...ms.slice(-12), m]);
    window.setTimeout(() => setMarks((ms) => ms.filter((x) => x.id !== m.id)), MARK_MS);
  };
  const [full, setFull] = useState(false);
  useEffect(() => {
    const f = () => setFull(!!frame.current && document.fullscreenElement === frame.current);
    document.addEventListener("fullscreenchange", f);
    return () => document.removeEventListener("fullscreenchange", f);
  }, []);
  const canFull = typeof document !== "undefined" && document.fullscreenEnabled;
  const toggleFull = () => {
    if (document.fullscreenElement) void document.exitFullscreen();
    // A webview that won't go full screen gets the whole window instead.
    else void frame.current?.requestFullscreen().catch(() => setLarge(true));
  };

  // In the window-filling size the log only takes room once there is something in it.
  const side = !large || log.length > 0;

  return (
    <>
      <div className="control-head">
        <span className="insp-ic ts-ic"><TabletIcon size={22} /></span>
        <div className="control-title">
          <Dialog.Title className="dlg-title">{room.name} touch screen</Dialog.Title>
          <span className="dim small">{[room.path, live ? `Live on ${director}` : "Practice"].filter(Boolean).join(" · ")}</span>
        </div>
        <span className="grow" />
        <div className="ts-modes" role="radiogroup" aria-label="Mode">
          <button type="button" role="radio" aria-checked={!live} className={cx("ts-mode", !live && "on")} onClick={() => switchMode("practice")}
                  title="Taps change only the picture; nothing is sent">Practice</button>
          <Tip text={writable ? undefined : `${director} is read-only: Live needs “approve each write” in Settings › Directors`}>
            <span className="ts-mode-wrap">
              <button type="button" role="radio" aria-checked={live} className={cx("ts-mode", "live", live && "on")} disabled={!writable} onClick={() => switchMode("live")}
                      title={writable ? `Taps send the room's commands to ${director}` : undefined}>
                <CircleDot size={12} strokeWidth={2.4} />Live
              </button>
            </span>
          </Tip>
        </div>
        <label className="ts-opt" title="Mark each tap on the screen, for people following along">
          <MousePointerClick size={14} strokeWidth={1.8} />Taps<Switch checked={taps} onCheckedChange={setTaps} label="Show taps" />
        </label>
        <Tip text={large ? "Back to the dialog's size" : "Fill the window"}>
          <button type="button" className="icon-btn" aria-label={large ? "Smaller" : "Larger"} aria-pressed={large} onClick={() => setLarge(!large)}>
            {large ? <Minimize2 size={15} strokeWidth={1.8} /> : <Maximize2 size={15} strokeWidth={1.8} />}
          </button>
        </Tip>
        {canFull && (
          <Tip text="Full screen (Esc leaves)">
            <button type="button" className="icon-btn" aria-label="Full screen" onClick={toggleFull}><Expand size={15} strokeWidth={1.8} /></button>
          </Tip>
        )}
        <Dialog.Close asChild><button type="button" className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></button></Dialog.Close>
      </div>

      <div className={cx("ts-banner", live ? "live" : "practice")} role="status">
        {live
          ? <><CircleDot size={13} strokeWidth={2.4} /><b>Live.</b><span>Each tap sends the room's command to {director} now, as the room's own screens do.</span></>
          : !writable
            ? <><ReadOnlyLock name={shell.director?.name} /><span>Practice only: {director} is read-only, so nothing can be sent. Taps change the picture.</span></>
            : <><span className="ts-dot" /><b>Practice.</b><span>Nothing is sent. Taps change only the picture; the log shows what Live would send.</span></>}
      </div>

      <div className={cx("control-body ts-body", !side && "solo")}>
        <div className="ts-stage">
          <div ref={frame} className={cx("ts-frame", live && "live", full && "full")} onPointerDownCapture={mark}>
            <NavigatorScreen name={room.name} wallpaper={wallpaper} menus={menus} open={open} onOpen={setOpen} status={status}
              corner={rf("ROOM_OFF") && (
                <button type="button" className={cx("ts-glass ts-off", on === false && "on")} onClick={off} aria-label="Room off"><Power size={14} strokeWidth={2.2} />Off</button>
              )}
              footer={
                <div className="ts-vol">
                  <div className="ts-now">
                    <b>{playing ?? (on === false ? "Room is off" : "Nothing playing")}</b>
                    <small>{volume != null && volume >= 0 ? `Volume ${volume}${muted ? ", muted" : ""}` : muted ? "Muted" : "Volume"}</small>
                  </div>
                  {volume != null && volume >= 0 && <span className="ts-vol-bar" aria-hidden="true"><span style={{ width: `${Math.min(100, volume)}%` }} /></span>}
                  <span className="grow" />
                  {rf("PULSE_VOL_DOWN") && <button type="button" className="ts-glass ts-round" aria-label="Volume down" onClick={() => step(-1)}><Minus size={17} strokeWidth={2} /></button>}
                  {rf("PULSE_VOL_UP") && <button type="button" className="ts-glass ts-round" aria-label="Volume up" onClick={() => step(1)}><Plus size={17} strokeWidth={2} /></button>}
                  <button type="button" className={cx("ts-glass ts-round", muted && "on")} aria-label={muted ? "Unmute" : "Mute"} aria-pressed={muted} onClick={mute}>
                    {muted ? <VolumeX size={17} strokeWidth={2} /> : <Volume2 size={17} strokeWidth={2} />}
                  </button>
                </div>
              } />
            {live && <span className="ts-live-tag" aria-hidden="true"><CircleDot size={10} strokeWidth={3} />Live</span>}
            {marks.map((m) => <span key={m.id} className="ts-tap" style={{ left: `${m.x}%`, top: `${m.y}%` }} aria-hidden="true" />)}
          </div>
          {rm.error && <p className="err small flush-p">Couldn't read the room's connections: {rm.error}</p>}
          {rm.playError && <p className="err small flush-p">{rm.playError}</p>}
          {rm.hints.map((h) => <p key={h} className="dim small flush-p">{h}</p>)}
        </div>
        {side && (
          <aside className="ts-side">
            {log.length ? <SentLog log={log} clear={() => setLog([])} /> : (
              <p className="dim small flush-p">Tap the screen. {live ? "What each tap sends shows here with Director's reply." : "What each tap would send shows here."}</p>
            )}
          </aside>
        )}
      </div>
      <div className="control-foot">
        <span className="dim small">{live ? "Live taps go straight to the devices, like Room controls: no approval card, and they change no project data." : "Practice never talks to the controller beyond reading state."}</span>
        <button type="button" className="act" onClick={onClose}>Done</button>
      </div>
    </>
  );
}

/** A touch panel, for menus and buttons. */
export function TabletIcon({ size = 16, strokeWidth = 1.8 }: { size?: number; strokeWidth?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={strokeWidth} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="2.5" y="5" width="19" height="14" rx="2.5" /><rect x="5.5" y="8" width="13" height="8" rx="1" /><path d="M20 12h.01" />
    </svg>
  );
}

// ---- a menu's tiles ---------------------------------------------------------------------------------

interface Loaded {
  /** The item and its proxies, where its commands and state live. */
  ids: number[];
  items: ItemDetail[];
}

/** Lights, thermostats, shades, relays and the rest: a tile per device, with its state and the
 *  taps it takes. Read while the menu is open; every few seconds in Live. */
function Tiles({ kind, items, live, tick, sims, onSim, press }: {
  kind: TapKind; items: ScreenItem[]; live: boolean; tick: number; sims: Record<number, DeviceSim>;
  onSim: (id: number, c: DeviceSim) => void; press: PressFn;
}) {
  const ids = useMemo(() => items.filter((it) => !isBuiltIn(it.id)).slice(0, MAX_TILES).map((it) => it.id), [items]);
  const key = ids.join(",");
  const [loaded, setLoaded] = useState<Record<number, Loaded | null> | null>(null);
  useEffect(() => {
    let gone = false;
    (async () => {
      const out: Record<number, Loaded | null> = {};
      await Promise.all(ids.map(async (id) => {
        try {
          const d = await api.item(id);
          const proxies = d.kind === "device" ? await Promise.all(d.children.filter((c) => c.kind === "proxy").map((c) => api.item(c.id))) : [];
          out[id] = { ids: [d.id, ...proxies.map((x) => x.id)], items: [d, ...proxies] };
        } catch {
          out[id] = null;
        }
      }));
      if (!gone) setLoaded(out);
    })();
    return () => { gone = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const [vars, setVars] = useState<Record<number, LiveVar[]>>({});
  useEffect(() => {
    if (!loaded) return;
    let gone = false;
    const read = async () => {
      const out: Record<number, LiveVar[]> = {};
      await Promise.all(Object.entries(loaded).map(async ([id, x]) => {
        if (!x) return;
        try {
          out[Number(id)] = (await Promise.all(x.ids.map(async (i) => parseVariables((await api.deviceState(i)).variables, i)))).flat();
        } catch { /* drawn as not reported */ }
      }));
      if (!gone) setVars(out);
    };
    void read();
    const t = live ? setInterval(() => { if (!document.hidden) void read(); }, TILE_POLL_MS) : undefined;
    return () => { gone = true; clearInterval(t); };
  }, [loaded, live, tick]);

  return (
    <div className={cx("ts-tiles", kind === "thermostat" && "wide")}>
      {items.map((it) => {
        const x = loaded?.[it.id];
        const v = vars[it.id] ?? [];
        // Null while reading; past MAX_TILES, or unreadable, there is nothing to send.
        const available = x ? commandsOf(x.items, v).filter((a) => !a.unsupported) : loaded || isBuiltIn(it.id) ? [] : null;
        const props: TileProps = { item: it, available, vars: v, sim: sims[it.id], onSim: (c) => onSim(it.id, c), press };
        if (isBuiltIn(it.id)) return <InfoTile key={it.id} {...props} kind="show" note="Shown by the controller" />;
        switch (kind) {
          case "light": return <LightTile key={it.id} {...props} />;
          case "thermostat": return <ThermostatTile key={it.id} {...props} />;
          case "shade": return <ShadeTile key={it.id} {...props} />;
          case "relay": return <RelayTile key={it.id} {...props} />;
          case "scene": return <SceneTile key={it.id} {...props} />;
          case "security": return <InfoTile key={it.id} {...props} kind={kind} note="Arm and disarm on the panel: it asks for the code" />;
          default: return <InfoTile key={it.id} {...props} kind={kind} />;
        }
      })}
    </div>
  );
}

interface TileProps {
  item: ScreenItem;
  /** What it takes; null while reading. */
  available: Available[] | null;
  vars: LiveVar[];
  sim?: DeviceSim;
  onSim: (c: DeviceSim) => void;
  press: PressFn;
}

const where = (it: ScreenItem) => (it.note ? <small className="ts-where">{it.note}</small> : null);

function LightTile({ item, available, vars, sim, onSim, press }: TileProps) {
  const st = lightOf(vars, sim);
  const tap = available ? lightTap(available, st.on) : null;
  const dims = !!available && !!levelPress(available, 0);
  const [drag, setDrag] = useState<number | null>(null);
  const level = drag ?? st.level ?? (st.on ? 100 : 0);
  const commit = () => {
    if (drag == null || !available) return;
    const p = levelPress(available, drag);
    setDrag(null);
    if (p) press(p, () => onSim(simLight(p, st)));
  };
  const line = st.on == null ? (available === null ? "Reading…" : "State not reported") : st.on ? (st.level != null ? `On, ${st.level}%` : "On") : "Off";
  return (
    <div className={cx("ts-tile", st.on && "on")}>
      <button type="button" className="ts-tile-main" disabled={!tap} title={tap ? `${tap.a.def.name} to ${tap.a.targetName}` : "No on or off command to send"}
              onClick={() => press(tap, () => tap && onSim(simLight(tap, st)))}>
        <span className="ts-tile-ic"><Lightbulb size={20} strokeWidth={1.9} /></span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{line}</small>{where(item)}</span>
      </button>
      {dims && (
        <input type="range" className="ts-level" min={0} max={100} step={1} value={level} aria-label={`${item.name} level`}
               onChange={(e) => setDrag(Number(e.target.value))} onPointerUp={commit} onKeyUp={commit} onBlur={commit} />
      )}
    </div>
  );
}

function ThermostatTile({ item, available, vars, sim, onSim, press }: TileProps) {
  const t = thermostatOf(vars, sim);
  const unit = `°${t.scale}`;
  const av = available ?? [];
  const row = (which: "heat" | "cool" | "single", label: string, icon: React.ReactNode, value: number | null) => {
    if (!findCommand(av, which === "heat" ? "SET_SETPOINT_HEAT" : which === "cool" ? "SET_SETPOINT_COOL" : "SET_SETPOINT_SINGLE")) return null;
    const go = (d: number) => {
      if (value == null) return;
      const p = setpointPress(av, which, value + d);
      const v = value + d;
      press(p, () => onSim(which === "heat" ? { heat: v } : which === "cool" ? { cool: v } : { single: v }));
    };
    return (
      <div className="ts-set">
        <span className="ts-set-label">{icon}{label}</span>
        <button type="button" className="ts-glass ts-round small" aria-label={`${label} lower`} disabled={value == null} onClick={() => go(-1)}><ChevronDown size={15} strokeWidth={2.2} /></button>
        <span className="ts-set-v">{value ?? "--"}{unit}</span>
        <button type="button" className="ts-glass ts-round small" aria-label={`${label} higher`} disabled={value == null} onClick={() => go(1)}><ChevronUp size={15} strokeWidth={2.2} /></button>
      </div>
    );
  };
  const single = findCommand(av, "SET_SETPOINT_SINGLE");
  const modes = modePresses(av);
  return (
    <div className={cx("ts-tile ts-tstat", t.running)}>
      <div className="ts-tstat-head">
        <span className="ts-tile-ic"><Thermometer size={20} strokeWidth={1.9} /></span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{available === null ? "Reading…" : t.running === "heat" ? "Heating" : t.running === "cool" ? "Cooling" : t.mode ?? "Idle"}</small>{where(item)}</span>
        <span className="ts-temp">{t.temp ?? "--"}<small>{unit}</small></span>
      </div>
      {single ? row("single", "Set to", <Thermometer size={13} strokeWidth={2} />, t.single) : (
        <>
          {row("heat", "Heat to", <Flame size={13} strokeWidth={2} />, t.heat)}
          {row("cool", "Cool to", <Snowflake size={13} strokeWidth={2} />, t.cool)}
        </>
      )}
      {modes.length > 0 && (
        <div className="ts-seg" role="radiogroup" aria-label={`${item.name} mode`}>
          {modes.map((m) => (
            <button key={m.mode} type="button" role="radio" aria-checked={eq(t.mode, m.mode)} className={cx("ts-seg-btn", eq(t.mode, m.mode) && "on")}
                    onClick={() => press(m.press, () => onSim({ mode: m.mode }))}>{m.mode}</button>
          ))}
        </div>
      )}
    </div>
  );
}

const eq = (a: string | null | undefined, b: string) => (a ?? "").trim().toLowerCase() === b.trim().toLowerCase();

const SHADE_SIM: Record<ShadeMove, string> = { open: "Open", stop: "Stopped", close: "Closed" };

function ShadeTile({ item, available, vars, sim, onSim, press }: TileProps) {
  const av = available ?? [];
  const moves: [ShadeMove, string, React.ReactNode][] = [
    ["open", "Open", <ChevronUp key="o" size={15} strokeWidth={2.2} />], ["stop", "Stop", <Square key="s" size={12} strokeWidth={2.4} />], ["close", "Close", <ChevronDown key="c" size={15} strokeWidth={2.2} />],
  ];
  const shown = moves.map(([m, label, icon]) => ({ m, label, icon, p: shadePress(av, m) })).filter((x) => x.p);
  return (
    <div className="ts-tile">
      <div className="ts-tile-main static">
        <span className="ts-tile-ic"><Blinds size={20} strokeWidth={1.9} /></span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{available === null ? "Reading…" : stateLine(vars, sim) ?? "State not reported"}</small>{where(item)}</span>
      </div>
      {shown.length > 0 && (
        <div className="ts-seg">
          {shown.map((x) => <button key={x.m} type="button" className="ts-seg-btn" onClick={() => press(x.p, () => onSim({ state: SHADE_SIM[x.m] }))}>{x.icon}{x.label}</button>)}
        </div>
      )}
    </div>
  );
}

function RelayTile({ item, available, vars, sim, onSim, press }: TileProps) {
  const buttons = relayPresses(available ?? []);
  const now = stateLine(vars, sim);
  return (
    <div className="ts-tile">
      <div className="ts-tile-main static">
        <span className="ts-tile-ic"><ToggleRight size={20} strokeWidth={1.9} /></span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{available === null ? "Reading…" : now ?? "State not reported"}</small>{where(item)}</span>
      </div>
      {buttons.length > 0 && (
        <div className="ts-seg">
          {buttons.map((b) => (
            <button key={b.label} type="button" className="ts-seg-btn"
                    onClick={() => press(b.press, () => onSim({ state: b.label === "Toggle" ? (now === "Open" ? "Closed" : "Open") : b.label === "Open" ? "Open" : "Closed" }))}>{b.label}</button>
          ))}
        </div>
      )}
    </div>
  );
}

function SceneTile({ item, available, sim, onSim, press }: TileProps) {
  const p = available ? scenePress(available) : null;
  return (
    <div className={cx("ts-tile", sim?.state && "on")}>
      <button type="button" className="ts-tile-main" disabled={!p} title={p ? `${p.a.def.name} to ${p.a.targetName}` : "Its driver declares no command to run it by"}
              onClick={() => press(p, () => onSim({ state: "Ran just now" }))}>
        <span className="ts-tile-ic"><Sparkles size={20} strokeWidth={1.9} /></span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{available === null ? "Reading…" : sim?.state ?? (p ? "Tap to run" : "Shown only")}</small>{where(item)}</span>
      </button>
    </div>
  );
}

const INFO_ICON: Partial<Record<TapKind, React.ReactNode>> = {
  security: <ShieldCheck size={20} strokeWidth={1.9} />, camera: <Cctv size={20} strokeWidth={1.9} />,
};

/** Security panels, cameras and anything else: its state, nothing to send. */
function InfoTile({ item, available, vars, sim, kind, note }: TileProps & { kind: TapKind; note?: string }) {
  return (
    <div className="ts-tile">
      <div className="ts-tile-main static" title={note}>
        <span className="ts-tile-ic">{INFO_ICON[kind] ?? <LayoutGrid size={20} strokeWidth={1.9} />}</span>
        <span className="ts-tile-text"><b>{item.name}</b><small>{available === null ? "Reading…" : stateLine(vars, sim) ?? note ?? "Shown"}</small>{where(item)}</span>
      </div>
    </div>
  );
}
