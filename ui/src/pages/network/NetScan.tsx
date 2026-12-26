import { Radar, Square } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type NetScan as Result } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Switch } from "../../components/controls";
import { Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, plural } from "../../lib/ui";

const DEFAULT_PORTS = "22, 80, 443, 1400, 5020, 5021, 5810, 7000, 8008, 8060, 8080, 8443, 8883";

const ipKey = (ip: string) => ip.split(".").reduce((n, p) => n * 256 + Number(p), 0);

/** What is on this computer's network beyond SDDP: a gentle port probe, the neighbour table
 *  and mDNS, with likely Control4 gear and AV devices named. Discovery only, no logins. */
export function NetScan({ shell }: { shell: Shell }) {
  const [subnets, setSubnets] = useState("");
  const [ports, setPorts] = useState(DEFAULT_PORTS);
  const [mdns, setMdns] = useState(true);
  const [onlyC4, setOnlyC4] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [res, setRes] = useState<Result | null>(null);

  // Leaving the page stops a scan that is still running.
  useEffect(() => () => { void api.networkScanStop().catch(() => {}); }, []);

  const scan = async () => {
    const list = ports.split(/[\s,]+/).filter(Boolean).map(Number);
    if (list.some((p) => !Number.isInteger(p) || p < 1 || p > 65535)) {
      toast.error("Ports are whole numbers from 1 to 65535");
      return;
    }
    setScanning(true);
    try {
      setRes(await api.networkScan({ subnets: subnets.split(/[\s,]+/).filter(Boolean), ports: list, mdns }));
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setScanning(false);
    }
  };

  const hosts = useMemo(() => (res?.hosts ?? []).filter((h) => !onlyC4 || h.control4).sort((a, b) => ipKey(a.ip) - ipKey(b.ip)), [res, onlyC4]);
  const open = (id: number) => { shell.select(id); shell.go("design"); };

  return (
    <>
      <div className="filters flush">
        {scanning
          ? <button className="act" onClick={() => void api.networkScanStop()}><Square size={13} strokeWidth={1.8} />Stop</button>
          : <button className="act primary" onClick={scan}><Radar size={14} strokeWidth={1.8} />Scan</button>}
        <label className="tool-label" htmlFor="ns-subnets">Subnets</label>
        <input id="ns-subnets" className="mono ns-subnets" value={subnets} onChange={(e) => setSubnets(e.target.value)} placeholder="This computer's networks" />
        <label className="tool-label" htmlFor="ns-ports">Ports</label>
        <input id="ns-ports" className="mono ns-ports" value={ports} onChange={(e) => setPorts(e.target.value)} />
        <label className="inline-switch"><Switch checked={mdns} onCheckedChange={setMdns} label="Browse mDNS" />mDNS</label>
      </div>
      <p className="hint flush">
        Private networks only, at most a /22 each, about 150 connection attempts a second. A port counts as open when it accepts a connection, which is closed at once; nothing logs in. Leaving this tab stops the scan.
      </p>
      {!res && !scanning && <p className="empty">Not scanned yet.</p>}
      {scanning && !res && <Loading what="Scanning: this takes up to half a minute" />}
      {res && (
        <>
          <div className="filters flush">
            <span className="small">
              {plural(res.hosts.length, "host")}, {res.control4} likely Control4 · {res.subnets.join(", ")} · {(res.elapsed_ms / 1000).toFixed(1)} s{res.stopped ? " · stopped early" : ""}
            </span>
            {scanning && <Spinner />}
            <span className="grow" />
            <label className="inline-switch"><Switch checked={onlyC4} onCheckedChange={setOnlyC4} label="Control4 only" />Control4 only</label>
          </div>
          {res.notes.map((n, i) => <p key={i} className="hint flush">{n}</p>)}
          <table className="grid-table ns-table">
            <thead><tr><th>IP</th><th>MAC</th><th>Name</th><th>Vendor</th><th>Looks like</th><th>Open ports</th><th>In the project</th></tr></thead>
            <tbody>
              {hosts.map((h) => (
                <tr key={h.ip} className={cx(h.control4 && "ns-c4")}>
                  <td className="mono nowrap">{h.ip}</td>
                  <td className="mono small nowrap">{h.mac ?? <span className="dim">unknown</span>}</td>
                  <td>{h.hostname ?? h.names[0] ?? <span className="dim">none</span>}{h.names.length > 1 && <div className="dim small">{h.names.slice(1).join(", ")}</div>}</td>
                  <td>{h.vendor ?? <span className="dim">unknown</span>}</td>
                  <td>
                    {h.kind ?? <span className="dim">not sure</span>}
                    {(h.services.length > 0 || h.sddp) && (
                      <div className="dim small">{[h.sddp?.device_type, ...h.services].filter(Boolean).join(", ")}</div>
                    )}
                  </td>
                  <td className="mono small">{h.open_ports.join(", ") || <span className="dim">none</span>}</td>
                  <td>
                    {h.project.length
                      ? h.project.map((d) => (
                          <Tip key={d.id} text={d.path}><button className="link" onClick={() => open(d.id)}>{d.name}</button></Tip>
                        ))
                      : <span className="dim">{res.matched_project ? "no" : "not connected"}</span>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {!hosts.length && <p className="empty">{onlyC4 ? "No Control4 gear found." : "Nothing answered."}</p>}
        </>
      )}
    </>
  );
}
