import { CircleCheck, CircleX, Eye, EyeOff, Fingerprint, KeyRound, Plug, PlugZap, RefreshCw, Star, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type Provider, type SavedDirector, type SpeedTestConfig, type SpeedTestEndpoint } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { CopyButton, Select, Snippet, Spinner, Switch } from "../../components/controls";
import { AddDirectorForm, MODES } from "../../components/setup";
import { UpdatesCard } from "../../components/UpdateWindows";
import { ServiceStatusCard } from "../../components/ServiceStatus";
import { BugReportDialog } from "../../components/BugReport";
import { Appearance } from "./Appearance";
import { CrashAskSwitch, ShortcutsCard } from "./Shortcuts";
import { TakeoverHealthCard } from "./TakeoverHealth";
import { useProviders } from "../../lib/providers";
import type { Shell } from "../../lib/shell";
import { ago, cx, dateTime, useAsked, useLoad } from "../../lib/ui";

export function SettingsPage({ shell }: { shell: Shell }) {
  return (
    <div className="pane settings">
      <Directors shell={shell} />
      <SetupCard shell={shell} />
      <TakeoverHealthCard shell={shell} />
      <Mcp shell={shell} />
      <Agent shell={shell} />
      <Appearance />
      <ShortcutsCard />
      <UpdatesCard shell={shell} />
      <DriverUpdatesCard shell={shell} />
      <ServiceStatusCard shell={shell} />
      <SpeedTestCard shell={shell} />
      <Help />
      <Server />
    </div>
  );
}

// ---- Scheduled driver updates ----------------------------------------------------------------

const EVERY = [
  { value: "24", label: "every day" },
  { value: "168", label: "every week" },
  { value: "720", label: "every 30 days" },
];

function DriverUpdatesCard({ shell }: { shell: Shell }) {
  const saved = shell.status.config.driver_updates ?? { auto: false, every_hours: 24 };
  const [auto, askAuto] = useAsked(saved.auto);
  const [hours, askHours] = useAsked(saved.every_hours);
  const cfg = { ...saved, auto, every_hours: hours };
  const set = (a: boolean, h = hours) => {
    const save = () => api.setDriverAutoUpdate(a, h);
    const p = a !== auto ? askAuto(a, save) : askHours(h, save);
    void p.catch((e) => toast.error(errText(e)));
  };
  const every = EVERY.some((e) => e.value === String(cfg.every_hours)) ? EVERY : [...EVERY, { value: String(cfg.every_hours), label: `every ${cfg.every_hours} hours` }];
  return (
    <section className="card" id="driver-updates">
      <h3>Driver updates</h3>
      <p className="hint flush">Check the drivers of each connected Director for newer versions, in Control4's database and the Open C4 Drivers registry, and propose them in one approval. On a Director set to apply writes at once, they are applied. Backups › Driver updates checks by hand.</p>
      <div className="row" style={{ gap: 10 }}>
        <label className="inline-switch"><Switch checked={cfg.auto} onCheckedChange={(v) => set(v)} label="Check for driver updates on a schedule" />Check on a schedule</label>
        <Select value={String(cfg.every_hours)} onValueChange={(v) => set(cfg.auto, Number(v))} options={every} label="How often" disabled={!cfg.auto} />
        {cfg.last_run && <span className="dim small">Last checked {ago(cfg.last_run)}</span>}
      </div>
    </section>
  );
}

// ---- Speed test ----------------------------------------------------------------------------

const ENDPOINTS: { value: SpeedTestEndpoint; label: string }[] = [
  { value: "cloudflare", label: "Cloudflare (speed.cloudflare.com): download and upload" },
  { value: "ovh", label: "OVH (proof.ovh.net): download only" },
  { value: "custom", label: "Your own URLs" },
];

