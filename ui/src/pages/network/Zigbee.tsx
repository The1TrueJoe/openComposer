import { createColumnHelper } from "@tanstack/react-table";
import { Braces, ExternalLink, Plus, RadioTower, RefreshCw, Trash2, Unlink, Wifi, X } from "lucide-react";
import { useMemo, useState } from "react";
import {
  api, type ZigbeeAction, type ZigbeeHealth, type ZigbeeMesh, type ZigbeeNode, type ZigbeeOverview, type ZigbeeQuery,
} from "../../api";
import { DataTable } from "../../components/DataTable";
import { JsonTree } from "../../components/JsonTree";
import { Tip, useDialog } from "../../components/Dialogs";
import { Grip, MainPane, Panes, SidePane, WithDetail } from "../../components/Panes";
import { Spinner, Tabs } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";

/** Every Zigbee mesh in the project, laid out like the rest of openComposer and like Composer's
 *  Zigbee Network screen: the meshes and their nodes as a tree on the left (each controller
 *  running a Zigbee server owns one mesh), the picked mesh's nodes in the main pane with a
 *  health verdict per node, and the picked node's properties underneath. The verdict is ours
 *  (`zigbee_status::judge`), not Composer's score.
 *
 *  Changes (pairing, removing a node, unbinding a device, ZAP settings) go through approval
 *  like any other. Network keys never reach this page: the backend blanks them first. */
export function Zigbee({ shell }: { shell: Shell }) {
  const res = useLoad(() => api.zigbeeOverview(), [shell.rev, shell.director?.id]);
  // What the tree has picked: a mesh (its server id), or every mesh; and, inside, one node or
  // one device that should be on a mesh but isn't.
  const [mesh, setMesh] = useState<number | null>(null);
  const [node, setNode] = useState<string | null>(null);
  const [raw, setRaw] = useState(false);

  if (!res.data) return res.error ? <Failure error={res.error} retry={res.reload} /> : <Loading what="Asking each Zigbee server" />;
  const o = res.data;
  const m = o.meshes.find((x) => x.server === mesh) ?? null;
  const pickMesh = (id: number | null) => { setMesh(id); setNode(null); };
  const pickNode = (eui: string, server: number | null) => { setMesh(server); setNode(eui); };

  return (
    <Panes id="zigbee">
      <SidePane id="zb-tree" side="left" title="Meshes" defaultSize={270}
                actions={res.loading ? <Spinner /> : <Tip text="Read the meshes again"><button className="icon-btn" aria-label="Read the meshes again" onClick={res.reload}><RefreshCw size={13} strokeWidth={1.8} /></button></Tip>}>
        <MeshTree o={o} mesh={mesh} node={node} pickMesh={pickMesh} pickNode={pickNode} />
      </SidePane>
      <Grip />
      <MainPane id="zb-main">
        <div className="panel full">
          <div className="panel-head">
            {m ? <><span className={cx("zb-dot", m.status === 1 ? "healthy" : "critical")} /><b className="zb-head-name">{m.name}</b>{m.room && <span className="dim small">{m.room}</span>}</>
               : <b className="zb-head-name">All meshes</b>}
            <span className="grow" />
            {m && shell.writable && !raw && <PairButtons m={m} shell={shell} />}
            <Tip text={raw ? "Back to the nodes" : "The servers' own answers, network keys hidden"}>
              <button className={cx("act small", raw && "on")} aria-pressed={raw} onClick={() => setRaw(!raw)}><Braces size={13} strokeWidth={1.8} />Raw</button>
            </Tip>
          </div>
          {raw
            ? <Raw shell={shell} meshes={m ? [m] : o.meshes} />
            : <Nodes o={o} m={m} node={node} setNode={setNode} shell={shell} />}
        </div>
      </MainPane>
    </Panes>
  );
}

// ---- the tree ---------------------------------------------------------------------------------

