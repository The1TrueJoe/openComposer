/** The smaller built-in agents' tabs: Macros (a list of named programming scripts), Media
 *  Sessions, Communication, Media Scenes, Access and Identity (with the touch screens' UI
 *  settings). Every change goes out as an approval. Ones that match what Composer sends but
 *  haven't been tried on a controller are marked untested. Codes, PINs and passwords never reach
 *  the UI: the backend masks them before anything is sent here. */

import { createColumnHelper } from "@tanstack/react-table";
import { Layers, ListVideo, Lock, Play, Plus, Workflow } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import {
  api, errText, type AccessChange, type AccessData, type CommServerMode, type CommunicationData, type ExDeviceSpec, type FeatureMode, type GroupRoom, type IdentityChange,
  type IdentityData, type IntercomChange, type IntercomOption, type MacroView, type MediaSceneRoom, type MediaScenesData, type MediaSceneView, type MediaSessionsData,
  type NamedRef, type Op, type RingType, type RoomGroupView, type StateNode, type TouchScreenSetting,
} from "../../../api";
import { DataTable } from "../../../components/DataTable";
import { Tip, useDialog } from "../../../components/Dialogs";
import type { Shell } from "../../../lib/shell";
import { cx, plural } from "../../../lib/ui";
import { AgentSplit, DetailPane, EditIcon, EditorCard, IconAct, MultiPick, ProgramLink, Ref, RemoveIcon, useWrites } from "./common";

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
      <p className="ag-pad dim small">The Macros agent has no rename. To rename one, add a macro with the new name, copy these steps to it, point anything that runs this macro at the new one, then remove this one.</p>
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
  group: RoomGroupView | null; rooms: GroupRoom[]; taken: string[]; busy: boolean; onCancel: () => void; onSave: (name: string, rooms: number[]) => void;
}) {
  const [name, setName] = useState(group?.name ?? "");
  const [picked, setPicked] = useState<number[]>(group?.rooms.map((r) => r.id) ?? []);
  const out = picked.map((id) => rooms.find((r) => r.id === id)).filter((r) => r && !r.eligible).map((r) => r!.name);
  const problem = !name.trim() ? "Give it a name." : taken.includes(name.trim().toLowerCase()) ? "Another group has that name."
    : !picked.length ? "Pick at least one room." : out.length ? `${out.join(", ")} can't be grouped; take ${out.length === 1 ? "it" : "them"} out.` : null;
  return (
    <EditorCard icon={<Layers size={15} strokeWidth={1.8} />} title={group ? `Edit “${group.name}”` : "New room group"} problem={problem} busy={busy}
      saveLabel={group ? "Save changes" : "Add group"} onCancel={onCancel} onSave={() => onSave(name.trim(), picked)}>
      <label>Name</label>
      <input autoFocus value={name} placeholder="e.g. Downstairs" onChange={(e) => setName(e.target.value)} />
      <label>Rooms</label>
      <MultiPick options={rooms} value={picked} onChange={setPicked} empty="The project has no rooms."
        unavailable={(o) => (rooms.find((r) => r.id === o.id)?.eligible === false ? "doesn't play Control4 digital media, so it can't be grouped" : null)} />
    </EditorCard>
  );
}

/** Says a change matches what Composer sends but hasn't been tried on a controller yet. */
const Untested = ({ what = "Untested" }: { what?: string }) => <span className="ag-untested" title="Matches what Composer sends; not yet tried on a controller">{what}</span>;

type IntercomGroupView = CommunicationData["groups"][number];

