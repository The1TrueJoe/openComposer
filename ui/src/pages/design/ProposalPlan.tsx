import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, Check, Download, FileText, Info, RefreshCw, Search } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import {
  api, errText, type DriverDoc, type LoadPlanOutcome, type PlanDriver, type PlanItem, type PlanKind, type PlanSummary, type ProposalPlan,
} from "../../api";
import { Spinner } from "../../components/controls";
import { useDropFiles } from "../../lib/drop";
import { baseName, pickFiles, pickSavePath } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";

/** A draft project from a proposal PDF: pick the file, check what was read (rooms, devices,
 *  drivers, counts, suggested connections), then load it into this project or a new one.
 *  Reading and matching change nothing; loading goes through approval cards like every
 *  other change. */
export function ProposalPlanDialog({ shell, project, onClose }: { shell: Shell; project: string; onClose: () => void }) {
  const [plan, setPlan] = useState<ProposalPlan | null>(null);
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg migrate pp" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title pp-title"><FileText size={16} strokeWidth={1.8} />Plan from a proposal</Dialog.Title>
          {plan == null
            ? <PickStep onRead={(s) => setPlan(s.plan)} onCancel={onClose} />
            : <CheckStep shell={shell} project={project} plan={plan} setPlan={setPlan} onBack={() => setPlan(null)} onDone={onClose} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

const isPdf = (p: string) => p.toLowerCase().endsWith(".pdf");

/** Step 1: the PDF, and whether the agent reads it first. */
function PickStep({ onRead, onCancel }: { onRead: (s: PlanSummary) => void; onCancel: () => void }) {
  const [agentReady, setAgentReady] = useState(false);
  const [agent, setAgent] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    api.agentProviders().then((ps) => live && setAgentReady(ps.some((p) => p.provider === "claude" && p.installed)), () => {});
    return () => { live = false; };
  }, []);

  const read = async (path: string) => {
    setBusy(baseName(path));
    setError(null);
    try {
      onRead(await api.planFromProposal(path, agent));
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(null);
    }
  };
  const drop = useDropFiles((paths) => { if (paths[0]) void read(paths[0]); }, isPdf);
  const choose = async () => {
    const [p] = await pickFiles({ title: "Choose a proposal", extensions: ["pdf"], expect: "Proposal.pdf" });
    if (p) void read(p);
  };

  return (
    <>
      <p className="dlg-desc">
        Give it a proposal or quote as a PDF with equipment listed by room. openComposer reads the rooms, equipment and
        keypads, looks for a driver for each, and shows you the draft to check. Nothing changes until you load it, and
        loading goes through approval cards.
      </p>
      <div ref={drop.ref} {...drop.handlers} className={cx("pp-drop", drop.over && "over")}>
        {busy
          ? <span className="ac-line dim"><Spinner />Reading {busy}{agent ? " with the agent" : ""} and matching drivers…</span>
          : <>
              <span>Drop a PDF here, or</span>
              <button className="act" onClick={() => void choose()}>Choose a PDF…</button>
            </>}
      </div>
      {agentReady && (
        <label className="pp-check">
          <input type="checkbox" checked={agent} onChange={(e) => setAgent(e.target.checked)} disabled={!!busy} />
          <span>Read it with Claude Code first<span className="dim">For layouts the built-in reader misses. The PDF's text goes to your Claude account; the built-in reader takes over if it fails.</span></span>
        </label>
      )}
      {error && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{error}</p>}
      <div className="dlg-row"><button className="act" onClick={onCancel}>Cancel</button></div>
    </>
  );
}

const KIND: Record<PlanKind, string> = {
  tv: "TV", projector: "projector", receiver: "receiver", amplifier: "amplifier", soundbar: "soundbar", matrix: "matrix switch",
  video_source: "video source", audio_source: "audio source", speaker: "speakers", keypad: "keypad", lighting: "lighting",
  thermostat: "thermostat", camera: "camera", doorbell: "doorbell", lock: "lock", controller: "controller", touchscreen: "touch screen",
  remote: "remote", network: "network", power: "power", passive: "no driver needed", other: "other",
};

const CONF: Record<string, [string, string]> = { high: ["sure", "on"], medium: ["likely", "accent"], low: ["guess", "warn"], none: ["no match", "bad"] };

function fromDoc(d: DriverDoc): PlanDriver {
  return {
    filename: d.filename, name: d.name, manufacturer: d.manufacturer, model: d.model, source: d.source ?? "control4",
    install_from: d.install_from ?? null, score: 0, reason: "picked by you",
  };
}

