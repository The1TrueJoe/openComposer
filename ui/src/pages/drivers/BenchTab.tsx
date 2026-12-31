/** The test bench: one device running the project's driver. Send it a command, and watch the
 *  events it fires, its variables and its Lua output as they come. */

import { Plus, Radio, Send } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, devApi, errText, type BenchRead, type Events, type CommandDef, type DriverProject, type TestParam } from "../../api";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { useDialog } from "../../components/Dialogs";
import { useFollow, useLoad } from "../../lib/ui";

const KEEP = 500;

/** What the bench has seen since it opened: read when the device prints (its events come as
 *  printed lines) or a variable of it changes. */
function useBench(device: number | null) {
  const [seen, setSeen] = useState<Pick<BenchRead, "lua" | "events" | "variables"> & { tap: boolean }>({ lua: [], events: [], variables: [], tap: false });
  const marks = useRef<{ lua?: number; variable?: number }>({});
  const reading = useRef({ of: -1 as number | null, busy: false, again: false });
  const read = async () => {
    if (reading.current.of !== device) {
      reading.current = { of: device, busy: false, again: false };
      marks.current = {};
      setSeen({ lua: [], events: [], variables: [], tap: false });
    }
    const me = reading.current;
    if (device == null) return;
    if (me.busy) { me.again = true; return; }
    me.busy = true;
    try {
      do {
        me.again = false;
        const r = await devApi.bench(device, marks.current.lua, marks.current.variable);
        if (reading.current !== me) return;
        marks.current = { lua: r.last_lua, variable: r.last_variable };
        setSeen((s) => ({
          lua: [...s.lua, ...r.lua].slice(-KEEP),
          events: [...s.events, ...r.events].slice(-KEEP),
          variables: [...s.variables, ...r.variables].slice(-KEEP),
          tap: s.tap || r.tap_seen,
        }));
      } while (me.again);
    } catch {
      // Not connected right now; the next push or reconnect reads again.
    } finally {
      me.busy = false;
    }
  };
  useFollow(() => void read(), String(device), [
    ["pushed", (e: Events["pushed"]) => device != null && (e.lagged || e.lua.includes(device))],
    ["variables", (e: Events["variables"]) => device != null && (e.lagged || e.changes.some((c) => c.device === device))],
  ]);
  return seen;
}

export function BenchTab({ p, connected }: { p: DriverProject; connected: boolean }) {
  const devices = p.devices ?? [];
  const [device, setDevice] = useState<number | null>(devices[0]?.id ?? null);
  useEffect(() => { if (device == null && devices[0]) setDevice(devices[0].id); }, [devices, device]);
  if (!connected) return <div className="placeholder"><p>Connect to a controller to use the test bench.</p></div>;
  if (!devices.length) {
    return (
      <div className="placeholder">
        <p>No device runs this driver yet.</p>
        <p className="dim small">Install it on the controller from Build, then add a device with it in Design.</p>
      </div>
    );
  }
  return (
    <div className="dd-bench">
      <div className="filters">
        <span className="dim small">Device</span>
        <Select value={String(device ?? "")} onValueChange={(v) => setDevice(Number(v))} label="Device"
          options={devices.map((d) => ({ value: String(d.id), label: `${d.name} (#${d.id})` }))} />
      </div>
      {device != null && <Bench key={device} p={p} device={device} />}
    </div>
  );
}