function MeshTree({ o, mesh, node, pickMesh, pickNode }: {
  o: ZigbeeOverview; mesh: number | null; node: string | null;
  pickMesh: (id: number | null) => void; pickNode: (eui: string, server: number | null) => void;
}) {
  const s = o.summary;
  return (
    <div className="panel-body">
      <div className="zb-sum">
        <div className="zb-sum-line"><b>{s.nodes}</b> nodes on <b>{s.meshes}</b> {s.meshes === 1 ? "mesh" : "meshes"}<span className="grow" /><span className="dim">{s.online} online</span></div>
        <HealthBar healthy={s.healthy} warning={s.warning} critical={s.critical} />
        <div className="zb-sum-legend">
          <span><i className="zb-dot healthy" />{s.healthy} healthy</span>
          <span><i className="zb-dot warning" />{s.warning} warning</span>
          <span><i className="zb-dot critical" />{s.critical} critical</span>
        </div>
      </div>
      {o.warnings.map((w) => <p key={w} className="zb-warn">{w}</p>)}
      <div className="tw zb-tree" role="tree" aria-label="Zigbee meshes">
        <div role="treeitem" aria-selected={mesh == null && !node} className={cx("tw-row head", mesh == null && !node && "sel")} style={{ paddingLeft: 10 }}
             onClick={() => pickMesh(null)}>
          <span className="tw-label">All meshes</span><span className="tw-meta">{s.nodes}</span>
        </div>
        {o.meshes.map((m) => (
          <div key={m.server} role="group">
            <div role="treeitem" aria-selected={mesh === m.server && !node} className={cx("tw-row head", mesh === m.server && !node && "sel")}
                 style={{ paddingLeft: 10 }} onClick={() => pickMesh(m.server)}>
              <i className={cx("zb-dot", m.status === 1 ? "healthy" : "critical")} />
              <span className="tw-label">{m.name}</span>
              <span className="tw-meta">ch {m.channel ?? "?"} · {m.nodes.length}</span>
            </div>
            {m.nodes.map((n) => (
              <div key={n.eui} role="treeitem" aria-selected={node === n.eui} className={cx("tw-row", node === n.eui && "sel", !n.online && "zb-off")}
                   style={{ paddingLeft: 28 }} onClick={() => pickNode(n.eui, m.server)} title={n.health_reasons.join("; ") || undefined}>
                <i className={cx("zb-dot", n.health)} />
                <span className={cx("tw-label", !n.device && "dim")}>{n.device?.name ?? n.eui}</span>
                <span className="tw-meta">{short(n.product)}</span>
              </div>
            ))}
          </div>
        ))}
        {o.not_on_any_mesh.length > 0 && (
          <>
            <div className="zb-tree-h">Not on a mesh</div>
            {o.not_on_any_mesh.map((u) => (
              <div key={u.address} role="treeitem" aria-selected={node === u.address} className={cx("tw-row", node === u.address && "sel")}
                   style={{ paddingLeft: 10 }} onClick={() => pickNode(u.address, null)}>
                <i className="zb-dot missing" />
                <span className="tw-label">{u.device.name}</span>
                <span className="tw-meta">{u.device.room}</span>
              </div>
            ))}
          </>
        )}
      </div>
    </div>
  );
}

function HealthBar({ healthy, warning, critical }: Record<ZigbeeHealth, number>) {
  const total = healthy + warning + critical;
  if (!total) return <div className="zb-bar empty" />;
  return (
    <div className="zb-bar" role="img" aria-label={`${healthy} healthy, ${warning} warning, ${critical} critical`}>
      {critical > 0 && <span className="critical" style={{ flexGrow: critical }} />}
      {warning > 0 && <span className="warning" style={{ flexGrow: warning }} />}
      {healthy > 0 && <span className="healthy" style={{ flexGrow: healthy }} />}
    </div>
  );
}

// ---- the main pane ----------------------------------------------------------------------------

/** Permit-join goes to the picked mesh's own server, as Composer's "Join Zigbee Mesh Using"
 *  picks one; Close ends the window early. */