function SpeedTestCard({ shell }: { shell: Shell }) {
  const cfg: SpeedTestConfig = shell.status.config.speed_test ?? { endpoint: "cloudflare", download_url: "", upload_url: "" };
  const [choice, setChoice] = useState<SpeedTestEndpoint>(cfg.endpoint);
  const [down, setDown] = useState(cfg.download_url);
  const [up, setUp] = useState(cfg.upload_url);
  useEffect(() => { setChoice(cfg.endpoint); setDown(cfg.download_url); setUp(cfg.upload_url); }, [cfg.endpoint, cfg.download_url, cfg.upload_url]);
  const save = (endpoint: SpeedTestEndpoint) =>
    void api.setSpeedTestEndpoint({ endpoint, download_url: down, upload_url: up }).catch((e) => toast.error(errText(e)));
  const pick = (v: SpeedTestEndpoint) => {
    setChoice(v);
    // Your own URLs are saved once there is a download URL to save.
    if (v !== "custom" || down.trim()) save(v);
  };
  const dirty = choice !== cfg.endpoint || down !== cfg.download_url || up !== cfg.upload_url;
  return (
    <section className="card" id="speed-test">
      <h3>Speed test</h3>
      <p className="hint flush">Where Network › Speed test measures the internet from this computer. Each is a public endpoint that needs no account; openComposer sends it nothing but the test data.</p>
      <div className="kv">
        <span className="k">Endpoint</span>
        <Select value={choice} onValueChange={pick} options={ENDPOINTS} label="Speed test endpoint" />
        {choice === "custom" && <>
          <label className="k" htmlFor="st-down">Download URL</label>
          <input id="st-down" className="mono" value={down} onChange={(e) => setDown(e.target.value)} placeholder="https://files.example.net/100MB.bin ({bytes} for a size)" />
          <label className="k" htmlFor="st-up">Upload URL</label>
          <input id="st-up" className="mono" value={up} onChange={(e) => setUp(e.target.value)} placeholder="Optional: where to POST test data" />
          <span />
          <span><button className="act small" disabled={!dirty || !down.trim()} onClick={() => save("custom")}>Save</button></span>
        </>}
      </div>
    </section>
  );
}

// ---- Help ----------------------------------------------------------------------------------

function SetupCard({ shell }: { shell: Shell }) {
  return (
    <section className="card" id="setup">
      <h3>Setup</h3>
      <p className="hint flush">
        The first-run setup: find controllers on this network, use the certificate Composer keeps on this
        computer, connect and take a first backup, or open the demo house.
      </p>
      <div className="row" style={{ gap: 8 }}>
        <button className="act" onClick={shell.runSetup}>Run setup again</button>
      </div>
    </section>
  );
}

function Help() {
  const [bug, setBug] = useState(false);
  return (
    <section className="card" id="help">
      <h3>Help</h3>
      <p className="hint flush">Something not working? Report it on GitHub with diagnostics that have names, addresses and keys taken out.</p>
      <div className="row" style={{ gap: 8 }}>
        <button className="act primary" onClick={() => setBug(true)}>Report a bug…</button>
        <button className="act" onClick={() => void api.openLogsDir().catch((e) => toast.error(errText(e)))}>Open the log folder</button>
        <button className="act" onClick={() => void api.openUrl("https://github.com/The1TrueJoe/openComposer/issues/new?template=feature_request.yml").catch((e) => toast.error(errText(e)))}>Suggest a feature</button>
      </div>
      <div className="row" style={{ marginTop: 10 }}><CrashAskSwitch /></div>
      <BugReportDialog open={bug} onOpenChange={setBug} />
    </section>
  );
}

// ---- Server --------------------------------------------------------------------------------

function Server() {
  const exportId = () =>
    void api.exportIdentity().then((dir) => dir && toast.success(`Saved client.pem and client.key in ${dir}`)).catch((e) => toast.error(errText(e)));
  return (
    <section className="card" id="server">
      <h3>Automation server</h3>
      <p className="hint flush">openComposer also runs without a window, in a container, for agents and ticketing systems to drive. It needs this certificate. Keep the key file private.</p>
      <div className="row" style={{ gap: 8 }}>
        <button className="act" onClick={exportId}>Export certificate for the server…</button>
        <button className="act" onClick={() => void api.openUrl("https://the1truejoe.github.io/openComposer/docs/server/").catch((e) => toast.error(errText(e)))}>Setup guide</button>
      </div>
    </section>
  );
}

