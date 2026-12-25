import { Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import { api, type Channel, type ChannelKind, type ChannelSpec, type ItemDetail } from "../../api";
import { useDialog } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";

const KINDS: { value: ChannelKind; label: string }[] = [
  { value: "audio", label: "Radio station" },
  { value: "video", label: "TV channel" },
];

const SEARCH_LABELS: Record<string, string> = {
  FM: "FM radio", AM: "AM radio", CABLE: "cable TV", DIRECTV: "DirecTV", DISH: "Dish", XM: "XM radio", SIRIUS: "Sirius radio",
  OFF_AIR_BROADCAST: "UHF/VHF (off-air) TV", SATELLITE_VIDEO: "satellite TV", INTERNET_RADIO: "internet radio",
};

/** A tuner's channel list, as Composer's Media › Channels: stations and channels kept in
 *  Director's media database for this device. Every edit is a proposal. */
export function ChannelsTab({ d, shell }: { d: ItemDetail; shell: Shell }) {
  const t = d.channels!;
  const list = useLoad(() => api.mediaChannels(t.device), [t.device, shell.rev]);
  const [editing, setEditing] = useState<number | "new" | null>(null);
  const [busy, setBusy] = useState(false);
  const { confirm } = useDialog();
  const w = shell.writable;

  // A channel change isn't project data, so the tree doesn't refresh: read the list again.
  const run = async (change: Parameters<typeof shell.propose>[0], reason: string) => {
    setBusy(true);
    try {
      await shell.propose(change, reason);
    } finally {
      setBusy(false);
      setEditing(null);
      list.reload();
    }
  };
  const save = (kind: ChannelKind, spec: ChannelSpec, c?: Channel) =>
    c
      ? run([{ op: "media_channel", device: t.device, change: { action: "modify", id: c.id, kind, channel: spec } }], `Change ${c.channel} “${c.name}” on ${d.name}`)
      : run([{ op: "media_channel", device: t.device, change: { action: "add", kind, channel: spec } }], `Add ${spec.channel} “${spec.name}” to ${d.name}`);
  const remove = async (c: Channel) => {
    if (await confirm({ title: `Delete ${c.channel} “${c.name}”?`, description: "It goes from this tuner's channel list for every room and remote.", confirmLabel: "Propose deletion", danger: true })) {
      await run([{ op: "media_channel", device: t.device, change: { action: "remove", id: c.id, kind: c.kind } }], `Delete ${c.channel} “${c.name}” from ${d.name}`);
    }
  };

  const channels = list.data?.channels ?? [];
  return (
    <div className="channels">
      <div className="row pad-x channels-head">
        <span className="dim small">
          {SEARCH_LABELS[t.search_type] ?? t.search_type} · {channels.length} {channels.length === 1 ? "channel" : "channels"}
          {t.device !== d.id && <> · kept on its proxy <span className="mono">#{t.device}</span></>}
        </span>
        <span className="spread" />
        <button className="act small quiet" onClick={list.reload} disabled={list.loading} aria-label="Read the list again">
          {list.loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}
        </button>
        <button className="act small" disabled={!w || busy || editing === "new"} onClick={() => setEditing("new")}>
          <Plus size={13} strokeWidth={1.8} />Add channel
        </button>
      </div>
      {!list.data && (list.error ? <Failure error={list.error} retry={list.reload} /> : <Loading what="Reading the channel list" />)}
      {list.data && (
        <table className="grid-table">
          <thead><tr><th>Channel</th><th>Name</th><th>Genre</th><th>Kind</th><th /></tr></thead>
          <tbody>
            {editing === "new" && (
              <ChannelRow kind={t.kind} busy={busy} onCancel={() => setEditing(null)} onSave={(k, s) => save(k, s)}
                          taken={(s) => clash(channels, s)} />
            )}
            {channels.map((c) =>
              editing === c.id ? (
                <ChannelRow key={c.id} c={c} kind={c.kind} busy={busy} onCancel={() => setEditing(null)} onSave={(k, s) => save(k, s, c)}
                            taken={(s) => clash(channels, s, c.id)} />
              ) : (
                <tr key={c.id}>
                  <td className="mono">{c.channel}</td>
                  <td>{c.name}{c.description && <div className="dim small">{c.description}</div>}</td>
                  <td>{c.genre}</td>
                  <td><span className="tag">{c.kind === "audio" ? "radio" : "TV"}</span></td>
                  <td className="right">
                    {w && (
                      <>
                        <button className="icon-btn" aria-label={`Edit ${c.name}`} disabled={busy || editing !== null} onClick={() => setEditing(c.id)}><Pencil size={13} strokeWidth={1.8} /></button>
                        <button className="icon-btn" aria-label={`Delete ${c.name}`} disabled={busy || editing !== null} onClick={() => remove(c)}><Trash2 size={13} strokeWidth={1.8} /></button>
                      </>
                    )}
                  </td>
                </tr>
              ),
            )}
            {!channels.length && editing !== "new" && (
              <tr><td colSpan={5} className="empty">No channels yet. Add the ones this tuner gets, with the number a remote would dial.</td></tr>
            )}
          </tbody>
        </table>
      )}
      <p className="hint">Channels live in the controller's media database, not the project, so a restore point doesn't hold them. Each change can be undone from Activity.</p>
    </div>
  );
}

/** Composer refuses a name and number this tuner already has. */
function clash(list: Channel[], s: ChannelSpec, except?: number): Channel | undefined {
  const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
  return list.find((c) => c.id !== except && same(c.name, s.name) && same(c.channel, s.channel));
}

function ChannelRow({ c, kind: initialKind, busy, onSave, onCancel, taken }: {
  c?: Channel; kind: ChannelKind; busy: boolean;
  onSave: (kind: ChannelKind, s: ChannelSpec) => void; onCancel: () => void; taken: (s: ChannelSpec) => Channel | undefined;
}) {
  const [kind, setKind] = useState<ChannelKind>(initialKind);
  const [s, setS] = useState<ChannelSpec>({ name: c?.name ?? "", channel: c?.channel ?? "", genre: c?.genre ?? "", description: c?.description ?? "" });
  const set = (k: keyof ChannelSpec) => (e: React.ChangeEvent<HTMLInputElement>) => setS((v) => ({ ...v, [k]: e.target.value }));
  const dup = taken(s);
  const problem = !s.channel.trim() ? "Needs its number" : !s.name.trim() ? "Needs a name" : dup ? `Already here as #${dup.id}` : null;
  const same = !!c && kind === c.kind && s.name === c.name && s.channel === c.channel && s.genre === c.genre && s.description === c.description;
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Enter" && !problem && !same) { e.preventDefault(); onSave(kind, s); }
    if (e.key === "Escape") { e.preventDefault(); onCancel(); }
  };
  return (
    <tr className="editing" onKeyDown={keys}>
      <td><input autoFocus className={cx("mono", "pe-input")} value={s.channel} onChange={set("channel")} placeholder="101.1" aria-label="Channel number" size={7} /></td>
      <td>
        <input className="pe-input" value={s.name} onChange={set("name")} placeholder="Name" aria-label="Name" />
        <input className="pe-input small" value={s.description} onChange={set("description")} placeholder="Description (optional)" aria-label="Description" />
      </td>
      <td><input className="pe-input" value={s.genre} onChange={set("genre")} placeholder="Genre" aria-label="Genre" size={10} /></td>
      <td>{c ? <span className="tag">{kind === "audio" ? "radio" : "TV"}</span> : <Select value={kind} onValueChange={setKind} options={KINDS} label="Kind" />}</td>
      <td className="right">
        {problem && (s.name || s.channel) && <span className="err small">{problem} </span>}
        <button className="act small primary" disabled={busy || !!problem || same} onClick={() => onSave(kind, s)}>Propose</button>
        <button className="act small quiet" onClick={onCancel}>Cancel</button>
      </td>
    </tr>
  );
}