const devicesIn = (p: ProposalPlan) => p.rooms.flatMap((r) => r.items).filter((i) => !i.skip && i.driver).reduce((n, i) => n + Math.max(1, i.quantity), 0);

/** Step 2: the draft, editable in place, then load or export. */
function CheckStep({ shell, project, plan, setPlan, onBack, onDone }: {
  shell: Shell; project: string; plan: ProposalPlan; setPlan: (p: ProposalPlan) => void; onBack: () => void; onDone: () => void;
}) {
  const [mode, setMode] = useState<"add" | "new">("add");
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [result, setResult] = useState<LoadPlanOutcome | null>(null);
  const names = useMemo(() => new Map(plan.rooms.flatMap((r) => r.items).map((i) => [i.id, i.name || i.model])), [plan]);
  const unassigned = plan.rooms.find((r) => r.name === "Unassigned" && r.items.some((i) => !i.skip && i.driver));
  const unmatched = plan.rooms.flatMap((r) => r.items).filter((i) => !i.skip && !i.driver);
  const devices = devicesIn(plan);

  const editItem = (id: string, f: (i: PlanItem) => PlanItem) =>
    setPlan({ ...plan, rooms: plan.rooms.map((r) => ({ ...r, items: r.items.map((i) => (i.id === id ? f(i) : i)) })) });
  // Renaming a room onto another's name joins them, as loading would.
  const renameRoom = (from: number, to: string) => {
    const name = to.trim();
    if (!name || name === plan.rooms[from].name) return;
    const into = plan.rooms.findIndex((r, n) => n !== from && r.name.toLowerCase() === name.toLowerCase());
    const rooms = plan.rooms.map((r, n) => (n === from ? { ...r, name } : r));
    if (into >= 0) {
      rooms[into] = { ...rooms[into], items: [...rooms[into].items, ...rooms[from].items] };
      rooms.splice(from, 1);
    }
    setPlan({ ...plan, rooms });
  };
  const moveItem = (id: string, room: string) => {
    const item = plan.rooms.flatMap((r) => r.items).find((i) => i.id === id);
    if (!item) return;
    const rooms = plan.rooms.map((r) => ({ ...r, items: r.items.filter((i) => i.id !== id) }));
    const at = rooms.find((r) => r.name === room);
    if (at) at.items.push(item);
    setPlan({ ...plan, rooms: rooms.filter((r) => r.items.length) });
  };
  const tick = (id: string, on: boolean) => setPlan({ ...plan, connections: plan.connections.map((c) => (c.id === id ? { ...c, accepted: on } : c)) });

  const rematch = async () => {
    setBusy("match");
    try {
      setPlan((await api.matchPlan(plan, unmatched.map((i) => i.id))).plan);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  const exportJson = async () => {
    const path = await pickSavePath("Save the plan", `${plan.source.replace(/\.pdf$/i, "") || "plan"}.json`, ["json"]);
    if (!path) return;
    try {
      await api.exportPlan(plan, path);
      toast.success(`Saved ${baseName(path)}`);
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const load = async () => {
    const confirm = mode === "new" ? typed.trim() : undefined;
    setBusy("load");
    shell.openApprovals();
    try {
      const o = await api.loadPlan(plan, mode, confirm);
      setResult(o);
      if (o.status === "applied") toast.success(o.message);
      else toast.message(o.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  if (result) return <LoadResult result={result} onClose={onDone} />;

  return (
    <>
      <p className="mig-line">
        <b>{plan.source}</b>
        <span className="dim">
          {plural(plan.rooms.length, "room")} · {plural(plan.rooms.reduce((n, r) => n + r.items.length, 0), "line")} ·
          read {plan.read_by === "agent" ? "by the agent" : plan.read_by === "tables" ? "from its tables" : "from its lines"}
        </span>
      </p>
      {plan.notes.length > 0 && (
        <ul className="swap-notes">{plan.notes.map((n) => <li key={n}><Info size={12} strokeWidth={1.8} />{n}</li>)}</ul>
      )}

      <div className="pp-rooms">
        {plan.rooms.map((r, n) => (
          <section key={`${n}:${r.name}`} className="pp-room">
            <input className="pp-room-name" defaultValue={r.name} aria-label="Room name"
                   onBlur={(e) => renameRoom(n, e.target.value)} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
            <div className="pp-items">
              {r.items.map((i) => (
                <ItemRow key={i.id} item={i} rooms={plan.rooms.map((x) => x.name)} room={r.name}
                         onChange={(f) => editItem(i.id, f)} onMove={(to) => moveItem(i.id, to)} />
              ))}
            </div>
          </section>
        ))}
      </div>

      {plan.connections.length > 0 && (
        <section className="swap-sec">
          <h4>Suggested connections <span className="dim">only the ones you tick are proposed, on a card of their own after the devices are added</span></h4>
          <ul className="pp-links">
            {plan.connections.map((c) => (
              <li key={c.id}>
                <label className="pp-check">
                  <input type="checkbox" checked={c.accepted} onChange={(e) => tick(c.id, e.target.checked)} />
                  <span>{c.label || `${names.get(c.from) ?? c.from} to ${c.to ? names.get(c.to) ?? c.to : c.room}`}<span className="dim">{c.reason}</span></span>
                </label>
              </li>
            ))}
          </ul>
        </section>
      )}

      <div className="swap-modes" role="radiogroup">
        <label className={cx("swap-mode", mode === "add" && "on")}>
          <input type="radio" checked={mode === "add"} onChange={() => setMode("add")} />
          <span><b>Add to “{project}”</b><span className="dim">rooms with the same name are reused</span></span>
        </label>
        <label className={cx("swap-mode", mode === "new" && "on")}>
          <input type="radio" checked={mode === "new"} onChange={() => setMode("new")} />
          <span><b>As a new project</b><span className="dim">backs up and clears this one first</span></span>
        </label>
      </div>

      {mode === "new" && (
        <label className="mig-confirm">
          Type “{project}” to clear it and build the plan in its place. A full backup is taken first, and clearing is its own approval card.
          <input className="dlg-input" value={typed} placeholder={project} aria-label="Project name" onChange={(e) => setTyped(e.target.value)} />
        </label>
      )}

      {unassigned && <p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />Some items aren't in a room yet. Rename “Unassigned” or move them to a room.</p>}

      <div className="dlg-row pp-foot">
        <button className="act" onClick={onBack}>Back</button>
        <button className="act" onClick={() => void exportJson()}><Download size={14} strokeWidth={1.8} />Export JSON…</button>
        {unmatched.length > 0 && (
          <button className="act" disabled={!!busy} onClick={() => void rematch()}>
            {busy === "match" ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Match {plural(unmatched.length, "item")} again
          </button>
        )}
        <span className="pp-gap" />
        <button className="act primary" disabled={!!busy || !shell.writable || !devices || !!unassigned || (mode === "new" && !typed.trim())} onClick={() => void load()}>
          {busy === "load" ? <><Spinner />Waiting for approval…</> : <><Check size={14} strokeWidth={1.8} />Propose {plural(devices, "device")}</>}
        </button>
      </div>
    </>
  );
}

/** One line of the proposal: include it or not, its name and count, and its driver. */
function ItemRow({ item: i, rooms, room, onChange, onMove }: {
  item: PlanItem; rooms: string[]; room: string; onChange: (f: (i: PlanItem) => PlanItem) => void; onMove: (room: string) => void;
}) {
  const [searching, setSearching] = useState(false);
  const [label, tone] = i.driver ? CONF[i.confidence] ?? CONF.low : i.kind === "speaker" || i.kind === "passive" ? ["", ""] : CONF.none;
  const options = i.driver && !i.candidates.some((c) => c.filename === i.driver!.filename) ? [i.driver, ...i.candidates] : i.candidates;
  const what = [i.manufacturer, i.model].filter(Boolean).join(" ");

  return (
    <div className={cx("pp-item", i.skip && "off", !i.skip && !i.driver && "left")}>
      <input type="checkbox" checked={!i.skip} aria-label={`Include ${i.name}`} onChange={(e) => onChange((x) => ({ ...x, skip: !e.target.checked }))} />
      <div className="pp-what">
        <input className="pp-name" value={i.name} aria-label="Device name" onChange={(e) => onChange((x) => ({ ...x, name: e.target.value }))} />
        <span className="dim" title={i.line}>{what || i.description || i.line} · {KIND[i.kind]}{i.buttons ? `, ${i.buttons} buttons` : ""}{i.page ? ` · page ${i.page}` : ""}</span>
      </div>
      <input className="pp-qty" type="number" min={1} max={99} value={i.quantity} aria-label="How many"
             onChange={(e) => onChange((x) => ({ ...x, quantity: Math.max(1, Math.min(99, Number(e.target.value) || 1)) }))} />
      <div className="pp-driver">
        {searching
          ? <DriverSearch initial={i.model || i.name} onPick={(d) => { onChange((x) => ({ ...x, driver: d, candidates: [d, ...x.candidates.filter((c) => c.filename !== d.filename)], confidence: "high", skip: false })); setSearching(false); }}
                          onCancel={() => setSearching(false)} />
          : (
            <select value={i.driver?.filename ?? ""} aria-label={`Driver for ${i.name}`} disabled={i.skip}
                    onChange={(e) => {
                      if (e.target.value === "?") { setSearching(true); return; }
                      const d = options.find((c) => c.filename === e.target.value) ?? null;
                      onChange((x) => ({ ...x, driver: d }));
                    }}>
              <option value="">{options.length ? "No driver (leave it out)" : "No driver found"}</option>
              {options.map((c) => <option key={c.filename} value={c.filename}>{c.name || c.filename} · {c.filename}{c.install_from ? " (installs)" : ""}</option>)}
              <option value="?">Search for a driver…</option>
            </select>
          )}
        <span className="swap-why">
          {label && !i.skip && <span className={cx("pp-conf", tone)}>{label}</span>}
          <span className="dim">{i.skip ? (i.kind === "speaker" || i.kind === "passive" ? "needs no driver" : "left out") : i.driver?.reason ?? ""}</span>
          {room === "Unassigned" && (
            <select className="pp-move" value="" aria-label="Move to room" onChange={(e) => e.target.value && onMove(e.target.value)}>
              <option value="">Move to…</option>
              {rooms.filter((r) => r !== room).map((r) => <option key={r} value={r}>{r}</option>)}
            </select>
          )}
        </span>
      </div>
    </div>
  );
}

/** Both databases, for an item the matcher missed. */
function DriverSearch({ initial, onPick, onCancel }: { initial: string; onPick: (d: PlanDriver) => void; onCancel: () => void }) {
  const [text, setText] = useState(initial);
  const [found, setFound] = useState<DriverDoc[] | null>(null);
  const [busy, setBusy] = useState(false);
  const run = async () => {
    if (!text.trim()) return;
    setBusy(true);
    try {
      setFound((await api.searchDrivers({ text: text.trim(), rows: 12 })).drivers);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { void run(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="pp-search">
      <div className="pp-search-bar">
        <input value={text} autoFocus aria-label="Search drivers" onChange={(e) => setText(e.target.value)}
               onKeyDown={(e) => { if (e.key === "Enter") void run(); if (e.key === "Escape") { e.stopPropagation(); onCancel(); } }} />
        <button className="icon-btn" aria-label="Search" onClick={() => void run()}>{busy ? <Spinner /> : <Search size={13} strokeWidth={1.8} />}</button>
        <button className="act" onClick={onCancel}>Cancel</button>
      </div>
      {found && (
        found.length
          ? <select size={Math.min(6, found.length)} aria-label="Drivers found" onChange={(e) => { const d = found.find((x) => x.filename === e.target.value); if (d) onPick(fromDoc(d)); }}>
              {found.map((d) => <option key={`${d.source}:${d.filename}`} value={d.filename}>{d.name} · {d.manufacturer} {d.model} · {d.filename}</option>)}
            </select>
          : <span className="dim">Nothing found for “{text}”.</span>
      )}
    </div>
  );
}

function LoadResult({ result, onClose }: { result: LoadPlanOutcome; onClose: () => void }) {
  return (
    <>
      <p className="mig-line">{result.status === "applied" ? <Check size={14} strokeWidth={1.8} /> : <Info size={14} strokeWidth={1.8} />}{result.message}</p>
      <ul className="mig-steps">
        {result.steps.map((s, n) => (
          <li key={n} className={s.status === "applied" ? "done" : "failed"}>
            {s.status === "applied" ? <Check size={13} strokeWidth={1.8} /> : <AlertTriangle size={13} strokeWidth={1.8} />}
            <span>{s.status}</span><span className="dim">{s.message}</span>
          </li>
        ))}
      </ul>
      {result.not_wired.length > 0 && (
        <section className="swap-sec warn">
          <h4>Make these in Connections <span className="dim">no free port matched</span></h4>
          <ul className="swap-list">{result.not_wired.map((n) => <li key={n}>{n}</li>)}</ul>
        </section>
      )}
      <div className="dlg-row"><button className="act primary" onClick={onClose}>Done</button></div>
    </>
  );
}
