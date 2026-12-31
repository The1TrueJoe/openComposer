import { RefreshCw } from "lucide-react";
import { useMemo } from "react";
import { api, type WifiChannels as Result, type WifiNetwork } from "../../api";
import { Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, plural, useLoad } from "../../lib/ui";

// The chart's frame: 2.4 GHz from 2400 to 2486 MHz across, -100 to -20 dBm up.
const W = 760;
const H = 250;
const PAD = { l: 44, r: 12, t: 34, b: 30 };
const MHZ = [2400, 2486] as const;
const DBM = [-100, -20] as const;
const x = (mhz: number) => PAD.l + ((mhz - MHZ[0]) / (MHZ[1] - MHZ[0])) * (W - PAD.l - PAD.r);
const y = (dbm: number) => PAD.t + ((DBM[1] - Math.max(DBM[0], Math.min(DBM[1], dbm))) / (DBM[1] - DBM[0])) * (H - PAD.t - PAD.b);

const wifiMhz = (c: number) => (c === 14 ? 2484 : 2407 + 5 * c);
const zigbeeMhz = (c: number) => 2405 + 5 * (c - 11);
/** The MHz a network fills: about 22 around its channel; 40 MHz wide adds 20 above (channels 1-4),
 *  below (10-14) or, on 5-9 where the OS doesn't say which, both. */
function span(n: WifiNetwork): [number, number] {
  const c = wifiMhz(n.channel);
  if ((n.width_mhz ?? 20) < 40) return [c - 11, c + 11];
  return n.channel <= 4 ? [c - 11, c + 31] : n.channel >= 10 ? [c - 31, c + 11] : [c - 31, c + 31];
}

/** Nearby Wi-Fi as this computer hears it, by 2.4 GHz channel and strength, against the Zigbee
 *  channel of each mesh Director runs. Read-only. */
export function WifiChannels({ shell }: { shell: Shell }) {
  const res = useLoad(() => api.wifiChannels(), [shell.director?.id]);
  const r = res.data;
  if (!r) return res.error ? <Failure error={res.error} retry={res.reload} /> : <Loading what="Listening for nearby Wi-Fi: a few seconds" />;
  return <Body r={r} rescan={res.reload} loading={res.loading} />;
}

