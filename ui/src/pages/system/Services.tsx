import { Play, Power, RotateCw, Search, Square } from "lucide-react";
import { useMemo, useState } from "react";
import { api, type SysService } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Switch } from "../../components/controls";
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
  navigator: "On-screen navigator",
  zserver2: "Zigbee",
  zap: "Zigbee access point",
  zwaved: "Z-Wave",
  openvpn: "VPN",
  spotifyd: "Spotify Connect",
  shaird: "AirPlay",
  appled: "Apple bridge",
};

/** Names whose stop or restart deserves a word of warning first. */
const CAREFUL: Record<string, string> = {
  director: "The project stops: lights, scenes and remotes don't respond until it's started again.",
  broker: "The web API stops: openComposer's driver files and backups need it.",
  nginx: "The web API stops: openComposer's driver files and backups need it.",
  dropbear: "SSH logins stop until it's started again.",
  sshd: "SSH logins stop until it's started again.",
  mosquitto: "MQTT stops: apps and drivers that use it lose their connection.",
};

/** Every service the controller's system manager runs: whether it starts at boot, whether it's
 *  running now (matched to the process list by name), and buttons to start, stop, restart or
 *  change its boot setting, each approved like any change. */
export function Services({ shell, live, initial }: { shell: Shell; live: Live; initial: SysService[] | null }) {
  const [q, setQ] = useState("");
  const list = useLoad(() => api.systemServices().then((r) => r.services), [shell.director?.id]);
  const services = list.data ?? initial ?? [];
  const act = useSysAction(shell);
  const [busy, setBusy] = useState<string | null>(null);
  const procs = useMemo(() => {
    const by = new Map<string, { pid: number; rss: number }>();
    for (const p of live.now?.processes ?? []) {
      const was = by.get(p.name);
      by.set(p.name, { pid: was?.pid ?? p.pid, rss: (was?.rss ?? 0) + p.rss_kb });
    }
    return by;
  }, [live.now]);
  const needle = q.trim().toLowerCase();
  const shown = services.filter((s) => !needle || s.name.toLowerCase().includes(needle) || (ABOUT[s.name] ?? "").toLowerCase().includes(needle));

  const run = async (s: SysService, kind: "start" | "stop" | "restart" | "enable" | "disable") => {
    const careful = CAREFUL[s.name];
    const confirm = (kind === "stop" || kind === "restart" || kind === "disable") ? {
      title: `${kind === "stop" ? "Stop" : kind === "restart" ? "Restart" : "Turn off at boot:"} ${s.name}?`,
      description: careful ?? (kind === "disable" ? "It won't start the next time the controller starts." : "Whatever it does on the controller pauses until it's running again."),
      label: kind === "stop" ? "Stop" : kind === "restart" ? "Restart" : "Turn off",
    } : undefined;
    setBusy(`${s.name}:${kind}`);
    await act({ action: `${kind}_service` as const, service: s.name }, confirm);
    setBusy(null);
    list.reload();
    live.refresh();
  };

  return (
    <div className="sys-services">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a service" aria-label="Find a service" />
        </span>
        {list.loading && <Spinner />}
        <span className="grow" />
        <span className="dim small">{services.filter((s) => s.enabled).length} of {services.length} start at boot</span>
      </div>
      {list.error && <p className="warn small">{list.error}</p>}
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
                <Tip text={locked ? "The system manager can't change itself" : s.enabled ? "Starts when the controller starts" : "Doesn't start at boot"}>
                  <label className="sys-boot">
                    <span>Boot</span>
                    <Switch checked={s.enabled} disabled={!shell.writable || locked || !!busy} label={`Start ${s.name} at boot`}
                            onCheckedChange={(on) => void run(s, on ? "enable" : "disable")} />
                  </label>
                </Tip>
              </div>
              <div className="sys-svc-about">{ABOUT[s.name] ?? <span className="dim">{s.state}</span>}</div>
              <div className="sys-svc-foot">
                {p ? <span className="sys-run"><i />Running · pid {p.pid} · {kb(p.rss)}</span> : <span className="dim small">{s.enabled ? "No process by this name" : "Off"}</span>}
                <span className="grow" />
                {shell.writable && !locked && (
                  <span className="sys-svc-btns">
                    <Tip text="Start"><button className="icon-btn" aria-label={`Start ${s.name}`} disabled={!!busy} onClick={() => void run(s, "start")}>{busy === `${s.name}:start` ? <Spinner /> : <Play size={13} strokeWidth={1.8} />}</button></Tip>
                    <Tip text="Restart"><button className="icon-btn" aria-label={`Restart ${s.name}`} disabled={!!busy} onClick={() => void run(s, "restart")}>{busy === `${s.name}:restart` ? <Spinner /> : <RotateCw size={13} strokeWidth={1.8} />}</button></Tip>
                    <Tip text="Stop"><button className="icon-btn danger" aria-label={`Stop ${s.name}`} disabled={!!busy} onClick={() => void run(s, "stop")}>{busy === `${s.name}:stop` ? <Spinner /> : <Square size={12} strokeWidth={2} />}</button></Tip>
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
