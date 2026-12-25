import { createColumnHelper } from "@tanstack/react-table";
import { ArrowDown, ArrowUp, Globe, Plug, Radar, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { api, errText, type SysAbout, type SysInfo, type SysSocket } from "../../api";
import { Spinner, Tabs } from "../../components/controls";
import { DataTable } from "../../components/DataTable";
import { cx } from "../../lib/ui";
import { bytesHuman } from "./charts";

/** Ports openComposer itself knows the purpose of. Others show only their number. */
const PORTS: Record<number, string> = {
  22: "SSH",
  80: "Web",
  139: "File sharing",
  443: "Web API (HTTPS)",
  445: "File sharing",
  5020: "Director (this controller only)",
  5021: "Director",
  5810: "System manager",
  8883: "MQTT (TLS)",
};

interface Listen { port: number; proto: string; scope: string; name: string }
interface Peer { address: string; count: number; ports: number[] }

const lcol = createColumnHelper<Listen>();
const pcol = createColumnHelper<Peer>();

/** The controller's own view of its network: interfaces, names, what it listens on, who it's
 *  talking to, and a reachability test run from the controller itself. */
export function NetInfo({ info, about }: { info: SysInfo; about: SysAbout }) {
  const [view, setView] = useState<"listening" | "peers" | "hosts">("listening");
  const listening = useMemo<Listen[]>(() => {
    const seen = new Map<string, Listen>();
    for (const s of info.sockets.filter((x) => x.state === "LISTEN" || (x.proto.startsWith("udp") && x.remote_port === 0))) {
      const key = `${s.proto}:${s.local_port}`;
      const scope = s.local_address.startsWith("127.") || s.local_address === "::1" ? "this controller only" : "network";
      if (!seen.has(key) || scope === "network") seen.set(key, { port: s.local_port, proto: s.proto, scope, name: PORTS[s.local_port] ?? "" });
    }
    return [...seen.values()];
  }, [info]);
  const peers = useMemo<Peer[]>(() => {
    const by = new Map<string, Peer>();
    for (const s of info.sockets.filter((x: SysSocket) => x.state === "ESTABLISHED" && !x.remote_address.startsWith("127.") && x.remote_address !== "0.0.0.0")) {
      const p = by.get(s.remote_address) ?? { address: s.remote_address, count: 0, ports: [] };
      p.count++;
      if (!p.ports.includes(s.remote_port)) p.ports.push(s.remote_port);
      by.set(s.remote_address, p);
    }
    return [...by.values()];
  }, [info]);
  const lcols = useMemo(() => [
    lcol.accessor("port", { header: "Port", meta: { width: 80, align: "right", className: "mono" } }),
    lcol.accessor("proto", { header: "Protocol", meta: { width: 90 } }),
    lcol.accessor("name", { header: "What it is", cell: (c) => c.getValue() || <span className="dim">–</span> }),
    lcol.accessor("scope", { header: "Open to", cell: (c) => <span className={cx("sys-scope", c.getValue() === "network" ? "net" : "local")}>{c.getValue()}</span>, meta: { width: 170 } }),
  ], []);
  const pcols = useMemo(() => [
    pcol.accessor("address", { header: "Address", meta: { width: 160, className: "mono" } }),
    pcol.accessor("count", { header: "Connections", meta: { width: 110, align: "right" } }),
    pcol.accessor("ports", { header: "Their ports", cell: (c) => <span className="mono dim">{[...c.getValue()].sort((a, b) => a - b).map((p) => PORTS[p] ? `${p} (${PORTS[p]})` : String(p)).join(", ")}</span> }),
  ], []);

  return (
    <div className="sys-net">
      <div className="sys-if-grid">
        {info.interfaces.map((i) => (
          <section key={i.name} className={cx("sys-card sys-if-card", !i.running && "down")}>
            <h3><span className={cx("sys-led", i.running ? "on" : "off")} />{i.name}{i.loopback && <span className="sys-badge">loopback</span>}<span className="grow" />{i.mtu && <span className="dim small">MTU {i.mtu}</span>}</h3>
            <dl className="sys-kv">
              <div><dt>IPv4</dt><dd className="mono">{i.ipv4 ? `${i.ipv4}${i.netmask ? ` / ${i.netmask}` : ""}` : "–"}</dd></div>
              {i.ipv6.length > 0 && <div><dt>IPv6</dt><dd className="mono small">{i.ipv6.join(", ")}</dd></div>}
              {i.mac && <div><dt>MAC</dt><dd className="mono">{i.mac}</dd></div>}
            </dl>
            <div className="sys-if-io">
              <span><ArrowDown size={12} strokeWidth={2} />{bytesHuman(i.rx_bytes)}</span>
              <span><ArrowUp size={12} strokeWidth={2} />{bytesHuman(i.tx_bytes)}</span>
              {(i.rx_errors > 0 || i.tx_errors > 0) && <span className="warn">{i.rx_errors} / {i.tx_errors} errors</span>}
            </div>
          </section>
        ))}
        <section className="sys-card">
          <h3><Globe size={14} strokeWidth={1.8} />Names</h3>
          <dl className="sys-kv">
            <div><dt>Host name</dt><dd>{about.hostname || "–"}</dd></div>
            <div><dt>DNS servers</dt><dd className="mono">{about.nameservers.join(", ") || "–"}</dd></div>
          </dl>
          <NetTest />
        </section>
      </div>
      <Tabs className="detail-tabs sys-subtabs" value={view} onChange={setView} tabs={[
        { id: "listening", label: <><Plug size={12} strokeWidth={1.8} />Listening ({listening.length})</> },
        { id: "peers", label: <><Radar size={12} strokeWidth={1.8} />Talking to ({peers.length})</> },
        { id: "hosts", label: "Hosts file" },
      ]} />
      <div className="sys-net-table">
        {view === "listening" && <DataTable label="Listening ports" data={listening} columns={lcols} rowId={(r) => `${r.proto}:${r.port}`} sort={[{ id: "port", desc: false }]} scroll={false} />}
        {view === "peers" && <DataTable label="Connected hosts" data={peers} columns={pcols} rowId={(r) => r.address} sort={[{ id: "count", desc: true }]} scroll={false}
                                        empty={<p className="dim">No connections to other machines right now.</p>} />}
        {view === "hosts" && <pre className="sys-pre mono">{info.hosts.join("\n") || "Empty."}</pre>}
      </div>
    </div>
  );
}

/** Ask the controller whether it can reach a host: tests its network, not this computer's. */
function NetTest() {
  const [host, setHost] = useState("");
  const [port, setPort] = useState("");
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<{ ok: boolean; text: string } | null>(null);
  const run = async () => {
    setBusy(true);
    setAnswer(null);
    try {
      const r = await api.systemNetTest(host.trim() || null, port.trim() ? Number(port) : null);
      setAnswer({ ok: true, text: r.answer.join("\n") || "No problems found." });
    } catch (e) {
      setAnswer({ ok: false, text: errText(e) });
    }
    setBusy(false);
  };
  return (
    <form className="sys-nettest" onSubmit={(e) => { e.preventDefault(); void run(); }}>
      <div className="sys-nettest-row">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={host} onChange={(e) => setHost(e.target.value)} placeholder="Host to reach from the controller" aria-label="Host" />
        </span>
        <input className="narrow" value={port} onChange={(e) => setPort(e.target.value.replace(/\D/g, "").slice(0, 5))} placeholder="Port" aria-label="Port" />
        <button className="act small" type="submit" disabled={busy}>{busy ? <Spinner /> : <Radar size={13} strokeWidth={1.8} />}Test</button>
      </div>
      <p className="dim small">Blank tests the controller's own usual targets.</p>
      {answer && <pre className={cx("sys-pre mono", !answer.ok && "bad")}>{answer.text}</pre>}
    </form>
  );
}
