/** Renaming many items at once: a room's devices (all, or the ones ticked) get the room's name
 *  added to the front or taken off it, or text in their names found and replaced. The old and
 *  new names show as the rule is set up, read from the same `rename_many` that then proposes
 *  them as one approval. */

import * as Dialog from "@radix-ui/react-dialog";
import { ArrowRight, TextCursorInput } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type RenamePreview, type RenameRule } from "../../api";
import { Select, Spinner } from "../../components/controls";
import { ofKind, type Indexed } from "../../lib/project";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";
import "../../styles/rename-many.css";

type Mode = RenameRule["type"];
const MODES: { value: Mode; label: string }[] = [
  { value: "add_room", label: "Add the room's name" },
  { value: "remove_room", label: "Remove the room's name" },
  { value: "replace", label: "Find and replace" },
];

export function RenameMany({ shell, idx, room: initialRoom, picked: initialPicked, onClose }: {
  shell: Shell; idx: Map<number, Indexed>; room: number | null; picked: number[]; onClose: () => void;
}) {
  const rooms = useMemo(() => ofKind(idx, "room").map((r) => ({ id: r.node.id, label: r.location ? `${r.node.name} · ${r.location}` : r.node.name })), [idx]);
  const [room, setRoom] = useState<number | null>(initialRoom ?? rooms[0]?.id ?? null);
  const devices = useMemo(() => (room != null ? idx.get(room)?.node.children.filter((c) => c.kind === "device") ?? [] : []), [idx, room]);
  // Nothing ticked in particular means every device in the room.
  const [ticked, setTicked] = useState<Set<number>>(() => new Set(initialPicked.length ? initialPicked : devices.map((d) => d.id)));
  const [mode, setMode] = useState<Mode>("add_room");
  const [find, setFind] = useState("");
  const [withText, setWith] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [preview, setPreview] = useState<RenamePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const rule: RenameRule = mode === "replace" ? { type: "replace", find, with: withText, match_case: matchCase } : { type: mode };
  const items = devices.filter((d) => ticked.has(d.id)).map((d) => d.id);
  const key = JSON.stringify([items, rule]);

  // The preview follows every keystroke, a moment after the last one.
  useEffect(() => {
    if (!items.length) { setPreview(null); setError(null); return; }
    let live = true;
    const t = setTimeout(() => {
      api.renamePreview({ items, rule }).then(
        (p) => { if (live) { setPreview(p); setError(null); } },
        (e) => { if (live) setError(errText(e)); },
      );
    }, 120);
    return () => { live = false; clearTimeout(t); };
  }, [key]);

  const pickRoom = (v: string) => {
    const id = Number(v);
    setRoom(id);
    setTicked(new Set(idx.get(id)?.node.children.filter((c) => c.kind === "device").map((c) => c.id) ?? []));
  };
  const flip = (id: number) => setTicked((s0) => { const s = new Set(s0); if (s.has(id)) s.delete(id); else s.add(id); return s; });
  const byItem = new Map((preview?.renames ?? []).map((r) => [r.item, r]));
  const changing = preview?.changing ?? 0;
  const where = room != null ? idx.get(room)?.node.name : null;

  const propose = async () => {
    setBusy(true);
    try {
      const o = await shell.settle(api.renameMany({ items, rule }));
      if (o?.status === "applied" || o?.status === "unchanged") onClose();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg rn" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title"><TextCursorInput size={16} strokeWidth={1.8} />Rename many</Dialog.Title>
          <div className="rn-form">
            <label>Room</label>
            <Select value={room != null ? String(room) : ""} onValueChange={pickRoom} label="Room" placeholder="Pick a room"
                    options={rooms.map((r) => ({ value: String(r.id), label: r.label }))} />
            <label>Change</label>
            <div className="seg" role="radiogroup" aria-label="How to change the names">
              {MODES.map((m) => (
                <button key={m.value} type="button" role="radio" aria-checked={mode === m.value} className={cx("act small", mode === m.value && "on")}
                        onClick={() => setMode(m.value)}>{m.label}</button>
              ))}
            </div>
            {mode === "replace" && <>
              <label htmlFor="rn-find">Find</label>
              <input id="rn-find" autoFocus value={find} onChange={(e) => setFind(e.target.value)} placeholder="e.g. Dimmer" />
              <label htmlFor="rn-with">Replace with</label>
              <div className="row">
                <input id="rn-with" value={withText} onChange={(e) => setWith(e.target.value)} placeholder="Leave empty to delete it" />
                <label className="row small nowrap"><input type="checkbox" checked={matchCase} onChange={(e) => setMatchCase(e.target.checked)} />Match case</label>
              </div>
            </>}
          </div>
          <div className="rn-list">
            {!devices.length ? <p className="empty">{where ? `${where} has no devices.` : "Pick a room."}</p> : (
              <table className="grid-table">
                <thead><tr>
                  <th><input type="checkbox" aria-label="Tick all" checked={ticked.size === devices.length}
                             onChange={() => setTicked(ticked.size === devices.length ? new Set() : new Set(devices.map((d) => d.id)))} /></th>
                  <th>Now</th><th /><th>Becomes</th>
                </tr></thead>
                <tbody>
                  {devices.map((d) => {
                    const r = ticked.has(d.id) ? byItem.get(d.id) : undefined;
                    return (
                      <tr key={d.id} className={cx(!ticked.has(d.id) && "dimmed")} onClick={() => flip(d.id)}>
                        <td><input type="checkbox" aria-label={`Rename ${d.name}`} checked={ticked.has(d.id)} onChange={() => flip(d.id)} onClick={(e) => e.stopPropagation()} /></td>
                        <td className="ellip">{d.name}</td>
                        <td className="dim">{r && !r.skipped ? <ArrowRight size={12} strokeWidth={1.8} /> : null}</td>
                        <td className="ellip">{!ticked.has(d.id) ? <span className="dim">not renamed</span>
                          : !r ? <span className="dim">…</span>
                          : r.skipped ? <span className="dim small">{r.skipped}</span>
                          : <b>{r.new}</b>}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </div>
          {error && <p className="err small">{error}</p>}
          <div className="dlg-row">
            <span className="dim small grow">{items.length ? `${plural(changing, "name")} change${changing === 1 ? "s" : ""}, as one approval` : "Tick the devices to rename"}</span>
            <button className="act" onClick={onClose}>Cancel</button>
            <button className="act primary" disabled={busy || !shell.writable || !changing} onClick={() => void propose()}>
              {busy && <Spinner />}Propose {changing ? plural(changing, "rename") : "renames"}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
