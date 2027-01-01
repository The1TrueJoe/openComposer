import * as Dialog from "@radix-ui/react-dialog";
import { AlertTriangle, ArrowRight, Check, Code2, Info, Repeat2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type ControllerDriver, type LibraryDriver, type SwapConn, type SwapMapping, type SwapOverride, type SwapPlan } from "../../api";
import { Spinner } from "../../components/controls";
import { roomDrivers } from "../../lib/agentChoices";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";

/** Replace one device with a device that runs a different driver, keeping what pointed at the
 *  old one. Two approvals, as the planner needs the new device to exist: add it (skipped when
 *  it's already in the project), then one card that unwires the old device, wires the new one,
 *  carries settings and moves the name. The old device stays, renamed "(old)", until the owner
 *  removes it. Programming isn't moved; the wizard lists what names the old device. */
export function SwapWizard({ shell, device, onClose }: {
  shell: Shell;
  device: { id: number; name: string; room: { id: number; name: string } | null; siblings: { id: number; name: string }[] };
  onClose: () => void;
}) {
  const [target, setTarget] = useState<number | null>(null);
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg swap" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title"><Repeat2 size={16} strokeWidth={1.8} />Swap “{device.name}” to another driver</Dialog.Title>
          {target == null
            ? <PickTarget shell={shell} device={device} onPicked={setTarget} onCancel={onClose} />
            : <MapStep shell={shell} old={device.id} next={target} onBack={() => setTarget(null)} onDone={onClose} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type Source = { filename: string; label: string; detail: string };

/** Step 1: the device taking over: one already in the room, or a new one from a driver file. */
function PickTarget({ shell, device, onPicked, onCancel }: {
  shell: Shell;
  device: { id: number; name: string; room: { id: number; name: string } | null; siblings: { id: number; name: string }[] };
  onPicked: (id: number) => void;
  onCancel: () => void;
}) {
  const [mode, setMode] = useState<"add" | "existing">(device.siblings.length ? "existing" : "add");
  const [files, setFiles] = useState<Source[] | null>(null);
  const [file, setFile] = useState("");
  const [existing, setExisting] = useState<number | null>(device.siblings[0]?.id ?? null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    // The controller's own files first (no install needed), then the library's.
    Promise.allSettled([api.controllerDrivers(), api.libraryDrivers()]).then(([c, l]) => {
      if (!live) return;
      const out = new Map<string, Source>();
      const ctl: ControllerDriver[] = c.status === "fulfilled" ? c.value.drivers : [];
      const lib: LibraryDriver[] = l.status === "fulfilled" ? l.value.drivers : [];
      const rooms = roomDrivers(ctl, lib);
      for (const d of rooms.controller) out.set(d.filename.toLowerCase(), { filename: d.filename, label: d.name ?? d.filename, detail: `on the controller${d.version != null ? ` · v${d.version}` : ""}` });
      for (const d of rooms.library) if (!out.has(d.filename.toLowerCase())) out.set(d.filename.toLowerCase(), { filename: d.filename, label: d.name || d.filename, detail: "in the library · installed with the device" });
      setFiles([...out.values()].sort((a, b) => a.label.localeCompare(b.label)));
    });
    return () => { live = false; };
  }, []);

  const go = async () => {
    if (mode === "existing") {
      if (existing != null) onPicked(existing);
      return;
    }
    if (!file || !device.room) return;
    setBusy(true);
    const o = await shell.addDriver({ room: device.room.id, filename: file });
    setBusy(false);
    // created_item_ids starts with the device, then its proxies.
    if (o?.status === "applied" && o.created_item_ids.length) onPicked(o.created_item_ids[0]);
  };

  return (
    <>
      <p className="dlg-desc">
        Pick the device that takes over. Its connections, settings and name come from “{device.name}”; you'll see the
        mapping before anything is rewired, and the old device stays in the project until you remove it.
      </p>
      <div className="swap-modes" role="radiogroup">
        <label className={cx("swap-mode", mode === "add" && "on")}>
          <input type="radio" checked={mode === "add"} onChange={() => setMode("add")} disabled={!device.room} />
          <span><b>Add a new device</b><span className="dim">from a driver file, in {device.room?.name ?? "its room"}</span></span>
        </label>
        <label className={cx("swap-mode", mode === "existing" && "on")}>
          <input type="radio" checked={mode === "existing"} onChange={() => setMode("existing")} disabled={!device.siblings.length} />
          <span><b>Use a device already here</b><span className="dim">{device.siblings.length ? `${plural(device.siblings.length, "other device")} in the room` : "none in this room"}</span></span>
        </label>
      </div>
      {mode === "add" ? (
        files == null ? <p className="ac-line dim"><Spinner />Reading the controller's and library's drivers…</p>
          : !files.length ? <p className="ac-line dim">No driver files on the controller or in the library. Import one in My Drivers first.</p>
          : (
            <select className="dlg-input" value={file} onChange={(e) => setFile(e.target.value)} aria-label="Driver file">
              <option value="">Choose a driver…</option>
              {files.map((f) => <option key={f.filename} value={f.filename}>{f.label} · {f.filename} ({f.detail})</option>)}
            </select>
          )
      ) : (
        <select className="dlg-input" value={existing ?? ""} onChange={(e) => setExisting(Number(e.target.value))} aria-label="Device">
          {device.siblings.map((s) => <option key={s.id} value={s.id}>{s.name} (#{s.id})</option>)}
        </select>
      )}
      <div className="dlg-row">
        <button className="act" onClick={onCancel}>Cancel</button>
        <button className="act primary" disabled={busy || (mode === "add" ? !file : existing == null)} onClick={go}>
          {busy ? <><Spinner />Waiting for approval…</> : mode === "add" ? "Propose adding it" : "Next"}
        </button>
      </div>
    </>
  );
}

const CONF: Record<string, [string, string]> = {
  chosen: ["chosen", "on"], same: ["same", "on"], name: ["by name", "accent"], guess: ["guess", "warn"],
};

const key = (c: { owner: number; id: number }) => `${c.owner}:${c.id}`;

/** Step 2: the plan. Each wired connection on the old device, where it goes on the new one
 *  (changeable), what it connects to, and how sure the match is. */
function MapStep({ shell, old, next, onBack, onDone }: { shell: Shell; old: number; next: number; onBack: () => void; onDone: () => void }) {
  const [overrides, setOverrides] = useState<Map<string, SwapOverride>>(new Map());
  const [plan, setPlan] = useState<SwapPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const list = useMemo(() => [...overrides.values()], [overrides]);

  useEffect(() => {
    let live = true;
    api.planDriverSwap(old, next, list).then((p) => { if (live) { setPlan(p); setError(null); } }, (e) => live && setError(errText(e)));
    return () => { live = false; };
  }, [old, next, list]);

  const choose = (m: SwapMapping, value: string) => {
    const n = new Map(overrides);
    const [o, i] = value === "" ? [undefined, undefined] : value.split(":").map(Number);
    n.set(key(m.from), { from_owner: m.from.owner, from_id: m.from.id, to_owner: o, to_id: i });
    setOverrides(n);
  };

  const apply = async () => {
    setBusy(true);
    // The card is where it's decided; show it.
    shell.openApprovals();
    try {
      const o = await api.applyDriverSwap(old, next, list);
      if (o.status === "applied") {
        toast.success(`Swapped: ${plural(o.changes.length, "change")} applied`);
        onDone();
      } else {
        toast.message(o.message);
      }
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  if (error) return (<><p className="ac-error"><AlertTriangle size={14} strokeWidth={1.8} />{error}</p><div className="dlg-row"><button className="act" onClick={onBack}>Back</button></div></>);
  if (!plan) return <p className="ac-line dim"><Spinner />Matching connections…</p>;

  const moved = plan.mappings.filter((m) => m.to);
  const left = plan.mappings.filter((m) => !m.to);
  return (
    <>
      <div className="swap-pair">
        <span>{plan.old_name}</span><ArrowRight size={14} strokeWidth={1.8} /><span>{plan.new_name}</span>
      </div>

      <section className="swap-sec">
        <h4>Connections <span className="dim">{moved.length} move{left.length ? ` · ${left.length} stay` : ""}</span></h4>
        {!plan.mappings.length && <p className="dim">The old device isn't wired to anything.</p>}
        <div className="swap-map">
          {plan.mappings.map((m) => <MapRow key={key(m.from)} m={m} onChoose={(v) => choose(m, v)} />)}
        </div>
      </section>

      {(plan.properties.length > 0 || plan.renames.length > 0) && (
        <section className="swap-sec">
          <h4>Settings and names</h4>
          <ul className="swap-list">
            {plan.properties.map((p) => <li key={p.name}>{p.name}: <s className="dim">{p.from || "empty"}</s> → <b>{p.to}</b></li>)}
            {plan.renames.map(([id, name], i) => <li key={id}>{i === 0 ? "The old device becomes" : "The new device takes the name"} “{name}”</li>)}
          </ul>
        </section>
      )}

      {plan.code.length > 0 && (
        <section className="swap-sec warn">
          <h4><Code2 size={13} strokeWidth={1.8} />Programming to redo <span className="dim">{plan.code.length} line{plan.code.length > 1 ? "s" : ""} name the old device; not moved</span></h4>
          <ul className="swap-list mono">{plan.code.slice(0, 12).map((c, i) => <li key={i}>{c.line}</li>)}</ul>
        </section>
      )}

      <section className="swap-sec">
        <ul className="swap-notes">{plan.notes.filter((n) => !(plan.code.length && n.includes("programming line"))).map((n) => <li key={n}><Info size={12} strokeWidth={1.8} />{n}</li>)}</ul>
      </section>

      <div className="dlg-row">
        <button className="act" onClick={onBack}>Back</button>
        <button className="act primary" disabled={busy || !plan.changes} onClick={apply}>
          {busy ? <><Spinner />Waiting for approval…</> : <><Check size={14} strokeWidth={1.8} />Propose {plural(plan.changes, "change")}</>}
        </button>
      </div>
    </>
  );
}

function connLabel(c: SwapConn) {
  return `${c.name} (${c.id})`;
}

function MapRow({ m, onChoose }: { m: SwapMapping; onChoose: (value: string) => void }) {
  const [label, tone] = m.confidence ? CONF[m.confidence] : ["stays", "bad"];
  // The current target is always offered, even when it isn't among the free candidates.
  const options = m.to && !m.candidates.some((c) => key(c) === key(m.to!)) ? [m.to, ...m.candidates] : m.candidates;
  return (
    <div className={cx("swap-row", !m.to && "left")}>
      <div className="swap-from">
        <span className="swap-name">{connLabel(m.from)}</span>
        <span className="dim">{m.links.map((l) => l.label).join(", ")}</span>
      </div>
      <ArrowRight size={13} strokeWidth={1.8} className="dim" />
      <div className="swap-to">
        <select value={m.to ? key(m.to) : ""} onChange={(e) => onChoose(e.target.value)} aria-label={`New connection for ${m.from.name}`}>
          <option value="">Leave on the old device</option>
          {options.map((c) => <option key={key(c)} value={key(c)}>{connLabel(c)}</option>)}
        </select>
        <span className="swap-why">
          <span className={cx("swap-conf", tone)}>{label}</span>
          <span className="dim">{m.already ? "already connected there" : m.reason}</span>
        </span>
      </div>
      {!m.to && <X size={13} strokeWidth={1.8} className="swap-x" aria-hidden />}
    </div>
  );
}
