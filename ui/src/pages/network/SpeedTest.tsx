import { Gauge } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { api, errText, type SpeedRun, type SpeedThroughput } from "../../api";
import { Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, dateTime, useLoad } from "../../lib/ui";

type Which = "controller" | "internet";

const ms = (v: number) => `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`;
const rate = (t: SpeedThroughput | null) => (t ? `${t.mbps < 10 ? t.mbps.toFixed(1) : Math.round(t.mbps)} Mbit/s` : null);

/** How well this computer reaches the controller, and the internet from here. Each result is
 *  kept in a short history for the site. */
export function SpeedTest({ shell }: { shell: Shell }) {
  const res = useLoad(() => api.speedTestHistory(), [shell.director?.id, shell.status.config.speed_test?.endpoint, shell.status.config.speed_test?.download_url]);
  const [running, setRunning] = useState<Which | null>(null);
  const [fresh, setFresh] = useState<SpeedRun[] | null>(null);

  if (!res.data) return res.error ? <Failure error={res.error} retry={res.reload} /> : <Loading what="Reading earlier results" />;
  const history = fresh ?? res.data.history;
  const last = (kind: Which) => history.find((r) => r.kind === kind) ?? null;

  const run = async (target: Which) => {
    setRunning(target);
    try {
      setFresh((await api.speedTest(target)).history);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setRunning(null);
    }
  };

  const controller = shell.director?.name ?? "the controller";
  return (
    <>
      <h3 className="h">This computer to {controller}</h3>
      <p className="hint flush">
        Latency is timed connections to Director's port. Throughput reads and sends data over openComposer's own SSH login with two read-only commands, so nothing is installed or written on the controller. An older controller's processor can be the limit, so read throughput as a floor.
      </p>
      <div className="filters flush">
        <button className="act primary" onClick={() => void run("controller")} disabled={!!running || !shell.director}>
          {running === "controller" ? <Spinner /> : <Gauge size={14} strokeWidth={1.8} />}Test the controller
        </button>
        {running === "controller" && <span className="hint flush">This takes up to half a minute.</span>}
        {!shell.director && <span className="hint flush">Add a Director first.</span>}
      </div>
      <Result run={last("controller")} />

      <h3 className="h">The internet from this computer</h3>
      <p className="hint flush">
        {res.data.endpoint
          ? <>Downloads and uploads against <b>{res.data.endpoint}</b>, a public endpoint with no account. Choose another in <button className="link" onClick={() => shell.go("settings", "speed-test")}>Settings › Speed test</button>.</>
          : <>{res.data.endpoint_error} <button className="link" onClick={() => shell.go("settings", "speed-test")}>Open Settings</button></>}
      </p>
      <div className="filters flush">
        <button className="act primary" onClick={() => void run("internet")} disabled={!!running || !res.data.endpoint}>
          {running === "internet" ? <Spinner /> : <Gauge size={14} strokeWidth={1.8} />}Test the internet
        </button>
        {running === "internet" && <span className="hint flush">This takes about half a minute.</span>}
      </div>
      <Result run={last("internet")} />

      <h3 className="h">Earlier results <span className="n">{history.length}</span></h3>
      {history.length ? (
        <table className="grid-table st-table">
          <thead><tr><th>When</th><th>Test</th><th>Against</th><th>Latency</th><th>Download</th><th>Upload</th><th>Over</th></tr></thead>
          <tbody>
            {history.map((r, i) => (
              <tr key={`${r.at}-${r.kind}-${i}`}>
                <td className="nowrap">{dateTime(r.at)}</td>
                <td>{r.kind === "controller" ? "Controller" : "Internet"}</td>
                <td>{r.against}</td>
                <td className="mono nowrap">{r.latency ? ms(r.latency.median_ms) : <span className="dim">none</span>}</td>
                <td className="mono nowrap">{rate(r.download) ?? <span className="dim">not measured</span>}</td>
                <td className="mono nowrap">{rate(r.upload) ?? <span className="dim">not measured</span>}</td>
                <td className="small dim">{r.over}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : <p className="empty">No tests on this site yet.</p>}
    </>
  );
}

function Result({ run }: { run: SpeedRun | null }) {
  if (!run) return <p className="empty">Not tested yet.</p>;
  const l = run.latency;
  return (
    <div className="st-result">
      <div className="st-facts">
        <Fact k="Latency" v={l ? ms(l.median_ms) : "no answer"} sub={l ? `${ms(l.min_ms)} to ${ms(l.max_ms)}, jitter ${ms(l.jitter_ms)}, ${l.answered} of ${l.sent} answered` : null} warn={!l || l.answered < l.sent} />
        <Fact k="Download" v={rate(run.download) ?? "not measured"} sub={run.download ? `${(run.download.bytes / 1e6).toFixed(1)} MB in ${run.download.seconds} s` : null} />
        <Fact k="Upload" v={rate(run.upload) ?? "not measured"} sub={run.upload ? `${(run.upload.bytes / 1e6).toFixed(1)} MB in ${run.upload.seconds} s` : null} />
      </div>
      <p className="hint flush">{run.against} · {run.over} · {dateTime(run.at)}</p>
      {run.notes.map((n, i) => <p key={i} className="hint flush">{n}</p>)}
    </div>
  );
}

function Fact({ k, v, sub, warn }: { k: string; v: string; sub: string | null; warn?: boolean }) {
  return (
    <div className={cx("st-fact", warn && "warn")}>
      <span className="k">{k}</span>
      <span className="v">{v}</span>
      {sub && <span className="dim small">{sub}</span>}
    </div>
  );
}
