/** A camera's own settings and streams, at the top of its Properties, as Composer's Camera
 *  Properties and Camera Test tabs show them (crates/opencomposer-core/src/cameras.rs). The driver's own properties
 *  follow, under "Advanced properties". */

import { Camera, Check, Copy, ExternalLink, Eye, EyeOff, ImageOff, Lock, Pencil, RefreshCw, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type CameraChange, type CameraInfo, type CameraStream, type CameraUrl, type ItemDetail } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select, Spinner, Switch, Tabs } from "../../components/controls";
import { Failure } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { copy, cx, useLoad } from "../../lib/ui";

const CAMERA_PROXY = "camera.c4i";

/** A camera proxy, or a device that has one. */
export function isCamera(d: ItemDetail): boolean {
  const cam = (driver: string | null | undefined) => driver?.toLowerCase() === CAMERA_PROXY;
  return cam(d.driver) || d.children.some((c) => cam(c.driver));
}

type View = "settings" | "streams";

export function CameraPanel({ d, shell }: { d: ItemDetail; shell: Shell }) {
  const info = useLoad(() => api.camera(d.id), [d.id]);
  const [view, setView] = useState<View>("settings");
  // Bumped after a save, so the snapshot and stream URLs are asked for again.
  const [rev, setRev] = useState(0);
  if (info.error && !info.data) return <div className="cam"><Failure error={info.error} retry={info.reload} /></div>;
  const c = info.data;
  const saved = () => { info.reload(); setRev((r) => r + 1); };
  return (
    <div className="cam">
      <Tabs<View> className="cam-tabs" value={view} onChange={setView}
        tabs={[{ id: "settings", label: "Camera" }, { id: "streams", label: "Stream URLs" }]}>
        <span className="grow" />
        {info.loading && <Spinner />}
      </Tabs>
      {!c ? null : view === "settings"
        ? <Settings key={`${d.id}`} id={d.id} c={c} shell={shell} rev={rev} onSaved={saved} />
        : <Streams key={`${d.id}:${rev}`} id={d.id} c={c} />}
    </div>
  );
}

const yes = (b: boolean) => (b ? "Yes" : "No");
const port = (p: number | null) => (p == null ? "—" : String(p));
const ratio = (r: string) => r.replace("x", ":");

/** The form's values, as text the way the proxy takes them. `password` empty = unchanged. */
interface Draft {
  address: string;
  http_port: string;
  https_port: string;
  rtsp_port: string;
  snapshot_refresh_rate: string;
  publicly_accessible: boolean;
  use_https: boolean;
  authentication_required: boolean;
  authentication_type: string;
  username: string;
  password: string;
  aspect_ratio: string;
}

const num = (n: number | null) => (n == null ? "" : String(n));

function draftOf(c: CameraInfo): Draft {
  const s = c.settings;
  return {
    address: s.address, http_port: num(s.http_port), https_port: num(s.https_port), rtsp_port: num(s.rtsp_port),
    snapshot_refresh_rate: num(s.snapshot_refresh_rate), publicly_accessible: s.publicly_accessible, use_https: s.use_https,
    authentication_required: s.authentication_required, authentication_type: (s.authentication_type || "BASIC").toUpperCase(),
    username: s.username, password: "", aspect_ratio: s.aspect_ratio,
  };
}