function PairButtons({ m, shell }: { m: ZigbeeMesh; shell: Shell }) {
  const join = (seconds: number) => shell.propose([{ op: "zigbee_control", iddevice: m.server, action: { zigbee: "permit_join", seconds } }],
    seconds ? `Open the ${m.name} Zigbee mesh to pair a device for ${seconds} seconds` : `Close the ${m.name} Zigbee mesh to pairing`);
  return (
    <span className="seg">
      <Tip text="Let a new device join this mesh for 60 seconds. Press the pairing buttons on the device in that time."><button className="act small" onClick={() => join(60)}><RadioTower size={13} strokeWidth={1.8} />Pair a device</button></Tip>
      <Tip text="Stop accepting new devices now"><button className="act small" onClick={() => join(0)}>Stop pairing</button></Tip>
      <Tip text="Zero the reboot and route failure counters of every node on this mesh, as Composer's Zigbee Health page does (untested)">
        <button className="act small" disabled={!shell.writable}
                onClick={() => void shell.propose([{ op: "reset_zigbee_counters", server: m.server }], `Reset the node health counters on the ${m.name} Zigbee mesh`)}>Reset counters</button>
      </Tip>
    </span>
  );
}

/** A strip of the mesh's (or every mesh's) vital numbers, then its nodes, then the picked one. */
function Nodes({ o, m, node, setNode, shell }: { o: ZigbeeOverview; m: ZigbeeMesh | null; node: string | null; setNode: (eui: string | null) => void; shell: Shell }) {
  const meshes = m ? [m] : o.meshes;
  const rows = useMemo(() => meshes.flatMap((x) => x.nodes.map((n) => ({ n, m: x }))), [meshes]);
  const sel = rows.find((r) => r.n.eui === node);
  const missing = o.not_on_any_mesh.find((u) => u.address === node);
  const columns = m ? COLUMNS.filter((c) => c.id !== "mesh") : COLUMNS;

  const detail = sel ? <NodeDetail n={sel.n} m={sel.m} shell={shell} onClose={() => setNode(null)} />
    : missing ? <MissingDetail u={missing} shell={shell} onClose={() => setNode(null)} /> : null;

  return (
    <>
      {m ? <MeshFacts m={m} /> : <AllFacts o={o} />}
      {m?.errors.map((e) => <p key={e} className="zb-warn flush-x">{e}</p>)}
      <WithDetail id="zb-nodes" detail={detail} defaultSize={250} minSize={140}>
        <DataTable data={rows} columns={columns} rowId={(r) => r.n.eui} label="Zigbee nodes"
                   sort={[{ id: "health", desc: false }]} selected={node} onSelect={(r) => setNode(r.n.eui)}
                   rowClass={(r) => !r.n.online && "zb-off"}
                   empty={<p className="empty">No devices have joined {m ? "this mesh" : "these meshes"}.</p>} />
      </WithDetail>
    </>
  );
}

function MeshFacts({ m }: { m: ZigbeeMesh }) {
  const ap = m.zaps[0];
  return (
    <div className="zb-facts-strip">
      <Fact k="Status" v={m.status_text ?? "—"} />
      <Fact k="Channel" v={m.channel ?? "—"} mono />
      <Fact k="PAN ID" v={m.pan_id ?? "—"} mono />
      <Fact k="Extended PAN" v={m.extended_pan_id ?? "—"} mono />
      <Fact k="Access point" v={ap ? `${ap.address}${m.zaps.length > 1 ? ` +${m.zaps.length - 1}` : ""}` : "—"} mono />
      <Fact k="Server" v={[m.server_state, m.zap_coordinator ? "coordinator" : null].filter(Boolean).join(" · ") || "—"} />
      <Fact k="Started" v={when(m.started)} />
      <Fact k="Version" v={m.version ?? "—"} mono />
    </div>
  );
}

function AllFacts({ o }: { o: ZigbeeOverview }) {
  const s = o.summary;
  return (
    <div className="zb-facts-strip">
      <Fact k="Meshes" v={s.meshes} big />
      <Fact k="Nodes" v={s.nodes} big />
      <Fact k="Identified" v={s.identified} big />
      <Fact k="Online" v={s.online} big />
      <Fact k="Channels" v={o.meshes.map((x) => x.channel ?? "?").join(", ") || "—"} mono />
      {o.not_on_any_mesh.length > 0 && <Fact k="Not on a mesh" v={o.not_on_any_mesh.length} big warn />}
    </div>
  );
}

function Fact({ k, v, mono, big, warn }: { k: string; v: React.ReactNode; mono?: boolean; big?: boolean; warn?: boolean }) {
  return <div className={cx("zb-fact", big && "big", warn && "warn")}><span className="k">{k}</span><span className={cx("v", mono && "mono")}>{v}</span></div>;
}