function Bench({ p, device }: { p: DriverProject; device: number }) {
  const item = useLoad(() => api.item(device), [device]);
  const seen = useBench(device);
  const [tapping, setTapping] = useState(false);
  if (!item.data) return item.error ? <Failure error={item.error} retry={item.reload} /> : <Loading what="Reading the device" />;
  const d = item.data;
  const tap = async () => {
    setTapping(true);
    try {
      const r = await devApi.eventTap(device);
      if (r.status !== "sent") toast(`Event tap ${r.status}`);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setTapping(false);
    }
  };
  return (
    <div className="dd-bench-grid">
      <section className="dd-card dd-send">
        <h3>Send a command</h3>
        <CommandForm p={p} device={device} commands={d.commands ?? []} />
        <h3>Properties</h3>
        <table className="dd-props">
          <tbody>
            {d.properties.map((x) => <tr key={x.name}><th>{x.name}</th><td className="mono">{x.value}</td></tr>)}
            {!d.properties.length && <tr><td className="dim">No properties.</td></tr>}
          </tbody>
        </table>
        <p className="dim small">Change properties in Design, on the device's Properties tab.</p>
      </section>
      <section className="dd-card">
        <div className="dd-card-head">
          <h3>Events</h3>
          <span className="grow" />
          <button className="act small" disabled={tapping} onClick={tap}>{tapping ? <Spinner /> : <Radio size={13} strokeWidth={1.8} />}{seen.tap ? "Tap again" : "Show events"}</button>
        </div>
        {!seen.tap && <p className="dim small">Director doesn't report the events a driver fires. Show events runs a little Lua in the driver that prints each one; it lasts until the driver reloads.</p>}
        <ul className="dd-feed">
          {seen.events.map((e) => <li key={e.seq}><b>{e.event}</b></li>)}
          {seen.tap && !seen.events.length && <li className="dim">No events yet.</li>}
        </ul>
        <h3>Variables</h3>
        <ul className="dd-feed">
          {seen.variables.map((v) => <li key={v.seq}><b>{v.name ?? `#${v.variable}`}</b> <span className="mono">{v.value}</span></li>)}
          {!seen.variables.length && <li className="dim">No changes yet.</li>}
        </ul>
      </section>
      <section className="dd-card dd-lua">
        <h3>Lua output</h3>
        <pre className="dd-log mono">{seen.lua.length ? seen.lua.map((l) => l.text).join("\n") : "Nothing printed yet. Most drivers print only with their Debug Mode property on."}</pre>
      </section>
    </div>
  );
}

function CommandForm({ p, device, commands }: { p: DriverProject; device: number; commands: CommandDef[] }) {
  const [name, setName] = useState(commands[0]?.name ?? "");
  const cmd = commands.find((c) => c.name === name);
  const [values, setValues] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const dialog = useDialog();
  useEffect(() => {
    setValues(Object.fromEntries((cmd?.params ?? []).map((x) => [x.name, x.default ?? x.items[0] ?? ""])));
  }, [cmd]);
  const params: TestParam[] = (cmd?.params ?? []).map((x) => ({ name: x.name, value: values[x.name] ?? "", type: x.prop_type || "STRING" }));

  if (!commands.length) return <p className="dim small">This driver lists no commands.</p>;
  const send = async () => {
    setBusy(true);
    try {
      await api.sendCommand(device, name, params);
      toast.success(`Sent ${name}`);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const addToTest = async () => {
    const test = await dialog.ask({ title: "Add to a test", description: "The test this step goes in; made if it's new.", initial: "Basics", confirmLabel: "Add step" });
    if (!test) return;
    try {
      await devApi.addStep(p.path, test, { kind: "send_command", command: name, params });
      toast.success(`Added ${name} to ${test}`);
    } catch (e) {
      toast.error(errText(e));
    }
  };
  return (
    <div className="dd-form">
      <label>Command
        <Select value={name} onValueChange={setName} label="Command" options={commands.map((c) => ({ value: c.name, label: c.name }))} />
      </label>
      {(cmd?.params ?? []).map((x) => (
        <label key={x.name}>{x.name}
          {x.items.length ? (
            <Select value={values[x.name] ?? ""} onValueChange={(v) => setValues((s) => ({ ...s, [x.name]: v }))} label={x.name}
              options={x.items.map((it, i) => ({ value: it, label: x.labels?.[i] ?? it }))} />
          ) : (
            <input value={values[x.name] ?? ""} placeholder={x.prop_type} onChange={(e) => setValues((s) => ({ ...s, [x.name]: e.target.value }))} />
          )}
        </label>
      ))}
      <div className="dd-row">
        <button className="act primary" disabled={busy || !name} onClick={send}>{busy ? <Spinner /> : <Send size={14} strokeWidth={1.8} />}Send</button>
        <button className="act" disabled={!name} onClick={addToTest}><Plus size={14} strokeWidth={1.8} />Add to a test…</button>
      </div>
    </div>
  );
}
