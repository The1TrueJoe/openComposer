/** Programming › Live events: what Director pushes as the house runs, as it arrives. Press a
 *  button and watch what it changes; pin a variable to follow its values; open the programming
 *  an entry may set off. Read-only, and pushed: nothing here asks the controller on a timer.
 *
 *  Director doesn't say when a programming event fires, so the feed shows what one leaves
 *  behind (variables, driver output and data, devices going online or offline). */

import { Activity, Braces, ChevronRight, Network, Pause, Pin, PinOff, Play, Terminal, Trash2, Variable, X, Zap } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type FeedEntry, type FeedKind } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { indexTree, ofKind } from "../../lib/project";
import type { ProgramFocus, Shell } from "../../lib/shell";
import { cx, plural, useBackendEvent, useLoad } from "../../lib/ui";

/** Entries kept in the window, as the backend keeps. */
const KEEP = 2000;
/** Rows drawn at once, newest first. */
const SHOWN = 400;

const TYPES: { id: FeedKind; label: string; icon: React.ReactNode }[] = [
  { id: "event", label: "Fired events", icon: <Zap size={12} strokeWidth={1.9} /> },
  { id: "variable", label: "Variables", icon: <Variable size={12} strokeWidth={1.9} /> },
  { id: "output", label: "Driver output", icon: <Terminal size={12} strokeWidth={1.9} /> },
  { id: "data", label: "Driver data", icon: <Braces size={12} strokeWidth={1.9} /> },
  { id: "network", label: "Online / offline", icon: <Network size={12} strokeWidth={1.9} /> },
  { id: "other", label: "Other", icon: <Activity size={12} strokeWidth={1.9} /> },
];
const ICON = Object.fromEntries(TYPES.map((t) => [t.id, t.icon])) as Record<FeedKind, React.ReactNode>;
/** A tapped line is the event it names, not driver output. */
export const kindOf = (e: FeedEntry): FeedKind => (e.fired ? "event" : e.type);

type PinKey = { device: number; variable: number; name: string };
const pinId = (p: { device?: number | null; variable?: number }) => `${p.device}:${p.variable}`;
const pinsKey = (dir: string | null) => `oc.feed.pins.${dir ?? ""}`;
function readPins(dir: string | null): PinKey[] {
  try { return JSON.parse(localStorage.getItem(pinsKey(dir)) ?? "[]") as PinKey[]; } catch { return []; }
}

/** Clock time with milliseconds: entries a few ms apart are the interesting ones. */
function stamp(iso: string): string {
  const d = new Date(iso);
  return `${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false })}.${String(d.getMilliseconds()).padStart(3, "0")}`;
}

/** Filters the window's copy the way `capture_events` filters the backend's. */
export function feedMatches(e: FeedEntry, f: { room: string; device: string; types: Set<FeedKind>; text: string }): boolean {
  if (f.types.size && !f.types.has(kindOf(e))) return false;
  if (f.room && String(e.room ?? "") !== f.room) return false;
  if (f.device && String(e.device ?? "") !== f.device) return false;
  const q = f.text.trim().toLowerCase();
  return !q || e.summary.toLowerCase().includes(q);
}