const isPort = (v: string) => /^\d{1,5}$/.test(v.trim()) && +v > 0 && +v <= 65535;
const isSeconds = (v: string) => /^\d{1,5}$/.test(v.trim()) && +v >= 1 && +v <= 86400;
const isHost = (v: string) => !!v.trim() && v.trim().length <= 253 && !/[\s/?#@\\]/.test(v.trim());

/** What's wrong with each field, by name. */
function problems(d: Draft, c: CameraInfo): Partial<Record<keyof Draft, string>> {
  const p: Partial<Record<keyof Draft, string>> = {};
  if (!isHost(d.address)) p.address = "A hostname or IP address, without http:// or a path";
  if (!isPort(d.http_port)) p.http_port = "A port from 1 to 65535";
  if (!isPort(d.https_port)) p.https_port = "A port from 1 to 65535";
  if (c.capabilities.video && !isPort(d.rtsp_port)) p.rtsp_port = "A port from 1 to 65535";
  if (!isSeconds(d.snapshot_refresh_rate)) p.snapshot_refresh_rate = "Seconds, from 1 to 86400";
  if (/[\r\n]/.test(d.username) || d.username.length > 128) p.username = "One line, at most 128 characters";
  if (/[\r\n]/.test(d.password) || d.password.length > 128) p.password = "One line, at most 128 characters";
  return p;
}

const flag = (b: boolean) => (b ? "True" : "False");

/** The settings the form changes, in Composer's order. */
function changesOf(d: Draft, c: CameraInfo): CameraChange[] {
  const was = draftOf(c);
  const out: CameraChange[] = [];
  const text = (k: "address" | "http_port" | "https_port" | "rtsp_port" | "snapshot_refresh_rate" | "username" | "aspect_ratio" | "authentication_type") => {
    if (d[k].trim() !== was[k].trim()) out.push({ setting: k, value: k === "username" ? d[k] : d[k].trim() });
  };
  const bool = (k: "publicly_accessible" | "use_https" | "authentication_required") => {
    if (d[k] !== was[k]) out.push({ setting: k, value: flag(d[k]) });
  };
  if (!c.capabilities.address_readonly) text("address");
  if (!c.capabilities.http_port_readonly) text("http_port");
  text("https_port");
  if (c.capabilities.video) text("rtsp_port");
  text("snapshot_refresh_rate");
  bool("publicly_accessible");
  bool("use_https");
  bool("authentication_required");
  text("authentication_type");
  text("username");
  if (d.password) out.push({ setting: "password", value: d.password });
  text("aspect_ratio");
  return out;
}

function Settings({ id, c, shell, rev, onSaved }: { id: number; c: CameraInfo; shell: Shell; rev: number; onSaved: () => void }) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [busy, setBusy] = useState(false);
  const [showPass, setShowPass] = useState(false);
  const [filled, setFilled] = useState(false);
  const s = c.settings;
  const caps = c.capabilities;
  const ptz = [caps.pan && "pan", caps.tilt && "tilt", caps.zoom && "zoom"].filter(Boolean).join(", ");
  const editing = !!draft;
  const bad = draft ? problems(draft, c) : {};
  const changes = draft ? changesOf(draft, c) : [];
  const set = <K extends keyof Draft>(k: K, v: Draft[K]) => setDraft((d) => (d ? { ...d, [k]: v } : d));
  const why = shell.writable ? null : `${shell.director?.name ?? "This Director"} is read-only in openComposer`;

  const start = () => { setDraft(draftOf(c)); setShowPass(false); setFilled(false); };
  const cancel = () => { setDraft(null); setFilled(false); };
  // Composer's Load Defaults: the driver's published defaults, into the form, to review and save.
  const defaults = () => {
    const df = caps.defaults;
    setDraft((d) => d && {
      ...d,
      ...(df.http_port != null && !caps.http_port_readonly ? { http_port: String(df.http_port) } : {}),
      ...(df.rtsp_port != null && caps.video ? { rtsp_port: String(df.rtsp_port) } : {}),
      authentication_required: df.authentication_required,
      ...(df.authentication_type ? { authentication_type: df.authentication_type.toUpperCase() } : {}),
      ...(df.username ? { username: df.username } : {}),
      ...(df.password ? { password: df.password } : {}),
    });
    setFilled(true);
  };
  const save = async () => {
    if (!draft || !changes.length || Object.keys(bad).length) return;
    setBusy(true);
    const o = await shell.settle(api.setCamera(id, changes));
    setBusy(false);
    if (o?.status === "applied") {
      setDraft(null);
      onSaved();
    }
  };

  const field = (k: keyof Draft, input: React.ReactNode) => (
    <dd className={cx("cam-edit", bad[k] && "bad")}>{input}{bad[k] && <span className="cam-err">{bad[k]}</span>}</dd>
  );
  const text = (k: "address" | "http_port" | "https_port" | "rtsp_port" | "snapshot_refresh_rate" | "username", o: { mono?: boolean; disabled?: boolean; width?: number; label: string }) =>
    field(k, <input className={cx(o.mono && "mono")} aria-label={o.label} value={draft![k]} disabled={o.disabled || busy} style={o.width ? { width: o.width } : undefined}
      spellCheck={false} autoComplete="off" onChange={(e) => set(k, e.target.value)} />);
  const toggle = (k: "publicly_accessible" | "use_https" | "authentication_required", label: string) =>
    <dd className="cam-edit"><Switch checked={draft![k]} disabled={busy} label={label} onCheckedChange={(v) => set(k, v)} /></dd>;

  return (
    <div className="cam-settings">
      <div className="cam-fields">
        <div className="cam-bar">
          {!editing ? (
            <Tip text={why ?? "Change the camera's settings, as Composer's Camera Properties does"}>
              <span><button className="act small" disabled={!!why} onClick={start}><Pencil size={13} strokeWidth={1.8} />Edit</button></span>
            </Tip>
          ) : (
            <>
              <Tip text="Fill in the defaults the camera's driver gives; nothing is sent until you save">
                <button className="act small" disabled={busy} onClick={defaults}><RotateCcw size={13} strokeWidth={1.8} />Load defaults</button>
              </Tip>
              <span className="grow" />
              <button className="act small" disabled={busy} onClick={cancel}>Cancel</button>
              <button className="act small primary" disabled={busy || !changes.length || Object.keys(bad).length > 0} onClick={() => void save()}>
                {busy ? <Spinner /> : <Check size={13} strokeWidth={1.8} />}
                {changes.length > 1 ? `Save ${changes.length} changes` : "Save"}
              </button>
            </>
          )}
        </div>
        {filled && editing && <p className="hint flush">Filled in the driver's defaults. Check them, then save.</p>}
        <div className="cam-group">
          <div className="cam-gh">Address</div>
          <dl>
            <dt>Hostname / IP</dt>
            {editing ? text("address", { mono: true, disabled: caps.address_readonly, label: "Hostname or IP address" }) : (
              <dd className="mono">{s.address || <span className="dim">not set</span>}
                {caps.address_readonly && <Tip text="The driver sets this"><span className="cam-lock"><Lock size={11} strokeWidth={2} /></span></Tip>}</dd>
            )}
            <dt>HTTP port</dt>
            {editing ? text("http_port", { mono: true, width: 90, disabled: caps.http_port_readonly, label: "HTTP port" }) : <dd className="mono">{port(s.http_port)}</dd>}
            <dt>HTTPS port</dt>
            {editing ? text("https_port", { mono: true, width: 90, label: "HTTPS port" }) : <dd className="mono">{port(s.https_port)}</dd>}
            <dt>RTSP (H.264) port</dt>
            {editing && caps.video ? text("rtsp_port", { mono: true, width: 90, label: "RTSP port" }) : (
              <dd className={cx("mono", !caps.video && "dim")}>{port(s.rtsp_port)}{!caps.video && <span className="cam-note">no H.264 stream</span>}</dd>
            )}
            <dt>Snapshot refresh</dt>
            {editing ? (
              <dd className={cx("cam-edit", bad.snapshot_refresh_rate && "bad")}>
                <input className="mono" aria-label="Snapshot refresh rate in seconds" style={{ width: 70 }} value={draft!.snapshot_refresh_rate} disabled={busy}
                  onChange={(e) => set("snapshot_refresh_rate", e.target.value)} /><span className="dim">s</span>
                {bad.snapshot_refresh_rate && <span className="cam-err">{bad.snapshot_refresh_rate}</span>}
              </dd>
            ) : <dd>{s.snapshot_refresh_rate == null ? "—" : `${s.snapshot_refresh_rate} s`}</dd>}
            <dt>Publicly accessible</dt>
            {editing ? toggle("publicly_accessible", "Publicly accessible") : <dd>{yes(s.publicly_accessible)}</dd>}
            <dt>Use HTTPS</dt>
            {editing ? toggle("use_https", "Use HTTPS") : <dd>{yes(s.use_https)}</dd>}
          </dl>
        </div>
        <div className="cam-group">
          <div className="cam-gh">Authentication</div>
          <dl>
            <dt>Required</dt>
            {editing ? toggle("authentication_required", "Authentication required") : <dd>{yes(s.authentication_required)}</dd>}
            {(editing ? draft!.authentication_required : s.authentication_required) && <>
              <dt>Type</dt>
              {editing ? (
                <dd className="cam-edit">
                  <Select value={draft!.authentication_type} label="Authentication type" disabled={busy} onValueChange={(v) => set("authentication_type", v)}
                    options={[{ value: "BASIC", label: "Basic" }, { value: "DIGEST", label: "Digest" }]} />
                </dd>
              ) : <dd>{titleCase(s.authentication_type) || "—"}</dd>}
              <dt>Username</dt>
              {editing ? text("username", { mono: true, label: "Username" }) : <dd className="mono">{s.username || <span className="dim">none</span>}</dd>}
              <dt>Password</dt>
              {editing ? field("password", (
                <span className="cam-pass">
                  <input className="mono" type={showPass ? "text" : "password"} aria-label="New password" value={draft!.password} disabled={busy}
                    placeholder={s.has_password ? "Unchanged" : "None"} autoComplete="new-password" spellCheck={false} onChange={(e) => set("password", e.target.value)} />
                  <Tip text={showPass ? "Hide" : "Show what you type"}>
                    <button type="button" className="icon-btn" aria-label={showPass ? "Hide password" : "Show password"} onClick={() => setShowPass((v) => !v)}>
                      {showPass ? <EyeOff size={13} strokeWidth={1.8} /> : <Eye size={13} strokeWidth={1.8} />}
                    </button>
                  </Tip>
                </span>
              )) : <dd>{s.has_password ? <span className="mono">••••••••</span> : <span className="dim">none</span>}</dd>}
            </>}
          </dl>
        </div>
        <div className="cam-group">
          <div className="cam-gh">Picture</div>
          <dl>
            <dt>Aspect ratio</dt>
            {editing && s.aspect_ratios.length > 1 ? (
              <dd className="cam-edit">
                <Select value={draft!.aspect_ratio} label="Aspect ratio" disabled={busy} onValueChange={(v) => set("aspect_ratio", v)}
                  options={s.aspect_ratios.map((r) => ({ value: r, label: ratio(r) }))} />
              </dd>
            ) : (
              <dd>{ratio(s.aspect_ratio) || "—"}
                {s.aspect_ratios.length > 1 && <span className="cam-note">of {s.aspect_ratios.map(ratio).join(", ")}</span>}</dd>
            )}
            <dt>Streams</dt><dd>{caps.modes.length ? caps.modes.map(modeName).join(", ") : "—"}</dd>
            {(ptz || caps.presets > 0) && <><dt>Moves</dt><dd>{[ptz, caps.presets > 0 && `${caps.presets} presets`].filter(Boolean).join(" · ")}</dd></>}
          </dl>
        </div>
        {editing && <p className="hint flush">Saving sends each changed setting to the camera's proxy, as Composer's Set buttons do, in one approval. Undo puts them back, except a password.</p>}
      </div>
      <Snapshot key={rev} id={id} c={c} />
    </div>
  );
}

const titleCase = (s: string) => s.charAt(0).toUpperCase() + s.slice(1).toLowerCase();
const modeName = (m: string) => (m === "MJPEG" ? "MJPEG" : m === "SNAPSHOT" ? "Snapshot" : m.replace("H264", "H.264"));

/** Composer's snapshot Test, run as the tab opens: the picture the snapshot URL serves, fetched
 *  from this computer, so it also says whether the camera can be reached from here. */
function Snapshot({ id, c }: { id: number; c: CameraInfo }) {
  const [w, h] = c.settings.aspect_ratio === "4x3" ? [640, 480] : [640, 360];
  const shot = useLoad(() => api.cameraSnapshot(id, w, h), [id, w, h]);
  return (
    <figure className="cam-shot">
      <div className={cx("cam-frame", c.settings.aspect_ratio === "4x3" && "r43")}>
        {shot.data && <img src={shot.data.image} alt="Camera snapshot" />}
        {!shot.data && shot.loading && <div className="cam-empty"><Spinner /><span>Asking the camera…</span></div>}
        {!shot.data && !shot.loading && shot.error && (
          <div className="cam-empty err"><ImageOff size={22} strokeWidth={1.6} /><span>{shot.error}</span></div>
        )}
      </div>
      <figcaption>
        <Camera size={12} strokeWidth={1.8} />
        <span>{shot.data ? `Snapshot · ${Math.round(shot.data.bytes / 1024)} KB` : "Snapshot"}</span>
        <span className="grow" />
        <Tip text="Take a new snapshot">
          <button className="icon-btn" aria-label="Take a new snapshot" disabled={shot.loading} onClick={shot.reload}>
            <RefreshCw size={13} strokeWidth={1.8} className={cx(shot.loading && "spinning")} />
          </button>
        </Tip>
      </figcaption>
    </figure>
  );
}

const STREAMS: { id: CameraStream; label: string; hint: string; w: number; h: number; fps: number | null }[] = [
  { id: "snapshot", label: "Snapshot", hint: "A still JPEG, as touch screens refresh it", w: 640, h: 480, fps: null },
  { id: "mjpeg", label: "MJPEG", hint: "Motion JPEG video over HTTP", w: 320, h: 240, fps: 5 },
  { id: "video", label: "Video (H.264)", hint: "H.264 video over RTSP", w: 320, h: 240, fps: 15 },
];

/** Composer's Camera Test: each stream's URL at a size (and frame rate), from the driver. */
function Streams({ id, c }: { id: number; c: CameraInfo }) {
  const [reveal, setReveal] = useState(false);
  const has = (s: CameraStream) => (s === "video" ? c.capabilities.video : s === "mjpeg" ? c.capabilities.modes.includes("MJPEG") || !c.capabilities.modes.length : true);
  return (
    <div className="cam-streams">
      {STREAMS.map((s) => <StreamRow key={s.id} id={id} s={s} available={has(s.id)} reveal={reveal} />)}
      <div className="cam-streams-foot">
        <button className="link small" onClick={() => setReveal((r) => !r)}>
          {reveal ? <EyeOff size={12} strokeWidth={1.8} /> : <Eye size={12} strokeWidth={1.8} />}{reveal ? "Hide logins" : "Show logins in the URLs"}
        </button>
        <span className="dim small">Copy and Open always use the full URL.</span>
      </div>
    </div>
  );
}

function StreamRow({ id, s, available, reveal }: {
  id: number; s: (typeof STREAMS)[number]; available: boolean; reveal: boolean;
}) {
  const [w, setW] = useState(s.w);
  const [h, setH] = useState(s.h);
  const [fps, setFps] = useState(s.fps);
  const [url, setUrl] = useState<CameraUrl | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const get = async () => {
    setBusy(true);
    setError(null);
    try {
      setUrl(await api.cameraUrl(id, s.id, w, h, fps ?? undefined));
    } catch (e) {
      setUrl(null);
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  // Ask once with Composer's defaults as the row opens, so the URLs are just there.
  useEffect(() => { if (available) void get(); }, [id, available]);

  const num = (v: string, set: (n: number) => void) => { const n = parseInt(v, 10); if (n > 0) set(n); };
  const web = !!url && /^https?:/i.test(url.url);
  return (
    <section className={cx("cam-stream", !available && "off")}>
      <header>
        <div>
          <b>{s.label}</b>
          <span className="dim small">{available ? s.hint : "This camera's driver doesn't offer it"}</span>
        </div>
        {available && (
          <div className="cam-size">
            <input type="number" aria-label="Width" value={w} min={16} onChange={(e) => num(e.target.value, setW)} />
            <span className="dim">×</span>
            <input type="number" aria-label="Height" value={h} min={16} onChange={(e) => num(e.target.value, setH)} />
            {fps != null && <>
              <span className="dim">@</span>
              <input type="number" aria-label="Frames per second" value={fps} min={1} max={60} onChange={(e) => num(e.target.value, setFps)} />
              <span className="dim small">fps</span>
            </>}
            <button className="act small" disabled={busy} onClick={() => void get()}>{busy ? <Spinner /> : <RefreshCw size={12} strokeWidth={1.8} />}Get URL</button>
          </div>
        )}
      </header>
      {available && (error
        ? <p className="cam-url err">{error}</p>
        : (
          <div className="cam-url">
            <code title={reveal ? url?.url : url?.shown}>{url ? (reveal ? url.url : url.shown) : busy ? "Asking the driver…" : "—"}</code>
            <Tip text={copied ? "Copied" : "Copy the full URL"}>
              <button className="icon-btn" aria-label="Copy URL" disabled={!url} onClick={async () => {
                try {
                  await copy(url!.url);
                  setCopied(true);
                  setTimeout(() => setCopied(false), 1200);
                } catch {
                  toast.error("Couldn't reach the clipboard");
                }
              }}>{copied ? <Check size={13} strokeWidth={1.8} /> : <Copy size={13} strokeWidth={1.8} />}</button>
            </Tip>
            {web && (
              <Tip text="Open in your browser">
                <button className="icon-btn" aria-label="Open in browser"
                  onClick={() => api.openUrl(url!.url).catch((e) => toast.error("Couldn't open it", { description: errText(e) }))}>
                  <ExternalLink size={13} strokeWidth={1.8} />
                </button>
              </Tip>
            )}
          </div>
        ))}
    </section>
  );
}
