/** The smaller built-in agents' tabs: Macros (a list of named programming scripts), Media
 *  Sessions, Media Scenes, Access and Identity. Macros are added and removed, and the Media
 *  Sessions threshold and room groups and Communication groups changed, as approvals; the rest
 *  is shown as the controller has it. Codes and
 *  PINs never reach the UI: the backend masks them before anything is sent here. */

import { createColumnHelper } from "@tanstack/react-table";
import { Layers, ListVideo, Lock, Play, Plus, Workflow } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import {
  api, errText, type AccessData, type CommunicationData, type IdentityData, type MacroView, type MediaSceneView, type MediaSessionsData, type NamedRef, type RoomGroupView,
  type StateNode,
} from "../../../api";
import { DataTable } from "../../../components/DataTable";
import { Tip, useDialog } from "../../../components/Dialogs";
import type { Shell } from "../../../lib/shell";
import { cx, plural } from "../../../lib/ui";
import { AgentSplit, DetailPane, EditIcon, EditorCard, IconAct, MultiPick, ProgramLink, RemoveIcon, useWrites } from "./common";

type AgentRef = { id: number; name: string };
const macroCol = createColumnHelper<MacroView>();

export function MacrosView({ agent, macros, shell, reload }: { agent: AgentRef; macros: MacroView[]; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [picked, setPicked] = useState<number | null>(null);
  const [running, setRunning] = useState(false);
  const sel = macros.find((m) => m.id === picked) ?? null;
  const taken = macros.map((m) => m.name.trim().toLowerCase());

  const add = async () => {
    const name = await dialog.ask({ title: "New macro", placeholder: "e.g. Goodnight", confirmLabel: "Create" });
    if (!name) return;
    if (taken.includes(name.toLowerCase())) { toast.error(`There is already a macro named “${name}”.`); return; }
    await w.propose([{ op: "add_macro", agent: agent.id, name }], `Add the macro “${name}”.`);
  };
  const remove = async (m: MacroView) => {
    const ok = await dialog.confirm({
      title: `Remove “${m.name}”?`, danger: true, confirmLabel: "Remove",
      description: m.steps.length ? `Its steps (${plural(m.steps.length, "line")}) go with it.` : undefined,
    });
    if (ok && await w.propose([{ op: "remove_macro", agent: agent.id, id: m.id }], `Remove the macro “${m.name}”.`)) setPicked(null);
  };
  const run = async (m: MacroView) => {
    setRunning(true);
    try {
      await api.sendCommand(agent.id, "EXECUTE_MACRO", [{ name: "id", type: "INTEGER", value: String(m.id) }]);
      toast.success(`Ran “${m.name}”.`);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setRunning(false);
    }
  };

  const columns = useMemo(() => [
    macroCol.accessor("name", { header: "Macro", cell: (c) => <span className="ellip">{c.getValue()}</span> }),
    macroCol.accessor((m) => m.steps.length, { id: "steps", header: "Steps", meta: { width: 64, align: "right" }, cell: (c) => c.getValue() || <span className="dim">none</span> }),
  ], []);

  const detail = sel && (
    <DetailPane icon={<Workflow size={14} strokeWidth={1.8} />} title={sel.name} tags={<span className="dim mono small">#{sel.id}</span>}
      actions={<>
        <ProgramLink lines={sel.steps.length} label={sel.steps.length ? undefined : "Add steps"} onClick={() => shell.program({ device: agent.id, event: sel.id })} />
        <Tip text={w.why ?? "Run it now"}>
          <span><button className="icon-btn" aria-label="Run now" disabled={!!w.why || running} onClick={() => void run(sel)}><Play size={13} strokeWidth={1.8} /></button></span>
        </Tip>
        <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(sel)}><RemoveIcon /></IconAct>
      </>}>
      {sel.steps.length ? (
        <div className="ag-pad">
          {sel.steps.map((l) => <div key={l.id} className={cx("mono small", !l.enabled && "dim")} style={{ paddingLeft: l.depth * 14 }}>{l.text}</div>)}
        </div>
      ) : <p className="ag-pad dim small">No steps yet. A macro's steps are programming: open it in Programming to add them.</p>}
      <p className="ag-pad dim small">Renaming a macro isn't supported yet; rename it in Composer.</p>
    </DetailPane>
  );

  return (
    <AgentSplit id="macros" detail={detail} bar={<>
      <span className="dim small">{plural(macros.length, "macro")}</span>
      <span className="spread" />
      <Tip text={w.why ?? "Add a macro"}>
        <span><button className="act small primary" disabled={!w.can} onClick={add}><Plus size={13} strokeWidth={2} />Add</button></span>
      </Tip>
    </>}>
      <DataTable data={macros} columns={columns} rowId={(m) => String(m.id)} label="Macros" sort={[{ id: "name", desc: false }]}
        selected={sel ? String(sel.id) : null} onSelect={(m) => setPicked(m.id)}
        onActivate={(m) => shell.program({ device: agent.id, event: m.id })}
        empty={<p className="empty">No macros yet.</p>} />
    </AgentSplit>
  );
}

export function MediaSessionsView({ agent, data, shell, reload }: { agent: AgentRef; data: MediaSessionsData; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [value, setValue] = useState(data.upper_volume ?? 75);
  const [editing, setEditing] = useState<RoomGroupView | "new" | null>(null);
  const problem = value < data.min || value > data.max ? `Use ${data.min} to ${data.max}%.` : null;
  const save = async (name: string, rooms: number[]) => {
    const ok = editing === "new"
      ? await w.propose([{ op: "add_room_group", agent: agent.id, name, rooms }], `Add the room group “${name}”.`)
      : editing && await w.propose([{ op: "modify_room_group", agent: agent.id, id: editing.id, name, rooms }], `Change the room group “${editing.name}”.`);
    if (ok) setEditing(null);
  };
  const remove = async (g: RoomGroupView) => {
    if (await dialog.confirm({ title: `Remove the room group “${g.name}”?`, confirmLabel: "Remove", danger: true })) {
      await w.propose([{ op: "remove_room_group", agent: agent.id, id: g.id }], `Remove the room group “${g.name}”.`);
    }
  };
  return (
    <div className="ag ag-scroll">
      <dl className="ag-dl ag-card">
        <dt>Upper volume</dt>
        <dd className="ag-row">
          <input className="narrow" type="number" min={data.min} max={data.max} value={value} aria-label="Upper volume threshold (%)"
            disabled={!!w.why} onChange={(e) => setValue(Math.round(Number(e.target.value) || 0))} />
          <span className="dim small">% (allowed {data.min} to {data.max})</span>
          <Tip text={w.why ?? problem ?? "Save the threshold"}>
            <span><button className="act small primary" disabled={!w.can || !!problem || value === data.upper_volume}
              onClick={() => void w.propose([{ op: "set_media_session_volume", agent: agent.id, upper_volume: value }], `Set the Media Sessions upper volume threshold to ${value}%.`)}>Save</button></span>
          </Tip>
        </dd>
      </dl>
      <div className="ag-row ag-pad">
        <h4 className="ag-h">Room groups</h4>
        <span className="spread" />
        <Tip text={w.why ?? "Group rooms that share media sessions"}>
          <span><button className="act small" disabled={!w.can} onClick={() => setEditing("new")}><Plus size={13} strokeWidth={2} />Add group</button></span>
        </Tip>
      </div>
      {editing && (
        <GroupEditor key={editing === "new" ? "new" : editing.id} group={editing === "new" ? null : editing} rooms={data.rooms} busy={w.busy}
          taken={data.groups.filter((g) => editing === "new" || g.id !== editing.id).map((g) => g.name.trim().toLowerCase())}
          onCancel={() => setEditing(null)} onSave={save} />
      )}
      <dl className="ag-dl">
        {data.groups.length ? data.groups.map((g) => [
          <dt key={`${g.id}t`}>{g.name || <span className="dim">unnamed</span>}</dt>,
          <dd key={g.id} className="ag-row">
            <span className="ellip">{g.rooms.map((r) => r.name).join(", ") || <span className="dim">no rooms</span>}</span>
            <span className="spread" />
            <IconAct label="Edit" why={w.why} disabled={w.busy} onClick={() => setEditing(g)}><EditIcon /></IconAct>
            <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(g)}><RemoveIcon /></IconAct>
          </dd>,
        ]) : [<dt key="none" className="dim">None</dt>, <dd key="none-d" />]}
      </dl>
      <p className="ag-note ag-pad dim small">Groups are read back from the agent, so this shows the rooms it actually kept.</p>
    </div>
  );
}

function GroupEditor({ group, rooms, taken, busy, onCancel, onSave }: {
  group: RoomGroupView | null; rooms: NamedRef[]; taken: string[]; busy: boolean; onCancel: () => void; onSave: (name: string, rooms: number[]) => void;
}) {
  const [name, setName] = useState(group?.name ?? "");
  const [picked, setPicked] = useState<number[]>(group?.rooms.map((r) => r.id) ?? []);
  const problem = !name.trim() ? "Give it a name." : taken.includes(name.trim().toLowerCase()) ? "Another group has that name." : !picked.length ? "Pick at least one room." : null;
  return (
    <EditorCard icon={<Layers size={15} strokeWidth={1.8} />} title={group ? `Edit “${group.name}”` : "New room group"} problem={problem} busy={busy}
      saveLabel={group ? "Save changes" : "Add group"} onCancel={onCancel} onSave={() => onSave(name.trim(), picked)}>
      <label>Name</label>
      <input autoFocus value={name} placeholder="e.g. Downstairs" onChange={(e) => setName(e.target.value)} />
      <label>Rooms</label>
      <MultiPick options={rooms} value={picked} onChange={setPicked} empty="The project has no rooms." />
    </EditorCard>
  );
}

export function CommunicationView({ agent, data, shell, reload }: { agent: AgentRef; data: CommunicationData; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const add = async () => {
    const name = await dialog.ask({ title: "New intercom group", placeholder: "e.g. Upstairs", confirmLabel: "Create" });
    if (!name) return;
    if (name.toLowerCase() === "all" || data.groups.some((g) => g.name.trim().toLowerCase() === name.toLowerCase())) { toast.error(`There is already a group named “${name}”.`); return; }
    await w.propose([{ op: "add_intercom_group", agent: agent.id, name }], `Add the intercom group “${name}”.`);
  };
  const remove = async (g: { id: number; name: string }) => {
    if (await dialog.confirm({ title: `Remove the intercom group “${g.name}”?`, confirmLabel: "Remove", danger: true })) {
      await w.propose([{ op: "remove_intercom_group", agent: agent.id, id: g.id }], `Remove the intercom group “${g.name}”.`);
    }
  };
  return (
    <div className="ag ag-scroll">
      <div className="ag-row ag-pad">
        <h4 className="ag-h">Groups</h4>
        <span className="spread" />
        <Tip text={w.why ?? "Add an empty group; choose its devices in Composer"}>
          <span><button className="act small" disabled={!w.can} onClick={add}><Plus size={13} strokeWidth={2} />Add group</button></span>
        </Tip>
      </div>
      <dl className="ag-dl">
        <dt>All</dt><dd className="dim">Every intercom device (the agent's own group)</dd>
        {data.groups.map((g) => [
          <dt key={`${g.id}t`}>{g.name}</dt>,
          <dd key={g.id} className="ag-row">
            <span className="dim mono small">#{g.id}</span>
            <span className="spread" />
            <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(g)}><RemoveIcon /></IconAct>
          </dd>,
        ])}
      </dl>
      {data.devices && <><h4 className="ag-h ag-pad">Devices</h4><StateTree node={data.devices} /></>}
      {data.timeout && <><h4 className="ag-h ag-pad">Popup timeout</h4><StateTree node={data.timeout} /></>}
      <p className="ag-note ag-pad dim small">SIP passwords are masked. Group members, the timeout, do not disturb, monitor mode and the Communication Server are changed in Composer.</p>
    </div>
  );
}

const sceneCol = createColumnHelper<MediaSceneView>();

export function MediaScenesView({ scenes }: { scenes: MediaSceneView[] }) {
  const [picked, setPicked] = useState<number | null>(null);
  const sel = scenes.find((s) => s.id === picked) ?? null;
  const columns = useMemo(() => [
    sceneCol.accessor("name", { header: "Scene", cell: (c) => <span className="ellip">{c.getValue() || <span className="dim">unnamed</span>}</span> }),
    sceneCol.accessor("room_count", { header: "Rooms", meta: { width: 62, align: "right" } }),
    sceneCol.accessor("initial_volume", { header: "Volume", meta: { width: 70, align: "right" }, cell: (c) => (c.row.original.discrete_volume ? `${c.getValue()}%` : <span className="dim">room's</span>) }),
  ], []);
  const detail = sel && (
    <DetailPane icon={<ListVideo size={14} strokeWidth={1.8} />} title={sel.name || "Unnamed scene"} tags={<span className="dim mono small">#{sel.id}</span>}>
      <dl className="ag-dl">
        <dt>Always active</dt><dd>{sel.always_active ? "Yes" : "No"}</dd>
        <dt>Volume</dt><dd>{sel.discrete_volume ? `${sel.initial_volume}% when it starts` : "Each room keeps its own"}</dd>
      </dl>
      {sel.rooms && <StateTree node={sel.rooms} />}
    </DetailPane>
  );
  return (
    <AgentSplit id="media-scenes" detail={detail} bar={<>
      <span className="dim small">{plural(scenes.length, "scene")}</span>
      <span className="spread" />
      <span className="dim small">Shown as the controller has them; change them in Composer.</span>
    </>}>
      <DataTable data={scenes} columns={columns} rowId={(s) => String(s.id)} label="Media scenes" sort={[{ id: "name", desc: false }]}
        selected={sel ? String(sel.id) : null} onSelect={(s) => setPicked(s.id)} empty={<p className="empty">No media scenes yet.</p>} />
    </AgentSplit>
  );
}

export function AccessView({ data }: { data: AccessData }) {
  return (
    <div className="ag ag-scroll">
      <dl className="ag-dl ag-card">
        <dt>Access code</dt><dd>{data.code_set ? <span className="mono">••••</span> : <span className="dim">none</span>} <span className="dim small">never shown here</span></dd>
        <dt>Active</dt><dd>{data.active ? "Yes" : "No"}</dd>
        <dt>Hide digits</dt><dd>{data.hide_digits ? "Yes" : "No"}</dd>
        {data.lock_timeout != null && <><dt>Lock timeout</dt><dd>{data.lock_timeout}</dd></>}
      </dl>
      <h4 className="ag-h ag-pad">Needs the code</h4>
      <dl className="ag-dl">
        {data.features.map((f) => [
          <dt key={`${f.feature}t`}>{f.label}</dt>,
          <dd key={f.feature}>{f.locked ? <span className="row nowrap"><Lock size={12} strokeWidth={1.8} />Locked</span> : <span className="dim">Unlocked</span>}</dd>,
        ])}
      </dl>
      <p className="ag-note ag-pad dim small">Shown as the controller has it; change it in Composer.</p>
    </div>
  );
}

export function IdentityView({ data }: { data: IdentityData }) {
  const users = data.users?.children ?? [];
  return (
    <div className="ag ag-scroll">
      <h4 className="ag-h ag-pad">Users</h4>
      {users.length ? <StateTree node={data.users!} /> : <p className="ag-pad dim small">The agent lists no users.</p>}
      {!!data.preferences?.children?.length && <><h4 className="ag-h ag-pad">Preferences</h4><StateTree node={data.preferences} /></>}
      {!!data.stored?.children?.length && <><h4 className="ag-h ag-pad">Stored</h4><StateTree node={data.stored} /></>}
      <p className="ag-note ag-pad dim small">PINs and passwords are masked. Shown as the controller has it; change it in Composer.</p>
    </div>
  );
}

/** Stored XML as an indented outline: element names, attributes and text. */
export function StateTree({ node, depth = 0 }: { node: StateNode; depth?: number }) {
  const kids = node.children ?? [];
  return (
    <div className="mono small" style={{ paddingLeft: depth ? 14 : 12 }}>
      <div>
        <span className="dim">{node.name}</span>
        {(node.attrs ?? []).map(([k, v]) => <span key={k} className="dim"> {k}=<span>{v}</span></span>)}
        {node.text != null && <span>: {node.text}</span>}
        {node.truncated && <span className="dim"> (cut short)</span>}
      </div>
      {kids.map((c, i) => <StateTree key={i} node={c} depth={depth + 1} />)}
    </div>
  );
}