type Row = { n: ZigbeeNode; m: ZigbeeMesh };
const col = createColumnHelper<Row>();
const RANK: Record<ZigbeeHealth, number> = { critical: 0, warning: 1, healthy: 2 };

const COLUMNS = [
  col.accessor((r) => RANK[r.n.health], {
    id: "health", header: "", meta: { width: 28, align: "center" },
    cell: ({ row: { original: r } }) => <i className={cx("zb-dot", r.n.health)} aria-label={r.n.health} />,
  }),
  col.accessor((r) => r.n.device?.name ?? "~", {
    id: "device", header: "Device",
    cell: ({ row: { original: r } }) => r.n.device
      ? <span>{r.n.device.name}{r.n.device.room && <span className="dim"> · {r.n.device.room}</span>}</span>
      : <span className="dim">Not identified · {short(r.n.product)}</span>,
  }),
  col.accessor((r) => r.n.health_reasons[0] ?? "", {
    id: "why", header: "Health", meta: { width: "34%", hideBelow: 420 },
    cell: ({ row: { original: r } }) => r.n.health_reasons.length
      ? <span className={cx("zb-why", r.n.health)}>{r.n.health_reasons.join(" · ")}</span>
      : <span className="dim">OK</span>,
  }),
  col.accessor((r) => r.m.name, { id: "mesh", header: "Mesh", meta: { width: 130, hideBelow: 860 } }),
  col.accessor((r) => short(r.n.product), { id: "product", header: "Product", meta: { width: 96, hideBelow: 960, className: "mono dim" } }),
  col.accessor((r) => r.n.rssi ?? -999, {
    id: "rssi", header: "Signal", meta: { width: 92 },
    cell: ({ row: { original: r } }) => <Signal rssi={r.n.rssi} />,
  }),
  col.accessor((r) => r.n.eui, { id: "eui", header: "Address", meta: { width: 140, className: "mono dim", hideBelow: 680 } }),
];

/** RSSI as four bars plus the number: what Composer's Signal column conveys, readable at a glance. */
function Signal({ rssi }: { rssi: number | null }) {
  if (rssi == null) return <span className="dim">—</span>;
  const bars = rssi > -60 ? 4 : rssi > -70 ? 3 : rssi > -80 ? 2 : 1;
  return (
    <span className={cx("zb-signal", bars <= 1 && "weak")} title={`${rssi} dBm`}>
      <span className="bars">{[1, 2, 3, 4].map((b) => <i key={b} className={cx(b <= bars && "on")} style={{ height: 3 + b * 2 }} />)}</span>
      <span className="mono">{rssi}</span>
    </span>
  );
}

/** A product string is `c4:<family>:<sku>`; the SKU is what a person recognises. */
const short = (p: string) => p.split(":").pop() || p;
const num = (v: number | null) => (v == null ? "—" : v.toFixed(2));
const when = (epoch: number | null) => (epoch == null ? "—" : new Date(epoch * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }));

// ---- details ----------------------------------------------------------------------------------

/** Everything the mesh says about one node, in Composer's groups, with the two ways to part
 *  with it: tell it to leave the mesh, or unbind the project's device from its address
 *  (Composer's Disconnect). */