export function CommunicationView({ agent, data, shell, reload }: { agent: AgentRef; data: CommunicationData; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [editing, setEditing] = useState<IntercomGroupView | null>(null);
  const [timeout, setTimeoutValue] = useState(data.timeout ?? 40);
  const [lo, hi] = data.timeout_range;
  const send = (change: IntercomChange, reason: string) => w.propose([{ op: "intercom_setting", agent: agent.id, change }], reason);
  const taken = (name: string, own?: number) => name.toLowerCase() === "all" || data.groups.some((g) => g.id !== own && g.name.trim().toLowerCase() === name.toLowerCase());
  const add = async () => {
    const name = await dialog.ask({ title: "New intercom group", placeholder: "e.g. Upstairs", confirmLabel: "Create" });
    if (!name) return;
    if (taken(name)) { toast.error(`There is already a group named “${name}”.`); return; }
    await w.propose([{ op: "add_intercom_group", agent: agent.id, name }], `Add the intercom group “${name}”.`);
  };
  const remove = async (g: { id: number; name: string }) => {
    if (await dialog.confirm({ title: `Remove the intercom group “${g.name}”?`, confirmLabel: "Remove", danger: true })) {
      await w.propose([{ op: "remove_intercom_group", agent: agent.id, id: g.id }], `Remove the intercom group “${g.name}”.`);
    }
  };
  const saveGroup = async (g: IntercomGroupView, name: string, members: number[], ring: RingType) => {
    const ops: Op[] = [];
    if (name !== g.name) ops.push({ op: "rename_intercom_group", agent: agent.id, id: g.id, name });
    if (members.join() !== g.members.map((m) => m.id).join()) ops.push({ op: "set_intercom_group_members", agent: agent.id, group: name, devices: members });
    if (ring !== g.ring_type) ops.push({ op: "set_intercom_ring_type", agent: agent.id, group: name, ring_type: ring });
    if (!ops.length || await w.propose(ops, `Change the intercom group “${g.name}”.`)) setEditing(null);
  };
  const cs = data.comm_server;
  const addController = async () => {
    const name = await dialog.ask({ title: "Controller name", placeholder: "e.g. Guest house" });
    const address = name && await dialog.ask({ title: `Address of “${name}”`, placeholder: "IP address or host name" });
    if (name && address) await send({ setting: "add_comm_server_controller", controller: { name, address, extension: "", group: "" } }, `Add controller “${name}” to the Communication Server.`);
  };
  const addEvent = async () => {
    const name = await dialog.ask({ title: "New Communication Server event", placeholder: "e.g. Gate call" });
    if (name) await send({ setting: "add_comm_server_event", name }, `Add the Communication Server event “${name}”.`);
  };
  const [ex, setEx] = useState<ExDeviceSpec | null>(null);
  return (
    <div className="ag ag-scroll">
      <div className="ag-row ag-pad">
        <h4 className="ag-h">Groups</h4>
        <span className="spread" />
        <Tip text={w.why ?? "Add a group, then choose its devices"}>
          <span><button className="act small" disabled={!w.can} onClick={add}><Plus size={13} strokeWidth={2} />Add group</button></span>
        </Tip>
      </div>
      {editing && <IntercomGroupEditor key={editing.id} group={editing} devices={data.devices} busy={w.busy} taken={(n) => taken(n, editing.id)}
        onCancel={() => setEditing(null)} onSave={(n, m, r) => void saveGroup(editing, n, m, r)} />}
      <dl className="ag-dl">
        <dt>All</dt><dd className="dim">Every intercom device (the agent's own group)</dd>
        {data.groups.map((g) => [
          <dt key={`${g.id}t`}>{g.name}</dt>,
          <dd key={g.id} className="ag-row">
            <span className="ellip">{g.members.map((m) => m.name).join(", ") || <span className="dim">no devices</span>}</span>
            <span className="dim small">{g.ring_type === "HUNT" ? "one after another" : "all at once"}</span>
            <span className="spread" />
            <IconAct label="Edit" why={w.why} disabled={w.busy} onClick={() => setEditing(g)}><EditIcon /></IconAct>
            <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(g)}><RemoveIcon /></IconAct>
          </dd>,
        ])}
      </dl>
      <dl className="ag-dl ag-card">
        <dt>Ring for</dt>
        <dd className="ag-row">
          <input className="narrow" type="number" min={lo} max={hi} value={timeout} aria-label="Seconds a call rings" disabled={!!w.why}
            onChange={(e) => setTimeoutValue(Math.round(Number(e.target.value) || 0))} />
          <span className="dim small">s before a call stops ({lo} to {hi})</span>
          <button className="act small primary" disabled={!w.can || timeout < lo || timeout > hi || timeout === data.timeout}
            onClick={() => void w.propose([{ op: "set_intercom_timeout", agent: agent.id, seconds: timeout, before: data.timeout }], `Ring intercom calls for ${timeout} s.`)}>Save</button>
        </dd>
      </dl>
      <h4 className="ag-h ag-pad">Devices</h4>
      <dl className="ag-dl">
        {data.endpoints.map((e) => [
          <dt key={`${e.id}t`}>{e.name}</dt>,
          <dd key={e.id} className="ag-row">
            {e.door_station && <span className="tag">door station</span>}
            {e.has_dnd && <span className="dim small">Do Not Disturb: {e.dnd || "off"}</span>}
            {e.has_monitor_mode && <span className="dim small">Monitor Mode: {e.monitor_mode || "off"}</span>}
          </dd>,
        ])}
        {!data.endpoints.length && [<dt key="none" className="dim">None</dt>, <dd key="none-d" />]}
      </dl>
      <p className="ag-note ag-pad dim small">Do Not Disturb and Monitor Mode are set on each device, so they're shown here but not changed. SIP passwords never reach this page.</p>

      <div className="ag-row ag-pad"><h4 className="ag-h">Communication Server</h4><Untested /></div>
      <dl className="ag-dl ag-card">
        <dt>Mode</dt>
        <dd className="ag-row">
          <select value={cs.mode ?? ""} disabled={!w.can} aria-label="Communication Server mode"
            onChange={(e) => void send({ setting: "comm_server_mode", mode: e.target.value as CommServerMode }, `Set the Communication Server mode to ${e.target.value}.`)}>
            {cs.mode == null && <option value="">{cs.mode_text || "Not set"}</option>}
            <option value="disabled">Disabled</option>
            <option value="client">Client of another controller</option>
            <option value="server" disabled={!cs.can_be_server}>This controller is the server{cs.can_be_server ? "" : " (needs a CA-10, CORE 5 or EA-5)"}</option>
          </select>
        </dd>
        {cs.mode === "client" && <><dt>Server address</dt><dd className="ag-row"><span className="mono">{cs.address || "none"}</span>
          <button className="act small" disabled={!w.can} onClick={async () => {
            const address = await dialog.ask({ title: "Communication Server address", initial: cs.address, placeholder: "IP address or host name" });
            if (address) await send({ setting: "comm_server_address", address }, `Use the Communication Server at ${address}.`);
          }}>Change</button></dd></>}
        {cs.mode === "server" && <>
          <dt>Controllers</dt>
          <dd>
            {cs.controllers.map((x) => <div key={x.name} className="ag-row"><span>{x.name}</span><span className="dim mono small">{x.address}</span><span className="spread" />
              <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => void send({ setting: "remove_comm_server_controller", name: x.name }, `Remove controller “${x.name}” from the Communication Server.`)}><RemoveIcon /></IconAct></div>)}
            <button className="act small" disabled={!w.can} onClick={() => void addController()}><Plus size={13} strokeWidth={2} />Add controller</button>
          </dd>
          <dt>Events</dt>
          <dd>
            {cs.events.map((x) => <div key={x.id} className="ag-row"><span>{x.name}</span><span className="spread" />
              <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => void send({ setting: "remove_comm_server_event", name: x.name }, `Remove the Communication Server event “${x.name}”.`)}><RemoveIcon /></IconAct></div>)}
            <button className="act small" disabled={!w.can} onClick={() => void addEvent()}><Plus size={13} strokeWidth={2} />Add event</button>
          </dd>
        </>}
      </dl>

      <div className="ag-row ag-pad"><h4 className="ag-h">Advanced</h4><Untested /></div>
      <dl className="ag-dl ag-card">
        {INTERCOM_OPTIONS.map(([k, label]) => [
          <dt key={`${k}t`}>{label}</dt>,
          <dd key={k}>
            {data.options[k] == null ? <span className="dim">unknown</span> : (
              <label className="ag-check"><input type="checkbox" checked={!!data.options[k]} disabled={!w.can}
                onChange={(e) => void send({ setting: "option", option: k, on: e.target.checked }, `${e.target.checked ? "Turn on" : "Turn off"} ${label.toLowerCase()}.`)} />{data.options[k] ? "On" : "Off"}</label>
            )}
          </dd>,
        ])}
        <dt>Gateway</dt>
        <dd className="ag-row"><span>{data.gateway_status ?? "unknown"}</span>{data.sip_proxy_ip && <span className="dim mono small">{data.sip_proxy_ip}</span>}
          <button className="act small" disabled={!w.can} onClick={() => void send({ setting: "refresh_gateway" }, "Have the Communication agent reconnect to its gateway.")}>Reconnect</button></dd>
      </dl>

      <div className="ag-row ag-pad">
        <h4 className="ag-h">External devices</h4><Untested />
        <span className="spread" />
        <button className="act small" disabled={!w.can} onClick={() => setEx({ caller_id: "", sip_aor: "", password: "" })}><Plus size={13} strokeWidth={2} />Add device</button>
      </div>
      {ex && (
        <EditorCard icon={<Plus size={15} strokeWidth={1.8} />} title="New external device" busy={w.busy} saveLabel="Add device"
          problem={!ex.caller_id.trim() ? "Give it a caller ID." : !ex.sip_aor.trim() ? "Give its SIP address." : !ex.password ? "Give its SIP password." : null}
          onCancel={() => setEx(null)} onSave={async () => { if (await send({ setting: "add_external_device", device: ex }, `Add the external intercom device “${ex.caller_id}”.`)) setEx(null); }}>
          <label>Caller ID</label><input value={ex.caller_id} onChange={(e) => setEx({ ...ex, caller_id: e.target.value })} />
          <label>SIP address</label><input value={ex.sip_aor} placeholder="user@host" onChange={(e) => setEx({ ...ex, sip_aor: e.target.value })} />
          <label>SIP password</label><input type="password" autoComplete="new-password" value={ex.password ?? ""} onChange={(e) => setEx({ ...ex, password: e.target.value })} />
          <label>Kind</label>
          <div className="ag-row">
            <label className="ag-check"><input type="checkbox" checked={!!ex.door_station} onChange={(e) => setEx({ ...ex, door_station: e.target.checked })} />Door station</label>
            <label className="ag-check"><input type="checkbox" checked={!!ex.mobile_user} onChange={(e) => setEx({ ...ex, mobile_user: e.target.checked })} />Mobile app</label>
          </div>
        </EditorCard>
      )}
      <dl className="ag-dl">
        {data.exdevices.map((x) => [
          <dt key={`${x.id}t`}>{x.caller_id}</dt>,
          <dd key={x.id} className="ag-row"><span className="dim mono small">{x.sip_aor}</span>{x.door_station && <span className="tag">door station</span>}<span className="spread" />
            <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={async () => {
              if (await dialog.confirm({ title: `Remove “${x.caller_id}”?`, confirmLabel: "Remove", danger: true })) await send({ setting: "remove_external_device", id: x.id }, `Remove the external intercom device “${x.caller_id}”.`);
            }}><RemoveIcon /></IconAct></dd>,
        ])}
        {!data.exdevices.length && [<dt key="none" className="dim">None</dt>, <dd key="none-d" />]}
      </dl>
    </div>
  );
}

