/** Copying one device's settings to others of its kind: tick what to copy (LED colours, button
 *  colours, ramp and click rates, levels, the rest), tick the devices that run the same driver,
 *  and see every setting that would change on each before one approval covers them all. Read
 *  from and proposed by the same `copy_settings`. */

import * as Dialog from "@radix-ui/react-dialog";
import { ArrowRight, Copy } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type CopyPreview, type SettingGroup } from "../../api";
import { Spinner } from "../../components/controls";
import { chain, type Indexed } from "../../lib/project";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";
import "../../styles/copy-settings.css";

export function CopySettings({ shell, idx, from, onClose }: { shell: Shell; idx: Map<number, Indexed>; from: number; onClose: () => void }) {
  const source = idx.get(from)?.node;
  // Same driver, anywhere in the project, nearest rooms first (the source's own room on top).
  const candidates = useMemo(() => {
    const drv = source?.driver?.toLowerCase();
    if (!drv) return [];
    const roomOf = (id: number) => chain(idx, id).reverse().find((n) => n.kind === "room")?.name ?? "";
    const home = roomOf(from);
    return [...idx.values()].map((e) => e.node)
      .filter((n) => n.id !== from && n.kind === "device" && n.driver?.toLowerCase() === drv)
      .map((n) => ({ id: n.id, name: n.name, room: roomOf(n.id) }))
      .sort((a, b) => Number(b.room === home) - Number(a.room === home) || a.room.localeCompare(b.room) || a.name.localeCompare(b.name));
  }, [idx, from, source]);

  const [groups, setGroups] = useState<Set<SettingGroup> | null>(null);
  const [to, setTo] = useState<Set<number>>(new Set());
  const [preview, setPreview] = useState<CopyPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const picked = candidates.filter((c) => to.has(c.id)).map((c) => c.id);
  const groupList = groups ? [...groups] : [];
  const key = JSON.stringify([picked, groupList]);

  useEffect(() => {
    // No group ticked: nothing to copy (an empty list would mean every group to the backend).
    if (groups && !groups.size) { setPreview((p) => p && { ...p, targets: [], changing: 0 }); return; }
    let live = true;
    // Before anything's ticked this still says which groups the source has.
    api.copyPreview({ from, to: picked, groups: groups ? groupList : [] }).then((p) => {
      if (!live) return;
      setPreview(p);
      setError(null);
      // Other settings start unticked: they're the likeliest to be the device's own.
      if (!groups) setGroups(new Set(p.groups.map((g) => g.group).filter((g) => g !== "other")));
    }, (e) => { if (live) setError(errText(e)); });
    return () => { live = false; };
  }, [key]);

  const flip = <T,>(set: Set<T>, v: T) => { const s = new Set(set); if (s.has(v)) s.delete(v); else s.add(v); return s; };
  const byDevice = new Map((preview?.targets ?? []).map((t) => [t.device, t]));
  const changing = preview && picked.length && groupList.length ? preview.changing : 0;
  const settings = preview && picked.length ? preview.targets.reduce((n, t) => n + (t.skipped ? 0 : t.changes.length), 0) : 0;

  const propose = async () => {
    setBusy(true);
    try {
      const o = await shell.settle(api.copySettings({ from, to: picked, groups: groupList }));
      if (o?.status === "applied" || o?.status === "unchanged") onClose();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg cs" aria-describedby={undefined}>
          <Dialog.Title className="dlg-title"><Copy size={16} strokeWidth={1.8} />Copy “{source?.name ?? `#${from}`}” settings to…</Dialog.Title>
          <div className="cs-cols">
            <section>
              <h4>Copy</h4>
              {!preview ? (error ? <p className="err small">{error}</p> : <Spinner />) : !preview.groups.length
                ? <p className="dim small">It has no settings that can be copied.</p>
                : preview.groups.map((g) => (
                  <label key={g.group} className="cs-pick" title={g.settings.join(", ")}>
                    <input type="checkbox" checked={!!groups?.has(g.group)} onChange={() => setGroups(flip(groups ?? new Set(), g.group))} />
                    <span>{g.label}<span className="dim small"> · {g.settings.length > 3 ? `${g.settings.slice(0, 3).join(", ")} and ${g.settings.length - 3} more` : g.settings.join(", ")}</span></span>
                  </label>
                ))}
            </section>
            <section>
              <h4>To <span className="dim">{candidates.length ? `devices that run ${source?.driver}` : ""}</span></h4>
              {!candidates.length ? <p className="dim small">No other device in the project runs {source?.driver ?? "this driver"}.</p> : (
                <div className="cs-targets">
                  <label className="cs-pick all">
                    <input type="checkbox" checked={to.size === candidates.length} onChange={() => setTo(to.size === candidates.length ? new Set() : new Set(candidates.map((c) => c.id)))} />
                    <span className="dim">All {candidates.length}</span>
                  </label>
                  {candidates.map((c) => {
                    const t = to.has(c.id) ? byDevice.get(c.id) : undefined;
                    return (
                      <div key={c.id} className={cx("cs-target", t?.skipped && "dimmed")}>
                        <label className="cs-pick">
                          <input type="checkbox" checked={to.has(c.id)} onChange={() => setTo(flip(to, c.id))} />
                          <span>{c.name}{c.room && <span className="dim"> · {c.room}</span>}</span>
                          {t && <span className="dim small spread-left">{t.skipped ?? plural(t.changes.length, "change")}</span>}
                        </label>
                        {t && !t.skipped && (
                          <ul className="cs-changes">
                            {t.changes.map((x, i) => (
                              <li key={i}><span className="ellip">{x.name}</span><span className="mono dim">{x.from || "empty"}</span><ArrowRight size={11} strokeWidth={1.8} /><span className="mono">{x.to || "empty"}</span></li>
                            ))}
                          </ul>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          </div>
          {error && preview && <p className="err small">{error}</p>}
          <div className="dlg-row">
            <span className="dim small grow">{changing ? `${plural(settings, "setting")} on ${plural(changing, "device")}, as one approval` : picked.length ? "Nothing to change" : "Tick the devices to copy to"}</span>
            <button className="act" onClick={onClose}>Cancel</button>
            <button className="act primary" disabled={busy || !shell.writable || !changing} onClick={() => void propose()}>
              {busy && <Spinner />}Propose {changing ? `for ${plural(changing, "device")}` : ""}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