function Body({ r, rescan, loading }: { r: Result; rescan: () => void; loading: boolean }) {
  const low = useMemo(() => r.networks.filter((n) => n.band === "2.4").sort((a, b) => a.channel - b.channel || (b.signal_dbm ?? -100) - (a.signal_dbm ?? -100)), [r.networks]);
  const high = r.networks.length - low.length;
  const used = new Set(r.zigbee.map((z) => z.channel));
  const hits = new Set(r.findings.map((f) => f.wifi_channel));
  const zbOf = (c: number) => r.findings.filter((f) => f.wifi_channel === c).map((f) => f.zigbee_channel);

  return (
    <>
      <div className="filters flush">
        <button className="act" onClick={rescan} disabled={loading}>{loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}Scan again</button>
        <span className="hint flush">
          What this computer hears{r.source && <> (read with <span className="mono">{r.source}</span>)</>}, so stand near the controller. Zigbee shares the 2.4 GHz band with Wi-Fi.
        </span>
      </div>
      {r.scan_error && <p className="err">{r.scan_error}</p>}

      <div className="wf-says">
        {r.findings.map((f, i) => <p key={i} className={cx("wf-finding", f.relation === "overlaps" && "bad")}>{f.sentence}</p>)}
        {!r.findings.length && r.zigbee.length > 0 && !r.scan_error && (
          <p className="wf-finding ok">None of the Wi-Fi heard here overlaps Zigbee {r.zigbee.length === 1 ? "channel" : "channels"} {[...used].sort((a, b) => a - b).join(", ")}.</p>
        )}
        {r.clear_zigbee_channels.length > 0 && r.clear_zigbee_channels.length < 16 && (
          <p className="hint flush">Zigbee channels clear of what's heard here: {r.clear_zigbee_channels.join(", ")}.</p>
        )}
        {r.notes.map((n, i) => <p key={`n${i}`} className="hint flush">{n}</p>)}
      </div>

      <Chart networks={low} zigbee={r.zigbee} hits={hits} faint={r.faint_dbm} />

      <h3 className="h">2.4 GHz networks <span className="n">{low.length}</span></h3>
      {high > 0 && <p className="hint flush">Also heard: {plural(high, "network")} on 5 or 6 GHz, which don't share Zigbee's band.</p>}
      {low.length ? (
        <table className="grid-table wf-table">
          <thead><tr><th>Channel</th><th>Signal</th><th>Network</th><th>Width</th><th>Meets Zigbee</th></tr></thead>
          <tbody>
            {low.map((n, i) => (
              <tr key={`${n.bssid ?? i}-${n.channel}`} className={cx(hits.has(n.channel) && "wf-hit")}>
                <td className="mono">{n.channel}</td>
                <td className="mono nowrap">{n.signal_dbm != null ? `${n.signal_estimated ? "about " : ""}${n.signal_dbm} dBm` : <span className="dim">unknown</span>}{n.signal_dbm != null && n.signal_dbm < r.faint_dbm && <span className="dim small"> (too faint to matter)</span>}</td>
                <td>{n.ssid ?? <span className="dim">name hidden</span>}{n.connected && <span className="dim small"> · this computer is on it</span>}</td>
                <td className="mono">{n.width_mhz ? `${n.width_mhz} MHz` : <span className="dim">not said</span>}</td>
                <td>{zbOf(n.channel).length ? zbOf(n.channel).map((z) => `channel ${z}`).join(", ") : <span className="dim">no</span>}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : !r.scan_error && <p className="empty">No 2.4 GHz Wi-Fi heard.</p>}
    </>
  );
}

function Chart({ networks, zigbee, hits, faint }: { networks: WifiNetwork[]; zigbee: Result["zigbee"]; hits: Set<number>; faint: number }) {
  const bottom = y(DBM[0]);
  const wifiTicks = Array.from({ length: 13 }, (_, i) => i + 1).concat(networks.some((n) => n.channel === 14) ? [14] : []);
  return (
    <svg className="wf-chart" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="2.4 GHz Wi-Fi networks by channel and signal, with Zigbee channels marked">
      {[-90, -70, -50, -30].map((d) => (
        <g key={d}>
          <line className="wf-grid" x1={PAD.l} x2={W - PAD.r} y1={y(d)} y2={y(d)} />
          <text className="wf-axis" x={PAD.l - 6} y={y(d) + 3} textAnchor="end">{d}</text>
        </g>
      ))}
      <text className="wf-axis" x={PAD.l - 6} y={PAD.t - 8} textAnchor="end">dBm</text>
      <line className="wf-faint" x1={PAD.l} x2={W - PAD.r} y1={y(faint)} y2={y(faint)} />

      {/* Zigbee: every channel along the top, the ones in use as bands. */}
      {Array.from({ length: 16 }, (_, i) => i + 11).map((c) => (
        <text key={c} className={cx("wf-axis", zigbee.some((z) => z.channel === c) && "wf-zb-label")} x={x(zigbeeMhz(c))} y={PAD.t - 20} textAnchor="middle">{c}</text>
      ))}
      <text className="wf-axis" x={PAD.l - 6} y={PAD.t - 20} textAnchor="end">Zigbee</text>
      {zigbee.map((z) => (
        <g key={`${z.server}-${z.channel}`}>
          <rect className="wf-zb" x={x(zigbeeMhz(z.channel) - 1)} width={x(zigbeeMhz(z.channel) + 1) - x(zigbeeMhz(z.channel) - 1)} y={PAD.t - 12} height={bottom - PAD.t + 12}>
            <title>{`Zigbee channel ${z.channel}: ${z.name}`}</title>
          </rect>
        </g>
      ))}

      {networks.map((n, i) => {
        const [lo, hi] = span(n).map((m) => Math.max(MHZ[0], Math.min(MHZ[1], m)));
        const top = y(n.signal_dbm ?? -95);
        const d = `M${x(lo)},${bottom} L${x(lo + 2)},${top} L${x(hi - 2)},${top} L${x(hi)},${bottom}`;
        return (
          <path key={i} className={cx("wf-net", hits.has(n.channel) && "hit", (n.signal_dbm ?? 0) < faint && "faint")} d={d}>
            <title>{`${n.ssid ?? "Name hidden"}: channel ${n.channel}, ${n.signal_dbm ?? "?"} dBm`}</title>
          </path>
        );
      })}

      <line className="wf-grid" x1={PAD.l} x2={W - PAD.r} y1={bottom} y2={bottom} />
      {wifiTicks.map((c) => (
        <text key={c} className="wf-axis" x={x(wifiMhz(c))} y={bottom + 16} textAnchor="middle">{c}</text>
      ))}
      <text className="wf-axis" x={PAD.l - 6} y={bottom + 16} textAnchor="end">Wi-Fi</text>
    </svg>
  );
}