const INTERCOM_OPTIONS: [IntercomOption, string][] = [
  ["gateway_tls", "TLS to the gateway"], ["gateway_srtp", "Encrypted media (SRTP)"], ["strict_security", "Secure all communication"],
  ["snapshot_on_doorbell", "Snapshot when a doorbell rings"], ["new_alt_camera_mode", "New alternate camera mode"],
];

/** A group's name, members (in ring order) and ring type. */
function IntercomGroupEditor({ group, devices, busy, taken, onCancel, onSave }: {
  group: IntercomGroupView; devices: CommunicationData["devices"]; busy: boolean; taken: (name: string) => boolean;
  onCancel: () => void; onSave: (name: string, members: number[], ring: RingType) => void;
}) {
  const [name, setName] = useState(group.name);
  const [members, setMembers] = useState(group.members.map((m) => m.id));
  const [ring, setRing] = useState<RingType>(group.ring_type);
  const label = (id: number) => { const d = devices.find((x) => x.id === id) ?? group.members.find((x) => x.id === id); return d ? `${d.name}${d.room ? ` · ${d.room}` : ""}` : `#${id}`; };
  const problem = !name.trim() ? "Give it a name." : name.trim().length > 30 ? "Use at most 30 characters." : /['@!]/.test(name) ? "Leave out ' @ and !." : taken(name.trim()) ? "Another group has that name." : null;
  const move = (i: number, j: number) => setMembers((m) => { const n = [...m]; [n[i], n[j]] = [n[j], n[i]]; return n; });
  return (
    <EditorCard icon={<Layers size={15} strokeWidth={1.8} />} title={`Edit “${group.name}”`} problem={problem} busy={busy} saveLabel="Save changes"
      onCancel={onCancel} onSave={() => onSave(name.trim(), members, ring)}>
      <label>Name</label>
      <input autoFocus value={name} onChange={(e) => setName(e.target.value)} />
      <label>Rings</label>
      <select value={ring} onChange={(e) => setRing(e.target.value as RingType)}>
        <option value="RING_ALL">Every device at once</option>
        <option value="HUNT">One device after another, in this order</option>
      </select>
      <label>Devices</label>
      <div>
        {members.map((id, i) => (
          <div key={id} className="ag-row">
            <span className="dim small">{i + 1}</span><span className="ellip">{label(id)}</span><span className="spread" />
            <button type="button" className="icon-btn" disabled={i === 0} aria-label="Move up" onClick={() => move(i, i - 1)}>↑</button>
            <button type="button" className="icon-btn" disabled={i === members.length - 1} aria-label="Move down" onClick={() => move(i, i + 1)}>↓</button>
            <button type="button" className="icon-btn" aria-label="Take out" onClick={() => setMembers(members.filter((x) => x !== id))}>×</button>
          </div>
        ))}
        <MultiPick options={devices.filter((d) => !members.includes(d.id)).map((d) => ({ id: d.id, name: d.name, room: d.room || null }))} value={[]}
          onChange={(ids) => setMembers([...members, ...ids])} empty="Every device is in the group."
          unavailable={(o) => (devices.find((d) => d.id === o.id)?.can_join === false ? "door stations, external devices other than the mobile app and the admin user can't be in a group" : null)} />
      </div>
    </EditorCard>
  );
}

const sceneCol = createColumnHelper<MediaSceneView>();

export function MediaScenesView({ agent, data, shell, reload }: { agent: AgentRef; data: MediaScenesData; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const scenes = data.scenes;
  const [picked, setPicked] = useState<number | null>(null);
  const [editing, setEditing] = useState(false);
  const sel = scenes.find((s) => s.id === picked) ?? null;
  const columns = useMemo(() => [
    sceneCol.accessor("name", { header: "Scene", cell: (c) => <span className="ellip">{c.getValue() || <span className="dim">unnamed</span>}</span> }),
    sceneCol.accessor("room_count", { header: "Rooms", meta: { width: 62, align: "right" } }),
    sceneCol.accessor("initial_volume", { header: "Volume", meta: { width: 70, align: "right" }, cell: (c) => (c.row.original.discrete_volume ? `${c.getValue()}%` : <span className="dim">room's</span>) }),
  ], []);
  const add = async () => {
    const name = await dialog.ask({ title: "New media scene", placeholder: "e.g. Party", confirmLabel: "Create" });
    if (name) await w.propose([{ op: "add_media_scene", agent: agent.id, name }], `Add the media scene “${name}”.`);
  };
  const remove = async (s: MediaSceneView) => {
    if (await dialog.confirm({ title: `Remove the media scene “${s.name}”?`, confirmLabel: "Remove", danger: true })) {
      if (await w.propose([{ op: "remove_media_scene", agent: agent.id, id: s.id }], `Remove the media scene “${s.name}”.`)) setPicked(null);
    }
  };
  const detail = sel && (editing ? (
    <MediaSceneEditor key={sel.id} scene={sel} rooms={data.all_rooms} busy={w.busy} onCancel={() => setEditing(false)} onSave={async (name, rooms, options) => {
      const ops: Op[] = [{ op: "modify_media_scene", agent: agent.id, id: sel.id, scene: { name, rooms } }];
      if (options.always_active !== sel.always_active || options.discrete_volume !== sel.discrete_volume || options.initial_volume !== sel.initial_volume) {
        ops.push({ op: "set_media_scene_options", agent: agent.id, id: sel.id, options });
      }
      if (await w.propose(ops, `Change the media scene “${sel.name}”.`)) setEditing(false);
    }} />
  ) : (
    <DetailPane icon={<ListVideo size={14} strokeWidth={1.8} />} title={sel.name || "Unnamed scene"} tags={<span className="dim mono small">#{sel.id}</span>}
      actions={<>
        <IconAct label="Edit" why={w.why} disabled={w.busy} onClick={() => setEditing(true)}><EditIcon /></IconAct>
        <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => remove(sel)}><RemoveIcon /></IconAct>
      </>}>
      <dl className="ag-dl">
        <dt>Always active</dt><dd>{sel.always_active ? "Yes" : "No"}</dd>
        <dt>Volume</dt><dd>{sel.discrete_volume ? `${sel.initial_volume}% when it starts` : "Each room keeps its own"}</dd>
        {sel.rooms.map((r) => [
          <dt key={`${r.room.id}t`}>{r.room.name}</dt>,
          <dd key={r.room.id} className="dim small">{r.settings.volume}%{[r.settings.selections_linked && "selection", r.settings.volume_linked && "volume", r.settings.mute_linked && "mute", r.settings.room_off_linked && "room off"].filter(Boolean).map((x) => `, follows ${x}`).join("")}</dd>,
        ])}
      </dl>
    </DetailPane>
  ));
  return (
    <AgentSplit id="media-scenes" detail={detail} bar={<>
      <span className="dim small">{plural(scenes.length, "scene")}</span>
      <span className="spread" />
      <Tip text={w.why ?? "Add a media scene, then pick its rooms"}>
        <span><button className="act small" disabled={!w.can} onClick={add}><Plus size={13} strokeWidth={2} />Add scene</button></span>
      </Tip>
    </>}>
      <DataTable data={scenes} columns={columns} rowId={(s) => String(s.id)} label="Media scenes" sort={[{ id: "name", desc: false }]}
        selected={sel ? String(sel.id) : null} onSelect={(s) => { setPicked(s.id); setEditing(false); }} empty={<p className="empty">No media scenes yet.</p>} />
    </AgentSplit>
  );
}

function MediaSceneEditor({ scene, rooms, busy, onCancel, onSave }: {
  scene: MediaSceneView; rooms: NamedRef[]; busy: boolean; onCancel: () => void;
  onSave: (name: string, rooms: MediaSceneRoom[], options: { always_active: boolean; discrete_volume: boolean; initial_volume: number }) => void;
}) {
  const [name, setName] = useState(scene.name);
  const [list, setList] = useState<MediaSceneRoom[]>(scene.rooms.map((r) => ({ ...r.settings })));
  const [o, setO] = useState({ always_active: scene.always_active, discrete_volume: scene.discrete_volume, initial_volume: scene.initial_volume });
  const set = (i: number, patch: Partial<MediaSceneRoom>) => setList(list.map((r, j) => (i === j ? { ...r, ...patch } : r)));
  const pct = (v: string) => Math.max(0, Math.min(100, Math.round(Number(v) || 0)));
  const nameOf = (id: number) => rooms.find((r) => r.id === id)?.name ?? `#${id}`;
  const fresh = (room: number): MediaSceneRoom => ({ room, volume: 30, selections_linked: true, volume_linked: true, mute_linked: true, room_off_linked: true, set_initial_volume: false });
  return (
    <EditorCard icon={<ListVideo size={15} strokeWidth={1.8} />} title={`Edit “${scene.name}”`} problem={!name.trim() ? "Give it a name." : null} busy={busy} saveLabel="Save changes"
      onCancel={onCancel} onSave={() => onSave(name.trim(), list, o)}>
      <label>Name</label>
      <input value={name} onChange={(e) => setName(e.target.value)} />
      <label>Options</label>
      <div className="ag-row">
        <label className="ag-check"><input type="checkbox" checked={o.always_active} onChange={(e) => setO({ ...o, always_active: e.target.checked })} />Always active</label>
        <label className="ag-check"><input type="checkbox" checked={o.discrete_volume} onChange={(e) => setO({ ...o, discrete_volume: e.target.checked })} />One starting volume</label>
        {o.discrete_volume && <><input className="narrow" type="number" min={0} max={100} value={o.initial_volume} aria-label="Starting volume (%)" onChange={(e) => setO({ ...o, initial_volume: pct(e.target.value) })} /><span className="dim small">%</span></>}
      </div>
      <label>Rooms</label>
      <div>
        {list.map((r, i) => (
          <div key={r.room} className="ag-row">
            <b className="ellip">{nameOf(r.room)}</b>
            <input className="narrow" type="number" min={0} max={100} value={r.volume} aria-label={`${nameOf(r.room)} volume (%)`} onChange={(e) => set(i, { volume: pct(e.target.value) })} />
            <span className="dim small">%</span>
            {([["selections_linked", "selection"], ["volume_linked", "volume"], ["mute_linked", "mute"], ["room_off_linked", "room off"]] as const).map(([k, l]) => (
              <label key={k} className="ag-check"><input type="checkbox" checked={r[k]} onChange={(e) => set(i, { [k]: e.target.checked } as Partial<MediaSceneRoom>)} />{l}</label>
            ))}
            <span className="spread" />
            <button type="button" className="icon-btn" aria-label={`Take ${nameOf(r.room)} out`} onClick={() => setList(list.filter((_, j) => j !== i))}>×</button>
          </div>
        ))}
        <MultiPick options={rooms.filter((r) => !list.some((x) => x.room === r.id))} value={[]} onChange={(ids) => setList([...list, ...ids.map(fresh)])} empty="Every room is in the scene." />
      </div>
    </EditorCard>
  );
}

const MODES: FeatureMode[] = ["Unlocked", "Locked", "Hidden"];

export function AccessView({ agent, data, shell, reload }: { agent: AgentRef; data: AccessData; shell: Shell; reload: () => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [timeout, setTimeoutValue] = useState(data.lock_timeout ?? 1);
  const set = (change: AccessChange, reason: string) => w.propose([{ op: "set_access", agent: agent.id, change }], reason);
  return (
    <div className="ag ag-scroll">
      <dl className="ag-dl ag-card">
        <dt>Access code</dt>
        <dd className="ag-row">{data.code_set ? <span className="mono">••••</span> : <span className="dim">none</span>} <span className="dim small">never shown here</span>
          <button className="act small" disabled={!w.can} onClick={async () => {
            const code = await dialog.ask({ title: "New access code", description: "Digits people enter on a navigator to unlock locked features.", placeholder: "e.g. 2468" });
            if (code) { if (!/^\d{1,8}$/.test(code)) toast.error("Use 1 to 8 digits."); else await set({ setting: "code", code }, "Change the access code."); }
          }}>Change</button></dd>
        <dt>Active</dt>
        <dd><label className="ag-check"><input type="checkbox" checked={data.active} disabled={!w.can} onChange={(e) => void set({ setting: "active", on: e.target.checked }, `${e.target.checked ? "Turn on" : "Turn off"} the access code.`)} />{data.active ? "Yes" : "No"}</label></dd>
        <dt>Hide digits</dt>
        <dd><label className="ag-check"><input type="checkbox" checked={data.hide_digits} disabled={!w.can} onChange={(e) => void set({ setting: "hide_digits", on: e.target.checked }, `${e.target.checked ? "Hide" : "Show"} the access code's digits as they're entered.`)} />{data.hide_digits ? "Yes" : "No"}</label></dd>
        <dt>Lock again after</dt>
        <dd className="ag-row">
          <input className="narrow" type="number" min={1} value={timeout} aria-label="Lock timeout (minutes)" disabled={!!w.why} onChange={(e) => setTimeoutValue(Math.max(1, Math.round(Number(e.target.value) || 1)))} />
          <span className="dim small">min</span>
          <button className="act small primary" disabled={!w.can || timeout === data.lock_timeout} onClick={() => void set({ setting: "lock_timeout", value: timeout }, `Lock navigators again after ${timeout} min.`)}>Save</button>
        </dd>
      </dl>
      <h4 className="ag-h ag-pad">Features</h4>
      <dl className="ag-dl">
        {data.features.map((f) => [
          <dt key={`${f.feature}t`}>{f.label}</dt>,
          <dd key={f.feature} className="ag-row">
            {f.mode === "Locked" && <Lock size={12} strokeWidth={1.8} />}
            <select value={f.mode ?? ""} disabled={!w.can} aria-label={`${f.label} access`}
              onChange={(e) => void set({ setting: "feature", feature: f.feature, mode: e.target.value as FeatureMode }, `Set ${f.label} to ${e.target.value.toLowerCase()}.`)}>
              {f.mode == null && <option value="">not set</option>}
              {MODES.filter((m) => m !== "Hidden" || f.hideable).map((m) => <option key={m} value={m}>{m === "Locked" ? "Needs the code" : m === "Hidden" ? "Hidden" : "Open"}</option>)}
            </select>
          </dd>,
        ])}
      </dl>
      <p className="ag-note ag-pad dim small">These are the main user's settings.</p>
    </div>
  );
}

export function IdentityView({ agent, data, shell, reload, onSelect }: { agent: AgentRef; data: IdentityData; shell: Shell; reload: () => void; onSelect: (id: number) => void }) {
  const dialog = useDialog();
  const w = useWrites(shell, reload);
  const [newUser, setNewUser] = useState<{ username: string; password: string } | null>(null);
  const [screen, setScreen] = useState<IdentityData["screens"][number] | null>(null);
  const act = (change: IdentityChange, reason: string) => w.propose([{ op: "identity_user", agent: agent.id, change }], reason);
  const ask = async (username: string, what: "remove_user" | "clear_preferences" | "clear_favorites", title: string) => {
    if (await dialog.confirm({ title, confirmLabel: "Go ahead", danger: true })) await act({ action: what, username }, title);
  };
  return (
    <div className="ag ag-scroll">
      <div className="ag-row ag-pad">
        <h4 className="ag-h">Users</h4><Untested />
        <span className="spread" />
        <button className="act small" disabled={!w.can} onClick={() => setNewUser({ username: "", password: "" })}><Plus size={13} strokeWidth={2} />Add user</button>
      </div>
      {newUser && (
        <EditorCard icon={<Plus size={15} strokeWidth={1.8} />} title="New user" busy={w.busy} saveLabel="Add user"
          problem={!newUser.username.trim() ? "Give a user name." : newUser.password.length < 4 ? "Use a password of at least 4 characters." : null}
          onCancel={() => setNewUser(null)} onSave={async () => { if (await act({ action: "add_user", ...newUser }, `Add the user “${newUser.username}”.`)) setNewUser(null); }}>
          <label>User name</label><input value={newUser.username} onChange={(e) => setNewUser({ ...newUser, username: e.target.value })} />
          <label>Password</label><input type="password" autoComplete="new-password" value={newUser.password} onChange={(e) => setNewUser({ ...newUser, password: e.target.value })} />
        </EditorCard>
      )}
      <dl className="ag-dl">
        {data.users.map((u) => [
          <dt key={`${u.username}t`}>{u.display_name || u.username}</dt>,
          <dd key={u.username} className="ag-row">
            <span className="dim mono small">{u.username}</span>
            <span className="spread" />
            <button className="act small" disabled={!w.can} onClick={() => void ask(u.username, "clear_preferences", `Clear the preferences of “${u.username}”`)}>Clear preferences</button>
            <button className="act small" disabled={!w.can} onClick={() => void ask(u.username, "clear_favorites", `Clear the favorites of “${u.username}”`)}>Clear favorites</button>
            {u.kind === 2 && <IconAct label="Remove" why={w.why} disabled={w.busy} danger onClick={() => ask(u.username, "remove_user", `Remove the user “${u.username}”`)}><RemoveIcon /></IconAct>}
          </dd>,
        ])}
        {!data.users.length && [<dt key="none" className="dim">None listed</dt>, <dd key="none-d" />]}
      </dl>
      <div className="ag-row ag-pad"><h4 className="ag-h">Touch screens</h4><Untested what="Untested, needs a touch screen" /></div>
      {screen && <TouchScreenEditor key={screen.id} screen={screen} data={data} busy={w.busy} onCancel={() => setScreen(null)} onSave={async (settings) => {
        const ops: Op[] = settings.map((setting) => ({ op: "set_touch_screen_ui", device: screen.id, setting }));
        if (!ops.length || await w.propose(ops, `Change the UI settings of “${screen.name}”.`)) setScreen(null);
      }} />}
      <dl className="ag-dl">
        {data.screens.map((s) => [
          <dt key={`${s.id}t`}><Ref r={s} onSelect={onSelect} /></dt>,
          <dd key={s.id} className="ag-row">
            <span className="dim small">signs in as {s.default_user || data.primary_user}</span>
            <span className="spread" />
            <IconAct label="UI settings" why={w.why} disabled={w.busy} onClick={() => setScreen(s)}><EditIcon /></IconAct>
          </dd>,
        ])}
        {!data.screens.length && [<dt key="none" className="dim">None</dt>, <dd key="none-d" />]}
      </dl>
      <p className="ag-note ag-pad dim small">Passwords are never shown here.</p>
    </div>
  );
}

function TouchScreenEditor({ screen, data, busy, onCancel, onSave }: {
  screen: IdentityData["screens"][number]; data: IdentityData; busy: boolean; onCancel: () => void; onSave: (s: TouchScreenSetting[]) => void;
}) {
  const [user, setUser] = useState(screen.default_user || data.primary_user);
  const [home, setHome] = useState<number | null>(null);
  const [mode, setMode] = useState<string | null>(null);
  const [start, setStart] = useState<number | null>(null);
  const t = (s: number) => (s === 0 ? "Never" : s < 60 ? `${s} s` : `${s / 60} min`);
  const settings: TouchScreenSetting[] = [
    ...(user !== (screen.default_user || data.primary_user) ? [{ setting: "default_user" as const, username: user }] : []),
    ...(home != null ? [{ setting: "return_home_timeout" as const, seconds: home }] : []),
    ...(mode != null ? [{ setting: "screensaver_mode" as const, mode }] : []),
    ...(start != null ? [{ setting: "screensaver_start_time" as const, seconds: start }] : []),
  ];
  return (
    <EditorCard icon={<Workflow size={15} strokeWidth={1.8} />} title={`UI settings of “${screen.name}”`} problem={!settings.length ? "Change something first." : null} busy={busy}
      saveLabel="Save" onCancel={onCancel} onSave={() => onSave(settings)}>
      <label>Signs in as</label>
      <select value={user} onChange={(e) => setUser(e.target.value)}>
        <option value={data.primary_user}>The main user</option>
        {data.users.filter((u) => u.username !== data.primary_user).map((u) => <option key={u.username} value={u.username}>{u.display_name || u.username}</option>)}
      </select>
      <label>Back to home after</label>
      <select value={home ?? ""} onChange={(e) => setHome(e.target.value === "" ? null : Number(e.target.value))}>
        <option value="">Leave as it is</option>
        {data.return_home.map((s) => <option key={s} value={s}>{t(s)}</option>)}
      </select>
      <label>Screensaver</label>
      <select value={mode ?? ""} onChange={(e) => setMode(e.target.value || null)}>
        <option value="">Leave as it is</option>
        {data.screensaver_modes.map((m) => <option key={m} value={m}>{m}</option>)}
      </select>
      <label>Screensaver after</label>
      <select value={start ?? ""} onChange={(e) => setStart(e.target.value === "" ? null : Number(e.target.value))}>
        <option value="">Leave as it is</option>
        {data.screensaver_start.map((s) => <option key={s} value={s}>{t(s)}</option>)}
      </select>
    </EditorCard>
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