function NodeDetail({ n, m, shell, onClose }: { n: ZigbeeNode; m: ZigbeeMesh; shell: Shell; onClose: () => void }) {
  const { confirm } = useDialog();
  const d = n.device;
  const remove = async () => {
    if (await confirm({ title: "Remove this node from the mesh?", danger: true, confirmLabel: "Remove",
      description: `${d?.name ?? n.eui} will be told to leave the ${m.name} mesh. The device stays in the project; it has to be paired again to come back.` })) {
      await shell.propose([{ op: "zigbee_control", iddevice: m.server, action: { zigbee: "remove_node", address: n.eui } }], `Remove ${d?.name ?? n.eui} from the ${m.name} Zigbee mesh`);
    }
  };
  const unbind = async () => {
    if (!d || d.binding == null) return;
    if (await confirm({ title: `Disconnect ${d.name}?`, confirmLabel: "Disconnect", danger: true,
      description: `The project forgets that ${d.name} is the node at ${n.eui}. The node stays on the mesh; identify the device again to reconnect it.` })) {
      await shell.propose([{ op: "remove_network_binding", device: d.id, binding: d.binding }], `Disconnect ${d.name} from its Zigbee address`);
    }
  };
  const pct = (fail: number | null, ok: number | null) => (fail == null || ok == null || fail + ok === 0 ? "—" : `${((fail / (fail + ok)) * 100).toFixed(1)}%`);
  return (
    <div className="drv-detail zb-detail">
      <div className="drv-detail-head">
        <i className={cx("zb-dot lg", n.health)} />
        <div className="drv-detail-title">
          <b>{d?.name ?? "Not identified"}{d?.room && <span className="dim"> · {d.room}</span>}</b>
          <span className={cx("small", n.health_reasons.length ? `zb-why ${n.health}` : "dim")}>
            {n.health_reasons.length ? n.health_reasons.join(" · ") : `Healthy · ${m.name}`}
          </span>
        </div>
        <span className="grow" />
        {d && <GoTo shell={shell} id={d.id} />}
        {shell.writable && d?.binding != null && <button className="act small" onClick={() => void unbind()}><Unlink size={13} strokeWidth={1.8} />Disconnect</button>}
        {shell.writable && <button className="act small danger" onClick={() => void remove()}><Trash2 size={13} strokeWidth={1.8} />Remove from mesh</button>}
        <button className="icon-btn" aria-label="Close" onClick={onClose}><X size={14} strokeWidth={1.8} /></button>
      </div>
      <div className="zb-cols">
        <Group title="Node">
          <KV k="EUI" v={n.eui} mono />
          <KV k="Short address" v={n.short_address} mono />
          <KV k="Product" v={n.product} mono />
          <KV k="Firmware" v={n.firmware} mono />
          <KV k="Type" v={n.device_type} />
          <KV k="Last contact" v={`${when(n.last_contact)}${n.online ? "" : " (offline)"}`} />
        </Group>
        <Group title="Radio">
          <KV k="RSSI" v={n.rssi != null ? `${n.rssi} dBm` : null} mono />
          <KV k="LQI" v={n.rx_lqi} mono />
          <KV k="Signal" v={n.signal_strength != null ? `${n.signal_strength} of 4` : null} />
          <KV k="Max hops" v={n.max_hops} mono />
          <KV k="Access point" v={n.zap} mono />
          {n.battery != null && <KV k="Battery" v={`${n.battery}%`} mono />}
        </Group>
        <Group title={n.counters_since ? `Since ${n.counters_since.slice(0, 10)}` : "Counters"}>
          <KV k="Delivery failures" v={pct(n.packet_delivery_failures, n.packet_delivery_successes)} mono />
          <KV k="Route failures" v={`${num(n.route_failures_per_hour)} / h`} mono />
          <KV k="Accepted failures" v={`${num(n.accepted_failures_per_hour)} / h`} mono />
          <KV k="Reboots" v={`${num(n.reboots_per_day)} / day (${num(n.recent_reboots_per_day)} lately)`} mono />
          <KV k="Boot count" v={n.boot_count} mono />
          {(n.updating || n.update_failed) && <KV k="Firmware update" v={n.update_failed ? "failed" : `${n.update_percentage ?? 0}%`} />}
        </Group>
      </div>
    </div>
  );
}

function MissingDetail({ u, shell, onClose }: { u: ZigbeeOverview["not_on_any_mesh"][number]; shell: Shell; onClose: () => void }) {
  return (
    <div className="drv-detail zb-detail">
      <div className="drv-detail-head">
        <i className="zb-dot lg missing" />
        <div className="drv-detail-title">
          <b>{u.device.name}{u.device.room && <span className="dim"> · {u.device.room}</span>}</b>
          <span className="small dim">Identified as <span className="mono">{u.address}</span>, but no mesh reports a node with that address.</span>
        </div>
        <span className="grow" />
        <GoTo shell={shell} id={u.device.id} />
        <button className="icon-btn" aria-label="Close" onClick={onClose}><X size={14} strokeWidth={1.8} /></button>
      </div>
      <p className="hint flush">It may be powered off, out of range, or joined to a mesh this project doesn't own. Pair it again on the mesh it belongs to.</p>
    </div>
  );
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return <div className="zb-group"><div className="zb-group-h">{title}</div><div className="drv-facts">{children}</div></div>;
}