export function LiveEvents({ shell, onProgram }: { shell: Shell; onProgram: (f: ProgramFocus) => void }) {
  const dir = shell.director?.id ?? null;
  const tree = useLoad(() => api.tree(), [shell.rev, dir]);
  const rooms = useMemo(() => ofKind(indexTree(tree.data?.tree ?? null), "room").sort((a, b) => a.node.name.localeCompare(b.node.name)), [tree.data]);

  const [entries, setEntries] = useState<FeedEntry[]>([]);
  const [note, setNote] = useState<string>("");
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [paused, setPaused] = useState(false);
  const held = useRef<FeedEntry[]>([]);
  const [heldN, setHeldN] = useState(0);
  const last = useRef(0);
  const [sel, setSel] = useState<number | null>(null);
  const [room, setRoom] = useState("");
  const [device, setDevice] = useState("");
  const [types, setTypes] = useState<Set<FeedKind>>(new Set());
  const [text, setText] = useState("");
  // Mounted per controller (keyed by it), so these are always this controller's pins.
  const [pins, setPins] = useState<PinKey[]>(() => readPins(dir));
  useEffect(() => { try { localStorage.setItem(pinsKey(dir), JSON.stringify(pins)); } catch { /* not remembered */ } }, [dir, pins]);

  const add = useCallback((more: FeedEntry[]) => {
    const fresh = more.filter((e) => e.seq > last.current);
    if (!fresh.length) return;
    last.current = fresh[fresh.length - 1].seq;
    setEntries((old) => { const next = old.concat(fresh); return next.length > KEEP ? next.slice(next.length - KEEP) : next; });
  }, []);

  // Everything kept since openComposer connected; `after` only what came since.
  const read = useCallback((after?: number) => {
    api.eventFeed(after, KEEP).then((f) => {
      setNote(f.note);
      setError(null);
      setReady(true);
      if (after == null) { last.current = 0; setEntries([]); }
      add(f.events);
    }, (e) => { setError(errText(e)); setReady(true); });
  }, [add]);
  useEffect(() => { read(); }, [dir, read]);

  useBackendEvent("event-feed", (p) => {
    if (p.director !== dir) return;
    if (p.lagged) { read(last.current); return; }
    if (paused) {
      held.current.push(...p.events);
      if (held.current.length > KEEP) held.current.splice(0, held.current.length - KEEP);
      setHeldN(held.current.length);
    } else add(p.events);
  });
  // A new connection numbers its entries from 1 again: read them afresh.
  useBackendEvent("director", (d) => { if (d.id === dir && d.connected) read(); });

  const resume = () => {
    add(held.current);
    held.current = [];
    setHeldN(0);
    setPaused(false);
  };
  const clear = () => { setEntries([]); held.current = []; setHeldN(0); setSel(null); };

  const f = { room, device, types, text };
  const shown = useMemo(() => {
    const out: FeedEntry[] = [];
    for (let i = entries.length - 1; i >= 0 && out.length < SHOWN; i--) if (feedMatches(entries[i], f)) out.push(entries[i]);
    return out;
  }, [entries, room, device, types, text]);
  const devices = useMemo(() => {
    const m = new Map<number, { name: string; n: number }>();
    for (const e of entries) if (e.device != null) {
      const d = m.get(e.device) ?? { name: e.device_name ?? `#${e.device}`, n: 0 };
      d.n++;
      m.set(e.device, d);
    }
    return [...m.entries()].sort((a, b) => a[1].name.localeCompare(b[1].name));
  }, [entries]);
  const matched = useMemo(() => entries.reduce((n, e) => n + (feedMatches(e, f) ? 1 : 0), 0), [entries, room, device, types, text]);

  const pinned = (e: FeedEntry) => pins.some((p) => pinId(p) === pinId(e));
  const togglePin = (e: FeedEntry) => setPins((ps) => pinned(e) ? ps.filter((p) => pinId(p) !== pinId(e))
    : [...ps, { device: e.device!, variable: e.variable!, name: `${e.device_name ?? `#${e.device}`} ${e.variable_name ?? `variable ${e.variable}`}` }]);

  if (!ready) return <Loading what="Reading what Director has pushed" />;
  if (error && !entries.length) return <Failure error={error} retry={() => read()} />;

  return (
    <div className="lf">
      <div className="lf-bar">
        <span className={cx("lf-state", paused ? "paused" : "live")} role="status">
          <span className="lf-dot" />{paused ? (heldN ? `Paused, ${plural(heldN, "new entry", "new entries")} waiting` : "Paused") : "Live"}
        </span>
        {paused
          ? <button className="act small" onClick={resume}><Play size={12} strokeWidth={1.9} />Resume</button>
          : <button className="act small" onClick={() => setPaused(true)}><Pause size={12} strokeWidth={1.9} />Pause</button>}
        <Tip text="Empty this list. What arrives next still shows."><button className="act small" onClick={clear} disabled={!entries.length}><Trash2 size={12} strokeWidth={1.9} />Clear</button></Tip>
        <span className="lf-sep" />
        <Select value={room} onValueChange={setRoom} label="Room" options={[{ value: "", label: "Every room" }, ...rooms.map((r) => ({ value: String(r.node.id), label: r.node.name }))]} />
        <Select value={device} onValueChange={setDevice} label="Device" options={[{ value: "", label: "Every device" }, ...devices.map(([id, d]) => ({ value: String(id), label: `${d.name} (${d.n})` }))]} />
        <span className="lf-types" role="group" aria-label="Kinds of entry">
          {TYPES.map((t) => (
            <button key={t.id} className={cx("lf-type", types.has(t.id) && "on")} aria-pressed={types.has(t.id)}
                    onClick={() => setTypes((s) => { const n = new Set(s); if (n.has(t.id)) n.delete(t.id); else n.add(t.id); return n; })}>
              {t.icon}{t.label}
            </button>
          ))}
        </span>
        <input className="lf-find" type="search" placeholder="Filter" aria-label="Only entries containing" value={text} onChange={(e) => setText(e.target.value)} />
        <span className="grow" />
        <span className="dim small">{matched === entries.length ? plural(entries.length, "entry", "entries") : `${matched} of ${entries.length}`}</span>
      </div>
      <p className="lf-note"><Zap size={12} strokeWidth={1.9} />{note}</p>
      <div className="lf-body">
        <div className="lf-list" role="log" aria-live="polite" aria-label="Live events">
          {!shown.length && (
            <p className="lf-empty dim">{entries.length ? "Nothing matches these filters." : "Nothing yet. Press a button or change something in the house: what Director pushes shows here as it arrives."}</p>
          )}
          {shown.map((e) => (
            <div key={e.seq} className={cx("lf-row", sel === e.seq && "sel", `t-${kindOf(e)}`)}>
              <button className="lf-main" onClick={() => setSel(sel === e.seq ? null : e.seq)} aria-expanded={sel === e.seq}>
                <span className="lf-time">{stamp(e.at)}</span>
                <span className="lf-ic" title={TYPES.find((t) => t.id === kindOf(e))?.label}>{ICON[kindOf(e)]}</span>
                <span className="lf-room">{e.room_name ?? ""}</span>
                <span className="lf-text">{e.summary}</span>
                {!!e.programming?.length && <span className="lf-prog" title="Has programming"><Zap size={11} strokeWidth={2} />{e.programming.length}</span>}
              </button>
              {e.type === "variable" && (
                <Tip text={pinned(e) ? "Stop following this variable" : "Follow this variable's values"}>
                  <button className="icon-btn lf-pin" aria-label={pinned(e) ? "Unpin" : "Pin"} onClick={() => togglePin(e)}>
                    {pinned(e) ? <PinOff size={12} strokeWidth={1.9} /> : <Pin size={12} strokeWidth={1.9} />}
                  </button>
                </Tip>
              )}
              {sel === e.seq && <Detail e={e} onProgram={onProgram} />}
            </div>
          ))}
        </div>
        {pins.length > 0 && (
          <aside className="lf-pins" aria-label="Pinned variables">
            <h4>Pinned variables</h4>
            {pins.map((p) => <PinCard key={pinId(p)} pin={p} entries={entries} onUnpin={() => setPins((ps) => ps.filter((x) => pinId(x) !== pinId(p)))} />)}
          </aside>
        )}
      </div>
    </div>
  );
}

/** An opened entry: what it carried and the programming to go to. */
function Detail({ e, onProgram }: { e: FeedEntry; onProgram: (f: ProgramFocus) => void }) {
  const fields: [string, string][] = [];
  if (e.device != null) fields.push(["Device", `${e.device_name ?? ""} #${e.device}`.trim()]);
  if (e.type === "variable") fields.push(["Variable", `${e.variable_name ?? ""} #${e.variable}`.trim()], ["Value", e.value ?? ""]);
  if (e.type === "data") { fields.push(["Sent", e.command ?? ""]); for (const [k, v] of Object.entries(e.params ?? {})) fields.push([k, v]); }
  if (e.type === "network") fields.push(["Network binding", String(e.binding)], ["Status", e.status ?? ""]);
  if (e.type === "other") fields.push(["Event", e.name ?? ""]);
  if (e.fired) fields.push(["Fired", e.fired.event != null ? `${e.fired.name} #${e.fired.event}` : e.fired.name]);
  return (
    <div className="lf-detail">
      <dl>{fields.map(([k, v], i) => <div key={i}><dt>{k}</dt><dd>{v}</dd></div>)}</dl>
      {e.type === "output" && !e.fired && <pre className="lf-out">{e.text}</pre>}
      {e.programming?.length ? (
        <div className="lf-links">
          <span className="dim small">Programming</span>
          {e.programming.map((l) => (
            <button key={`${l.device}:${l.event}`} className="act small" onClick={() => onProgram({ device: l.device, event: l.event })}>
              {l.name}<span className="dim">{plural(l.lines, "line")}</span><ChevronRight size={12} strokeWidth={1.9} />
            </button>
          ))}
        </div>
      ) : <p className="dim small">No programming on this device{e.type === "variable" ? " or using this variable" : ""}.</p>}
    </div>
  );
}

/** A pinned variable: its value now and how it got there. */
function PinCard({ pin, entries, onUnpin }: { pin: PinKey; entries: FeedEntry[]; onUnpin: () => void }) {
  const hist = useMemo(() => entries.filter((e) => e.type === "variable" && e.device === pin.device && e.variable === pin.variable), [entries, pin]);
  const nums = hist.map((e) => Number(e.value)).filter((n) => Number.isFinite(n));
  const numeric = hist.length > 0 && nums.length === hist.length;
  const now = hist[hist.length - 1];
  return (
    <div className="lf-pin-card">
      <div className="lf-pin-head">
        <b title={pin.name}>{pin.name}</b>
        <button className="icon-btn" aria-label={`Unpin ${pin.name}`} onClick={onUnpin}><X size={12} strokeWidth={1.9} /></button>
      </div>
      <div className="lf-pin-now">{now ? now.value || "(empty)" : <span className="dim">No change seen yet</span>}</div>
      {numeric && nums.length > 1 && <Spark values={nums.slice(-60)} />}
      <ol className="lf-pin-hist">
        {hist.slice(-8).reverse().map((e) => <li key={e.seq}><span className="lf-time">{stamp(e.at)}</span><span>{e.value || "(empty)"}</span></li>)}
      </ol>
    </div>
  );
}

function Spark({ values }: { values: number[] }) {
  const w = 200, h = 36;
  const lo = Math.min(...values), hi = Math.max(...values);
  const span = hi - lo || 1;
  const pts = values.map((v, i) => `${(i / (values.length - 1)) * w},${h - 2 - ((v - lo) / span) * (h - 4)}`).join(" ");
  return (
    <svg className="lf-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" role="img" aria-label={`From ${lo} to ${hi}`}>
      <polyline points={pts} fill="none" stroke="currentColor" strokeWidth="1.5" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}
