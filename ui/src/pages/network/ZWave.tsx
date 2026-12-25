import { CircleMinus, CirclePlus, HardDriveDownload, RefreshCw, Share2, Trash2, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { api, errText, type ZwaveAction, type ZwaveView } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";

const STATUS: Record<string, string> = {
  secureS2: "secure (S2)", secureS0: "secure (S0)", secure: "secure", notSecure: "not secure", notReady: "not ready",
  firmwareUpdateRequired: "needs a firmware update",
};

/** The Z-Wave agent's view, as Composer's Z-Wave tools: controllers, add and remove, the S2 PIN,
 *  per-node neighbour update, and the controller's Z-Wave memory. Every change is a proposal,
 *  and all of it is untested on a controller with Z-Wave. */
export function ZWave({ shell }: { shell: Shell }) {
  const res = useLoad(() => api.zwave(), [shell.rev, shell.director?.id]);
  const [busy, setBusy] = useState(false);
  const { ask, confirm } = useDialog();
  const w = shell.writable;

  const send = async (action: ZwaveAction, reason: string) => {
    setBusy(true);
    try {
      const o = await api.zwaveControl(action, reason);
      const said = (o.answers ?? []).map((a) => a.says).filter((s): s is string => !!s);
      if (o.status === "applied") toast.success(said.at(-1) ?? "Sent to the Z-Wave agent", { description: said.slice(0, -1).join(" ") || undefined });
      else toast.message(o.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
      res.reload();
    }
  };

  if (!res.data) return res.error ? <Failure error={res.error} retry={res.reload} /> : <Loading what="Asking the Z-Wave agent" />;
  const z: ZwaveView = res.data;
  if (z.agent == null) return <p className="empty">This project has no Z-Wave agent.</p>;
  const mesh = !!z.can_change_mesh && w && !busy;
  const prompt = z.waiting_for;

  const removeFailed = async () => {
    const node = await ask({ title: "Remove a failed node", description: "The node's address, as the controller reports it (prefix:home id:node id). It must be factory reset before it can join again.", placeholder: "zw:c0ffee01:1a", confirmLabel: "Propose" });
    if (node) await send({ zwave: "remove_failed", node }, `Remove failed Z-Wave node ${node}`);
  };
  const pin = async (remainder: string) => {
    const p = await ask({ title: "S2 PIN", description: `Type the 5-digit PIN printed on the device. The rest of its key is ${remainder}.`, placeholder: "12345", confirmLabel: "Send" });
    if (p) await send({ zwave: "add_dsk", pin: p, remainder }, "Give the joining Z-Wave device its S2 PIN");
  };
  const restore = async (yes: boolean) => send({ zwave: "authorize_nvm", restore: yes }, yes ? "Restore the saved Z-Wave network" : "Don't restore the saved Z-Wave network");
  const save = async () => {
    if (await confirm({ title: "Save the Z-Wave memory?", description: "The controller saves its Z-Wave network (the mesh) on itself, as a full backup does.", confirmLabel: "Propose" })) {
      await send({ zwave: "manage_nvm", operation: "save" }, "Save the controller's Z-Wave memory");
    }
  };

  return (
    <>
      <div className="row">
        <h3 className="h">Controllers <span className="n">{z.controllers.length}</span></h3>
        <span className="tag warn">untested</span>
        <span className="spread" />
        {res.loading ? <Spinner /> : <Tip text="Ask the Z-Wave agent again"><button className="icon-btn" aria-label="Ask the Z-Wave agent again" onClick={res.reload}><RefreshCw size={13} strokeWidth={1.8} /></button></Tip>}
      </div>
      {z.error && <p className="err">{z.error}</p>}
      {z.controllers.length > 0 && (
        <table className="grid-table">
          <thead><tr><th>Controller</th><th>Status</th><th>Z-Wave</th><th>Mesh</th><th>Role</th><th>Nodes</th></tr></thead>
          <tbody>
            {z.controllers.map((c) => (
              <tr key={c.device}>
                <td><b>{c.name}</b></td>
                <td><span className={cx("tag", c.status.startsWith("secure") ? "on" : "warn")}>{STATUS[c.status] ?? c.status}</span>{c.detail && c.detail !== "noDetail" && <div className="dim small">{c.detail}</div>}</td>
                <td>{c.enabled ? "enabled" : "off"}</td>
                <td className="mono">{c.home_id ?? ""}</td>
                <td>{c.roles.join(", ")}</td>
                <td>{c.nodes}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {!z.can_change_mesh && z.why_not && <p className="hint flush">{z.why_not[0].toUpperCase() + z.why_not.slice(1)}.</p>}

      {prompt?.kind === "s2_pin" && (
        <div className="backup-warn">
          <b>The device joins with S2 security.</b> Enter the PIN printed on it within about 4 minutes.
          <div className="row"><button className="act small primary" disabled={!w || busy} onClick={() => void pin(prompt.remainder)}>Enter PIN…</button></div>
        </div>
      )}
      {prompt?.kind === "restore_network" && (
        <div className="backup-warn">
          <b>The controller found a saved Z-Wave network.</b> Restore it?
          <div className="row">
            <button className="act small primary" disabled={!w || busy} onClick={() => void restore(true)}>Restore</button>
            <button className="act small" disabled={!w || busy} onClick={() => void restore(false)}>Don't restore</button>
          </div>
        </div>
      )}

      <div className="row">
        <Tip text="Open add mode, then put the device in inclusion mode"><button className="act small" disabled={!mesh} onClick={() => void send({ zwave: "add_to_mesh", operation: "enter" }, "Add a Z-Wave device")}><CirclePlus size={13} strokeWidth={1.8} />Add device</button></Tip>
        <Tip text="Open remove mode, then put the device in exclusion mode"><button className="act small" disabled={!mesh} onClick={() => void send({ zwave: "remove_from_mesh", operation: "enter" }, "Remove a Z-Wave device")}><CircleMinus size={13} strokeWidth={1.8} />Remove device</button></Tip>
        <button className="act small quiet" disabled={!w || busy} onClick={() => void send({ zwave: "add_to_mesh", operation: "abort" }, "Cancel Z-Wave add mode")}><X size={13} strokeWidth={1.8} />Cancel add</button>
        <button className="act small quiet" disabled={!w || busy} onClick={() => void send({ zwave: "remove_from_mesh", operation: "abort" }, "Cancel Z-Wave remove mode")}><X size={13} strokeWidth={1.8} />Cancel remove</button>
        <button className="act small danger" disabled={!mesh} onClick={() => void removeFailed()}><Trash2 size={13} strokeWidth={1.8} />Remove failed node…</button>
        <span className="spread" />
        <button className="act small" disabled={!w || busy} onClick={() => void save()}><HardDriveDownload size={13} strokeWidth={1.8} />Save Z-Wave memory</button>
      </div>

      <h3 className="h">Nodes in the project <span className="n">{z.nodes.length}</span></h3>
      {z.nodes.length ? (
        <table className="grid-table">
          <thead><tr><th>Device</th><th>Node</th><th>Address</th><th>Status</th><th /></tr></thead>
          <tbody>
            {z.nodes.map((n) => (
              <tr key={`${n.device}:${n.binding}`}>
                <td><b>{n.name}</b>{n.room && <div className="dim small">{n.room}</div>}</td>
                <td className="mono">{n.label ?? ""}</td>
                <td className="mono dim">{n.node}</td>
                <td>{n.status && <span className={cx("tag", n.status === "online" ? "on" : "warn")}>{n.status}</span>}</td>
                <td className="right">
                  <Tip text="Ask the node to find its neighbours again">
                    <button className="act small" disabled={!mesh} onClick={() => void send({ zwave: "neighbor_update", node: n.node }, `Neighbour update for ${n.name}`)}><Share2 size={13} strokeWidth={1.8} />Neighbour update</button>
                  </Tip>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : <p className="empty">No device in the project is bound to a Z-Wave node. After adding a device, bind its node from an assistant (zwave_bind).</p>}

      {!!z.recent?.length && (
        <>
          <h3 className="h">What the agent said</h3>
          <ul className="plain small">
            {z.recent.filter((r) => r.says).slice(-12).map((r, i) => <li key={i}><span className="mono dim">{r.command}</span> {r.says}</li>)}
          </ul>
        </>
      )}
      <p className="hint">{z.note}</p>
    </>
  );
}
