import { Pause, Play, Power, RotateCw, Search, Square, StepForward } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { api, type SysService } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { useSysAction } from "./act";
import { kb } from "./charts";
import type { Live } from "./live";

/** What a few services are for, so the list reads as more than daemon names. Ours, from
 *  watching what each one serves; anything not here shows its name only. */
const ABOUT: Record<string, string> = {
  director: "Runs the project",
  sysmand: "This system manager",
  broker: "The controller's web API",
  nginx: "Web server for the web API",
  mosquitto: "MQTT broker",
  dropbear: "SSH logins",
  sshd: "SSH logins",
  avahi: "Name discovery on the network",
  "avahi-daemon": "Name discovery on the network",
  sddpd: "Finds and announces devices (SDDP)",
  ntpd: "Keeps the clock right",
  crond: "Runs scheduled jobs",
  smbd: "Shares files (media, logs)",
  nmbd: "Windows network names",
  "control4-osd": "On-screen display",
  navigator: "On-screen navigator",
  zserver2: "Zigbee",
  zap: "Zigbee access point",
  zwaved: "Z-Wave",
  openvpn: "VPN",
  spotifyd: "Spotify Connect",
  shaird: "AirPlay",
  appled: "Apple bridge",
};

/** What stopping or restarting (`stop`) or pausing (`pause`) a service interrupts. Mirrors
 *  `impact` in crates/c4-sysman, which the approval card shows. */
const IMPACT: Record<string, { stop: string; pause?: string }> = {
  director: {
    stop: "The project stops: lights, scenes, keypads, remotes and touch screens don't respond, and Composer and openComposer disconnect until it's running again.",
    pause: "Director freezes: the whole control system hangs, and nothing responds until it's continued.",
  },
  mosquitto: {
    stop: "Every MQTT client drops, Zigbee included. On a 3.3 controller the Zigbee services didn't reconnect after the broker restarted, so Zigbee devices may not respond until the controller restarts.",
    pause: "The MQTT broker freezes: Zigbee and every other client stop getting messages until it's continued.",
  },
  broker: { stop: "The web API drops: apps, openComposer's driver files and backups and the MQTT login need it until it's back.", pause: "The web API freezes: apps and openComposer's driver files and backups hang until it's continued." },
  nginx: { stop: "The web API drops: apps, openComposer's driver files and backups and the MQTT login need it until it's back.", pause: "The web API freezes: apps and openComposer's driver files and backups hang until it's continued." },
  zap: { stop: "Zigbee devices stop responding until it's running again." },
  zserver2: { stop: "Zigbee devices stop responding until it's running again." },
  zwaved: { stop: "Z-Wave devices stop responding until it's running again." },
  dropbear: { stop: "Open SSH sessions drop, openComposer's terminal and file browser included." },
  sshd: { stop: "Open SSH sessions drop, openComposer's terminal and file browser included." },
  "control4-osd": { stop: "The on-screen display goes away until the service restarts." },
  navigator: { stop: "The on-screen navigator on the controller's video output goes away until it's back." },
};

type Kind = "start" | "stop" | "restart" | "pause" | "continue";

/** The confirm for anything that interrupts a service; start and continue need none. */
function confirmFor(name: string, kind: Kind) {
  const hit = IMPACT[name];
  const lead = (t?: string) => (t ? `${t} ` : "");
  switch (kind) {
    case "stop": return { title: `Stop ${name}?`, description: `${lead(hit?.stop)}It stays stopped, after a controller restart too, until you start it again.`, label: "Stop" };
    case "restart": return { title: `Restart ${name}?`, description: hit?.stop ?? "It stops for a few seconds and the controller starts it again.", label: "Restart" };
    case "pause": return { title: `Pause ${name}?`, description: `${lead(hit?.pause ?? hit?.stop)}It freezes where it is and answers nothing until you continue it. A restart is usually the better choice.`, label: "Pause" };
    default: return undefined;
  }
}

/** Every service the controller's system manager runs: whether it's on (kept running and
 *  started at boot) or off, whether its process is running now (matched to the process list by
 *  name), and buttons to start, stop, restart, pause or continue it, each approved like any change. */
