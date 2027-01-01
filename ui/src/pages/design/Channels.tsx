import { ClipboardPaste, Copy, Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { api, type Channel, type ChannelKind, type ChannelSpec, type ItemDetail, type MediaChannels } from "../../api";
import { useDialog } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { missing, readPaste } from "../../lib/channelPaste";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import "../../styles/channels.css";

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
  const [bulk, setBulk] = useState<"paste" | "copy" | null>(null);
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
  // Many channels are one proposal: one approval, one undo.
  const addMany = (adds: { kind: ChannelKind; channel: ChannelSpec }[], from?: string) =>
    run(adds.map((x) => ({ op: "media_channel" as const, device: t.device, change: { action: "add" as const, kind: x.kind, channel: x.channel } })),
      `Add ${adds.length} ${adds.length === 1 ? "channel" : "channels"} to ${d.name}${from ? ` from ${from}` : ""}`).then(() => setBulk(null));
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
        <button className="act small" disabled={!w || busy || !list.data?.others?.length} onClick={() => setBulk("copy")}
                title={list.data?.others?.length ? "Add the channels another tuner has and this one doesn't" : "There's no other tuner in the project to copy from"}>
          <Copy size={13} strokeWidth={1.8} />Copy from…
        </button>
        <button className="act small" disabled={!w || busy} onClick={() => setBulk("paste")}
                title="Add many at once, one per line: the number, then the name">
          <ClipboardPaste size={13} strokeWidth={1.8} />Paste list
        </button>
        <button className="act small" disabled={!w || busy || editing === "new"} onClick={() => setEditing("new")}>
          <Plus size={13} strokeWidth={1.8} />Add channel
        </button>
      </div>
      {bulk === "paste" && list.data && (
        <PastePanel kind={t.kind} have={channels} busy={busy} onCancel={() => setBulk(null)}
                    onPropose={(kind, specs) => addMany(specs.map((channel) => ({ kind, channel })))} />
      )}
      {bulk === "copy" && list.data && (
        <CopyPanel others={list.data.others ?? []} have={channels} busy={busy} rev={shell.rev} onCancel={() => setBulk(null)} onPropose={addMany} />
      )}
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

/** Channels pasted as lines of "number name": read as they're typed, with what's new, what the
 *  tuner already has and lines it couldn't read, then proposed together as one change. */
function PastePanel({ kind: initialKind, have, busy, onCancel, onPropose }: {
  kind: ChannelKind; have: Channel[]; busy: boolean; onCancel: () => void; onPropose: (kind: ChannelKind, specs: ChannelSpec[]) => void;
}) {
  const [text, setText] = useState("");
  const [kind, setKind] = useState<ChannelKind>(initialKind);
  const rows = useMemo(() => readPaste(text, have), [text, have]);
  const fresh = rows.flatMap((r) => (r.status === "new" ? [r.spec] : []));
  const count = (s: string) => rows.filter((r) => r.status === s).length;
  const STATUS = { new: <span className="tag on">new</span>, have: <span className="dim small">already here</span>, again: <span className="dim small">twice in the list</span> };
  return (
    <div className="ch-paste">
      <div className="ch-paste-in">
        <label className="small dim" htmlFor="ch-paste">One per line: the number, then the name. Tabs, commas and dashes between them are fine.</label>
        <textarea id="ch-paste" autoFocus className="mono" rows={8} value={text} onChange={(e) => setText(e.target.value)}
                  placeholder={kind === "audio" ? "101.1 KISS FM\n98.5 The Sports Hub" : "5 NBC\n7-1 ABC News"} spellCheck={false}
                  onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); onCancel(); } }} />
        <div className="row">
          <Select value={kind} onValueChange={setKind} options={KINDS} label="Kind" />
          <span className="spread" />
          <button className="act small quiet" onClick={onCancel}>Cancel</button>
          <button className="act small primary" disabled={busy || !fresh.length} onClick={() => onPropose(kind, fresh)}>
            {busy ? <Spinner /> : null}Propose {fresh.length || ""} {fresh.length === 1 ? "channel" : "channels"}
          </button>
        </div>
      </div>
      <div className="ch-paste-out">
        {!rows.length ? <p className="empty">What you paste shows here before anything is proposed.</p> : (
          <>
            <p className="dim small">{fresh.length} new{count("have") ? ` · ${count("have")} already here` : ""}{count("again") ? ` · ${count("again")} repeated` : ""}{count("unread") ? ` · ${count("unread")} not read` : ""}</p>
            <table className="grid-table">
              <thead><tr><th>Line</th><th>Channel</th><th>Name</th><th /></tr></thead>
              <tbody>
                {rows.map((r) => r.status === "unread" ? (
                  <tr key={r.line}><td className="dim mono">{r.line}</td><td colSpan={2} className="dim">{r.text}</td><td><span className="err small">no number first</span></td></tr>
                ) : (
                  <tr key={r.line} className={cx(r.status !== "new" && "dimmed")}>
                    <td className="dim mono">{r.line}</td><td className="mono">{r.spec.channel}</td><td>{r.spec.name}</td><td>{STATUS[r.status]}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </>
        )}
      </div>
    </div>
  );
}

type Tuner = NonNullable<MediaChannels["others"]>[number];

/** Another tuner's channels that this one doesn't have yet (same number and name), each ticked
 *  to copy, with its genre and description. */
function CopyPanel({ others, have, busy, rev, onCancel, onPropose }: {
  others: Tuner[]; have: Channel[]; busy: boolean; rev: number; onCancel: () => void;
  onPropose: (adds: { kind: ChannelKind; channel: ChannelSpec }[], from: string) => void;
}) {
  const [from, setFrom] = useState(String(others[0]?.device ?? ""));
  const src = useLoad(() => (from ? api.mediaChannels(Number(from)) : Promise.resolve(null)), [from, rev]);
  const todo = useMemo(() => missing(src.data?.channels ?? [], have), [src.data, have]);
  const [skip, setSkip] = useState<Set<number>>(new Set());
  const picked = todo.filter((c) => !skip.has(c.id));
  const flip = (id: number) => setSkip((s0) => { const s = new Set(s0); if (s.has(id)) s.delete(id); else s.add(id); return s; });
  const name = (o: Tuner) => (o.room ? `${o.name} · ${o.room}` : o.name);
  const source = others.find((o) => String(o.device) === from);
  return (
    <div className="ch-paste ch-copy">
      <div className="ch-paste-in">
        <label className="small dim">Copy the channels this tuner doesn't have yet from</label>
        <Select value={from} onValueChange={(v) => { setFrom(v); setSkip(new Set()); }} label="Copy from"
                options={others.map((o) => ({ value: String(o.device), label: name(o) }))} />
        {src.data && (
          <p className="dim small">{src.data.channels.length} there · {todo.length} not here yet{todo.length !== picked.length ? ` · ${picked.length} ticked` : ""}</p>
        )}
        <div className="row">
          <span className="spread" />
          <button className="act small quiet" onClick={onCancel}>Cancel</button>
          <button className="act small primary" disabled={busy || !picked.length}
                  onClick={() => onPropose(picked.map((c) => ({ kind: c.kind, channel: { name: c.name, channel: c.channel, genre: c.genre, description: c.description } })), source ? source.name : "another tuner")}>
            {busy ? <Spinner /> : null}Propose {picked.length || ""} {picked.length === 1 ? "channel" : "channels"}
          </button>
        </div>
      </div>
      <div className="ch-paste-out">
        {!src.data ? (src.error ? <Failure error={src.error} retry={src.reload} /> : <Loading what="Reading its channel list" />)
          : !todo.length ? <p className="empty">This tuner already has every channel {source?.name ?? "it"} has.</p> : (
          <table className="grid-table">
            <thead><tr>
              <th><input type="checkbox" aria-label="Tick all" checked={!skip.size} onChange={() => setSkip(skip.size ? new Set() : new Set(todo.map((c) => c.id)))} /></th>
              <th>Channel</th><th>Name</th><th>Genre</th><th>Kind</th>
            </tr></thead>
            <tbody>
              {todo.map((c) => (
                <tr key={c.id} className={cx(skip.has(c.id) && "dimmed")} onClick={() => flip(c.id)}>
                  <td><input type="checkbox" aria-label={`Copy ${c.channel} ${c.name}`} checked={!skip.has(c.id)} onChange={() => flip(c.id)} onClick={(e) => e.stopPropagation()} /></td>
                  <td className="mono">{c.channel}</td><td>{c.name}</td><td>{c.genre}</td><td><span className="tag">{c.kind === "audio" ? "radio" : "TV"}</span></td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}