// ---- Directors -----------------------------------------------------------------------------

function Directors({ shell }: { shell: Shell }) {
  const { directors, active_director } = shell.status.config;
  return (
    <section className="card" id="directors">
      <h3>Directors</h3>
      <p className="hint flush">“Approve each write” lets MCP clients, the agent and this app propose changes that you approve on a diff; “read only” refuses every change.</p>
      {directors.map((d) => <DirectorRow key={d.id} d={d} active={d.id === active_director} connected={shell.status.connected.includes(d.id)} />)}
      {!directors.length && <p className="empty">No Directors yet.</p>}
      <div className="section flush">Add a Director</div>
      <AddDirectorForm onAdded={() => {}} />
    </section>
  );
}

function DirectorRow({ d, active, connected }: { d: SavedDirector; active: boolean; connected: boolean }) {
  const [name, setName] = useState(d.name);
  const [host, setHost] = useState(d.host);
  const [webAddr, setWebAddr] = useState(d.web_api_addr ?? "");
  const [busy, setBusy] = useState(false);
  const { confirm } = useDialog();
  useEffect(() => { setName(d.name); setHost(d.host); setWebAddr(d.web_api_addr ?? ""); }, [d.name, d.host, d.web_api_addr]);

  const run = async (f: () => Promise<unknown>, ok?: string) => {
    setBusy(true);
    try {
      await f();
      if (ok) toast.success(ok);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const save = (patch: Parameters<typeof api.updateDirector>[1]) =>
    run(() => api.updateDirector(d.id, patch));
  const [webApi, askWebApi] = useAsked(d.web_api);
  const [mode, askMode] = useAsked(d.mode);

  return (
    <div className={cx("dir", active && "active")}>
      <div className="dir-top">
        <Tip text={connected ? "Connected" : "Not connected"}>
          <span className={cx("conn-state", connected && "on")}>{connected ? <Plug size={14} strokeWidth={1.8} /> : <PlugZap size={14} strokeWidth={1.8} />}</span>
        </Tip>
        <input className="dir-name" value={name} aria-label="Name" onChange={(e) => setName(e.target.value)}
               onBlur={() => name.trim() && name !== d.name && save({ name: name.trim() })} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
        <input className="dir-host mono" value={host} aria-label="Host" onChange={(e) => setHost(e.target.value)}
               onBlur={async () => {
                 if (!host.trim() || host === d.host) return;
                 // A new address is probably a new controller: its certificate is re-pinned on connect.
                 if (await confirm({ title: `Change ${d.name}'s address to ${host.trim()}?`, description: "It will be disconnected, and the controller certificate pinned for the old address is forgotten.", confirmLabel: "Change" })) {
                   void save({ host: host.trim() });
                 } else setHost(d.host);
               }} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
        <Select value={mode} onValueChange={(v) => void askMode(v, () => api.updateDirector(d.id, { mode: v })).catch((e) => toast.error(errText(e)))} options={MODES} label="Access" />
        {busy && <Spinner />}
      </div>
      <div className="dir-bottom">
        {active
          ? <span className="tag accent"><Star size={10} strokeWidth={2} /> active</span>
          : <button className="act small" onClick={() => run(() => api.setActiveDirector(d.id))}>Make active</button>}
        {connected
          ? <button className="act small" onClick={() => run(() => api.disconnect(d.id))}><PlugZap size={13} strokeWidth={1.8} />Disconnect</button>
          : <button className="act small" onClick={() => run(() => api.connect(d.id), `Connected to ${d.name}`)}><Plug size={13} strokeWidth={1.8} />Connect</button>}
        <span className="dir-fp">
          <Fingerprint size={13} strokeWidth={1.8} />
          {d.fingerprint ? <><span className="mono">{d.fingerprint.slice(0, 23)}{d.fingerprint.length > 23 ? "…" : ""}</span>
            <Tip text="Forget the pinned controller certificate (after replacing or resetting the controller)">
              <button className="act small quiet" onClick={async () => {
                if (await confirm({ title: `Forget ${d.name}'s pinned certificate?`, description: "The next connection will trust whatever certificate the controller presents, and pin that one.", confirmLabel: "Forget" })) {
                  void run(() => api.forgetFingerprint(d.id), "Pinned certificate forgotten");
                }
              }}>Forget</button>
            </Tip></> : <span className="dim">pinned on first connect</span>}
        </span>
        <button className="act small danger spread" onClick={async () => {
          if (await confirm({ title: `Remove ${d.name}?`, description: "Only openComposer's settings for it are removed; nothing on the controller changes.", confirmLabel: "Remove", danger: true })) {
            void run(() => api.removeDirector(d.id));
          }
        }}><Trash2 size={13} strokeWidth={1.8} />Remove</button>
      </div>
      <div className="dir-web">
        <label className="inline-switch">
          <Switch checked={webApi} onCheckedChange={(v) => void askWebApi(v, () => api.updateDirector(d.id, { webApi: v })).catch((e) => toast.error(errText(e)))} label="Use controller web API" />
          Use controller web API (driver files)
        </label>
        {d.sysman_fingerprint && <span className="dim small mono" title={d.sysman_fingerprint}>System Manager {d.sysman_fingerprint.slice(0, 16)}…</span>}
        {webApi && (
          <>
            <input className="mono" value={webAddr} placeholder={`${d.host}:443`} aria-label="Web API address"
                   onChange={(e) => setWebAddr(e.target.value)}
                   onBlur={() => webAddr.trim() !== (d.web_api_addr ?? "") && save({ webApiAddr: webAddr.trim() })}
                   onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
            <span className="dim small">blank = host:443; a Virtual Director uses 127.0.0.1:8443 on its own PC</span>
            {d.web_api_fingerprint && <span className="dim small mono" title="Pinned web API certificate">{d.web_api_fingerprint.slice(0, 23)}…</span>}
          </>
        )}
      </div>
      <div className="dir-web">
        <SiteField label="Proxy" value={d.proxy} placeholder="socks5://host:1080" onSave={(proxy) => save({ proxy })} />
        <SiteField label="Controller address" value={d.address} placeholder="from the host" onSave={(address) => save({ address })} />
        <SiteField label="Controller MAC" value={d.mac} placeholder="looked up on this network" onSave={(mac) => save({ mac })} />
        <span className="dim small">for a controller on another network: every connection goes through the proxy</span>
      </div>
    </div>
  );
}

/** One optional site setting, saved when it loses focus; blank clears it. */
function SiteField({ label, value, placeholder, onSave }: { label: string; value?: string | null; placeholder: string; onSave: (v: string) => void }) {
  const [v, setV] = useState(value ?? "");
  useEffect(() => setV(value ?? ""), [value]);
  return (
    <input className="mono" value={v} placeholder={placeholder} aria-label={label} title={label}
           onChange={(e) => setV(e.target.value)}
           onBlur={() => v.trim() !== (value ?? "") && onSave(v.trim())}
           onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
  );
}

// ---- MCP -----------------------------------------------------------------------------------

function Mcp({ shell }: { shell: Shell }) {
  const { mcp, config, stdio_command } = shell.status;
  const [port, setPort] = useState(String(config.mcp.port));
  const [reveal, setReveal] = useState(false);
  const [busy, setBusy] = useState(false);
  const { confirm } = useDialog();
  useEffect(() => setPort(String(config.mcp.port)), [config.mcp.port]);

  const update = async (p: { port?: number; lan?: boolean; newToken?: boolean }) => {
    setBusy(true);
    try {
      await api.updateMcp(p);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const token = config.mcp.token;
  const hidden = "•".repeat(12);
  const t = (s: string) => s.replaceAll(token, hidden);
  // Claude Code signs in through the browser on first use (approved in this window); the
  // fixed-token header is for clients that can't.
  const claude = `claude mcp add --transport http openComposer ${mcp.url}`;
  const claudeToken = `claude mcp add --transport http openComposer ${mcp.url} --header "Authorization: Bearer ${token}"`;
  const codex = `[mcp_servers.openComposer]\ncommand = ${JSON.stringify(stdio_command)}\nargs = ["--mcp-stdio"]`;
  const generic = JSON.stringify({ mcpServers: { openComposer: { type: "http", url: mcp.url, headers: { Authorization: `Bearer ${token}` } } } }, null, 2);
  const portValid = /^\d+$/.test(port) && Number(port) >= 1024 && Number(port) <= 65535;

  return (
    <section className="card" id="mcp">
      <h3>MCP server</h3>
      <p className="hint flush">Claude Code, Codex and any other MCP client get the same tools as the in-app agent. Changes they propose still need your approval here.</p>
      <div className="kv">
        <span className="k">Status</span>
        <span className="row">
          {mcp.listening ? <><CircleCheck size={14} strokeWidth={1.8} className="ok" /><span className="mono">{mcp.url}</span><CopyButton text={mcp.url} label="Copy URL" /></>
            : <><CircleX size={14} strokeWidth={1.8} className="err" /><span className="err">{mcp.error ?? "Not listening"}</span></>}
          {busy && <Spinner />}
        </span>
        {mcp.listening && mcp.error && <><span className="k" /><span className="warn small">{mcp.error}{mcp.port && mcp.port !== config.mcp.port ? ` (the in-app agent uses port ${mcp.port} meanwhile)` : ""}</span></>}
        <span className="k">Network</span>
        <label className="inline-switch">
          <Switch checked={config.mcp.lan} onCheckedChange={(lan) => update({ lan })} label="Listen on the local network" />
          {config.mcp.lan ? "Reachable from other computers on this network (token required)" : "This computer only (127.0.0.1)"}
        </label>
        <span className="k">Port</span>
        <form className="row" onSubmit={(e) => { e.preventDefault(); if (portValid) void update({ port: Number(port) }); }}>
          <input className="mono narrow" value={port} onChange={(e) => setPort(e.target.value)} inputMode="numeric" aria-label="Port" />
          <button className="act small" disabled={!portValid || Number(port) === config.mcp.port}>Apply</button>
          {!portValid && <span className="err small">1024–65535</span>}
        </form>
        <span className="k">Token</span>
        <span className="row">
          <code className="token">{reveal ? token : hidden}</code>
          <Tip text={reveal ? "Hide" : "Reveal"}><button className="icon-btn" aria-label={reveal ? "Hide token" : "Reveal token"} onClick={() => setReveal(!reveal)}>
            {reveal ? <EyeOff size={14} strokeWidth={1.8} /> : <Eye size={14} strokeWidth={1.8} />}</button></Tip>
          <CopyButton text={token} />
          <button className="act small danger" onClick={async () => {
            if (await confirm({ title: "Regenerate the MCP token?", description: "Every configured client stops working until it is given the new token.", confirmLabel: "Regenerate", danger: true })) {
              void update({ newToken: true });
            }
          }}><RefreshCw size={13} strokeWidth={1.8} />Regenerate</button>
        </span>
      </div>
      <Grants rev={config} />
      <div className="section flush">Connect a client</div>
      <Snippet title="Claude Code: run in a terminal. The first use opens the browser to sign in, and you allow it here" text={claude} />
      <Snippet title="Codex: ~/.codex/config.toml (stdio bridge; this app must be running)" text={codex} />
      <details className="advanced">
        <summary>Advanced: connect with the fixed token instead of signing in</summary>
        <Snippet title="Claude Code with the token header" text={claudeToken} shown={reveal ? claudeToken : t(claudeToken)} />
        <Snippet title="Other clients (JSON)" text={generic} shown={reveal ? generic : t(generic)} />
      </details>
    </section>
  );
}

/** MCP clients signed in through the browser, each revocable. */
function Grants({ rev }: { rev: unknown }) {
  const grants = useLoad(() => api.mcpGrants(), [rev]);
  const { confirm } = useDialog();
  return (
    <>
      <div className="section flush">Signed-in clients</div>
      {grants.error && <p className="err small">{grants.error}</p>}
      {grants.data && !grants.data.length && <p className="hint flush">None yet. A client that signs in through the browser shows up here once you allow it.</p>}
      {!!grants.data?.length && (
        <div className="grants">
          {grants.data.map((g) => (
            <div key={g.id} className="grant">
              <KeyRound size={14} strokeWidth={1.8} className="dim" />
              <b>{g.client_name}</b>
              <span className="dim small" title={dateTime(g.created)}>signed in {ago(g.created)}</span>
              <span className="dim small">{g.last_used ? <span title={dateTime(g.last_used)}>last used {ago(g.last_used)}</span> : "not used yet"}</span>
              <button className="act small danger spread" onClick={async () => {
                if (await confirm({ title: `Revoke ${g.client_name}?`, description: "It is signed out at once; it has to sign in (and be allowed) again to use openComposer.", confirmLabel: "Revoke", danger: true })) {
                  try { await api.mcpRevoke(g.id); grants.reload(); } catch (e) { toast.error(errText(e)); }
                }
              }}>Revoke</button>
            </div>
          ))}
        </div>
      )}
    </>
  );
}

// ---- the agent -----------------------------------------------------------------------------

function Agent({ shell }: { shell: Shell }) {
  const a = shell.status.config.agent;
  const { providers, loading, refresh } = useProviders();
  const [claudePath, setClaudePath] = useState(a.claude_path ?? "");
  const [codexPath, setCodexPath] = useState(a.codex_path ?? "");
  const [model, setModel] = useState(a.model ?? "");
  useEffect(() => { void refresh(); }, [a.claude_path, a.codex_path, refresh]);

  const save = (p: { provider?: Provider; claudePath?: string; codexPath?: string; model?: string }) =>
    api.updateAgent(p).catch((e) => toast.error(errText(e)));
  const field = (label: string, value: string, set: (s: string) => void, current: string, key: "claudePath" | "codexPath" | "model", placeholder: string) => (
    <>
      <span className="k">{label}</span>
      <input className="mono" value={value} placeholder={placeholder} onChange={(e) => set(e.target.value)}
             onBlur={() => value.trim() !== current && save({ [key]: value.trim() })} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
    </>
  );

  return (
    <section className="card" id="agent">
      <h3>Agent</h3>
      <p className="hint flush">The Agent tab drives your own Claude Code or Codex CLI, signed in with your own subscription. It gets openComposer's tools and nothing else: no shell, no files.</p>
      <div className="kv">
        <span className="k">Default</span>
        <Select value={a.provider} onValueChange={(provider) => save({ provider })} label="Default agent"
                options={[{ value: "claude", label: "Claude Code" }, { value: "codex", label: "Codex" }]} />
        <span className="k">Installed</span>
        <span className="providers">
          {loading && !providers && <Spinner />}
          {providers?.map((p) => (
            <span key={p.provider} className="row">
              {p.installed ? <CircleCheck size={14} strokeWidth={1.8} className="ok" /> : <CircleX size={14} strokeWidth={1.8} className="dim" />}
              <b>{p.provider === "claude" ? "Claude Code" : "Codex"}</b>
              {p.installed ? <><span className="dim">{p.version}</span><span className="mono dim small">{p.path}</span></> : <span className="dim">not found</span>}
            </span>
          ))}
          <button type="button" className="act small quiet" onClick={() => void refresh()} disabled={loading}>
            {loading ? <Spinner /> : <RefreshCw size={12} strokeWidth={1.8} />}
            Refresh
          </button>
        </span>
        {field("Claude path", claudePath, setClaudePath, a.claude_path ?? "", "claudePath", "found on PATH")}
        {field("Codex path", codexPath, setCodexPath, a.codex_path ?? "", "codexPath", "found on PATH")}
        {field("Model", model, setModel, a.model ?? "", "model", "the CLI's default")}
      </div>
    </section>
  );
}