function KV({ k, v, mono }: { k: string; v: React.ReactNode; mono?: boolean }) {
  return <><span className="k">{k}</span><span className={cx(mono && "mono")}>{v ?? "—"}</span></>;
}

function GoTo({ shell, id }: { shell: Shell; id: number }) {
  return <button className="act small" onClick={() => { shell.select(id); shell.go("design"); }}><ExternalLink size={13} strokeWidth={1.8} />Go to item</button>;
}

// ---- raw --------------------------------------------------------------------------------------

const QUERIES: { id: ZigbeeQuery; label: string }[] = [
  { id: "mesh", label: "Mesh" }, { id: "nodes", label: "Nodes" }, { id: "zaps", label: "Access points" }, { id: "server", label: "Server" },
];

/** The server's own answers, keys blanked, for whatever the tables don't show; and the access
 *  point settings, which go to an access point's own device id, never to a Zigbee server. */
function Raw({ shell, meshes }: { shell: Shell; meshes: ZigbeeMesh[] }) {
  const [q, setQ] = useState<ZigbeeQuery>("mesh");
  const [server, setServer] = useState(meshes[0]?.server);
  const target = meshes.some((m) => m.server === server) ? server : meshes[0]?.server;
  const res = useLoad(() => api.zigbee(q, target), [q, target, shell.rev]);
  const [apDev, setApDev] = useState("");
  const [apCoord, setApCoord] = useState(false);
  const apId = Number(apDev);
  const apBad = !Number.isInteger(apId) || apId <= 0 || meshes.some((m) => m.server === apId);
  const zap = (action: ZigbeeAction, reason: string) => !apBad && shell.propose([{ op: "zigbee_control", iddevice: apId, action }], reason);

  return (
    <div className="panel-body zb-raw">
      <Tabs tabs={QUERIES} value={q} onChange={setQ}>
        <span className="grow" />
        {meshes.length > 1 && (
          <span className="seg">
            {meshes.map((m) => <button key={m.server} className={cx("act small", target === m.server && "on")} onClick={() => setServer(m.server)}>{m.name}</button>)}
          </span>
        )}
        {res.loading ? <Spinner /> : <button className="icon-btn" aria-label="Ask again" onClick={res.reload}><RefreshCw size={13} strokeWidth={1.8} /></button>}
      </Tabs>
      {res.error && <Failure error={res.error} retry={res.reload} />}
      {res.data != null && <div className="zb-json"><JsonTree value={res.data} /></div>}

      {shell.writable && (
        <div className="zb-ap">
          <div className="zb-group-h">Access points</div>
          <div className="row">
            {meshes.flatMap((m) => m.zaps.map((z) => ({ m, z }))).map(({ m, z }) => (
              <button key={z.eui} className="act small" onClick={() =>
                void shell.propose([{ op: "zigbee_control", iddevice: m.server, action: { zigbee: "identify_access_point", address: z.eui } }], `Identify the Zigbee access point ${z.eui}`)
              }><Wifi size={13} strokeWidth={1.8} />Identify {z.device?.name ?? z.eui}</button>
            ))}
          </div>
          <div className="row">
            <input type="number" min={1} placeholder="Access point device id" value={apDev} onChange={(e) => setApDev(e.target.value)} aria-label="Access point device id" />
            <label className="dim small zb-check"><input type="checkbox" checked={apCoord} onChange={(e) => setApCoord(e.target.checked)} />coordinator</label>
            <button className="act small" disabled={apBad} onClick={() => zap({ zigbee: "enable_zap", coordinator: apCoord }, `Enable device ${apId} as a Zigbee access point`)}>
              <Plus size={13} strokeWidth={1.8} />Enable
            </button>
            <button className="act small" disabled={apBad} onClick={() => zap({ zigbee: "disable_zap" }, `Disable the Zigbee access point on device ${apId}`)}>Disable</button>
          </div>
          <p className="hint flush">Pairing, removing, identifying and these settings are sent the way Composer is believed to send them, but haven't been checked against a live mesh yet.</p>
        </div>
      )}
    </div>
  );
}