export function Services({ shell, live, initial }: { shell: Shell; live: Live; initial: SysService[] | null }) {
  const [q, setQ] = useState("");
  const list = useLoad(() => api.systemServices().then((r) => r.services), [shell.director?.id]);
  const services = list.data ?? initial ?? [];
  const act = useSysAction(shell);
  const [busy, setBusy] = useState<string | null>(null);
  const procs = useMemo(() => {
    const by = new Map<string, { pid: number; rss: number }>();
    for (const p of live.now?.processes ?? []) {
      const name = p.name.trim().split(/\s+/)[0].split("/").pop() || p.name;
      const was = by.get(name);
      by.set(name, { pid: was?.pid ?? p.pid, rss: (was?.rss ?? 0) + p.rss_kb });
    }
    return by;
  }, [live.now]);
  const [issue, setIssue] = useState("");
  const issues = [...new Set(services.flatMap(s => s.symptom ? [s.symptom] : []))];
  const activeIssue = issues.includes(issue) ? issue : "";
  const needle = q.trim().toLowerCase();
  const shown = services.filter(s => (!activeIssue || s.symptom === activeIssue) && [s.name, ABOUT[s.name], s.symptom].some(t => t?.toLowerCase().includes(needle)));

  const run = async (s: SysService, kind: Kind) => {
    setBusy(`${s.name}:${kind}`);
    await act({ action: `${kind}_service` as const, service: s.name }, confirmFor(s.name, kind));
    setBusy(null);
    list.reload();
    live.refresh();
  };

  const btn = (s: SysService, kind: Kind, tip: string, icon: ReactNode, danger = false) => (
    <Tip text={tip}>
      <button className={cx("icon-btn", danger && "danger")} aria-label={`${tip.split(" (")[0]} ${s.name}`} disabled={!!busy} onClick={() => void run(s, kind)}>
        {busy === `${s.name}:${kind}` ? <Spinner /> : icon}
      </button>
    </Tip>
  );

  return (
    <div className="sys-services">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a service" aria-label="Find a service" />
        </span>
        {issues.length > 0 && <select aria-label="Troubleshoot a symptom" className="act small" value={activeIssue} onChange={e => { setIssue(e.target.value); setQ(""); }}>
          <option value="">All services</option>
          {issues.map(text => <option key={text}>{text}</option>)}
        </select>}
        {list.loading && <Spinner />}
        <span className="grow" />
        <span className="dim small">{services.filter((s) => s.enabled).length} of {services.length} on</span>
      </div>
      {list.error && <p className="warn small">{list.error}</p>}
      {activeIssue && <p className="hint">Check the running state and logs first. These services may explain the symptom. Restarting one interrupts its clients.</p>}
      <div className="sys-svc-grid">
        {shown.map((s) => {
          const p = procs.get(s.name);
          const locked = s.name === "sysmand";
          return (
            <div key={s.name} className={cx("sys-svc", s.enabled ? "on" : "off", p && "running")}>
              <div className="sys-svc-top">
                <span className={cx("sys-led", p ? "on" : s.enabled ? "idle" : "off")} />
                <b>{s.name}</b>
                <span className="grow" />
                <Tip text={locked ? "The system manager can't change itself" : s.enabled ? "Kept running, and starts when the controller starts" : "Stopped, and doesn't start at boot"}>
                  <span className={cx("sys-svc-state small", !s.enabled && "dim")}>{s.enabled ? "On" : "Off"}</span>
                </Tip>
              </div>
              <div className="sys-svc-about">{ABOUT[s.name] ?? <span className="dim">{s.state}</span>}</div>
              {activeIssue && s.restart_impact && <div className="small warn">{s.restart_impact}</div>}
              <div className="sys-svc-foot">
                {p ? <span className="sys-run"><i />Running · pid {p.pid} · {kb(p.rss)}</span> : <span className="dim small">{s.enabled ? "No process by this name" : "Stopped"}</span>}
                <span className="grow" />
                {shell.writable && !locked && (
                  <span className="sys-svc-btns">
                    {s.enabled ? (
                      <>
                        {btn(s, "restart", "Restart", <RotateCw size={13} strokeWidth={1.8} />)}
                        {btn(s, "pause", "Pause (freezes it)", <Pause size={13} strokeWidth={1.8} />)}
                        {btn(s, "continue", "Continue (after a pause)", <StepForward size={13} strokeWidth={1.8} />)}
                        {btn(s, "stop", "Stop", <Square size={12} strokeWidth={2} />, true)}
                      </>
                    ) : btn(s, "start", "Start", <Play size={13} strokeWidth={1.8} />)}
                  </span>
                )}
              </div>
            </div>
          );
        })}
      </div>
      {!shell.writable && <p className="dim small sys-note"><Power size={12} strokeWidth={1.8} />This controller is read-only in openComposer, so services can be watched but not changed.</p>}
    </div>
  );
}
