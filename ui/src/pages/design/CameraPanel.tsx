/** A camera's own settings and streams, at the top of its Properties, as Composer's Camera
 *  Properties and Camera Test tabs show them (app/src/cameras.rs). The driver's own properties
 *  follow, under "Advanced properties". */

import { Camera, Check, Copy, ExternalLink, Eye, EyeOff, ImageOff, Lock, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type CameraInfo, type CameraStream, type CameraUrl, type ItemDetail } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Tabs } from "../../components/controls";
import { Failure } from "../../components/shell";
import { copy, cx, useLoad } from "../../lib/ui";

const CAMERA_PROXY = "camera.c4i";

/** A camera proxy, or a device that has one. */
export function isCamera(d: ItemDetail): boolean {
  const cam = (driver: string | null | undefined) => driver?.toLowerCase() === CAMERA_PROXY;
  return cam(d.driver) || d.children.some((c) => cam(c.driver));
}

type View = "settings" | "streams";

export function CameraPanel({ d }: { d: ItemDetail }) {
  const info = useLoad(() => api.camera(d.id), [d.id]);
  const [view, setView] = useState<View>("settings");
  if (info.error && !info.data) return <div className="cam"><Failure error={info.error} retry={info.reload} /></div>;
  const c = info.data;
  return (
    <div className="cam">
      <Tabs<View> className="cam-tabs" value={view} onChange={setView}
        tabs={[{ id: "settings", label: "Camera" }, { id: "streams", label: "Stream URLs" }]}>
        <span className="grow" />
        {info.loading && <Spinner />}
      </Tabs>
      {!c ? null : view === "settings" ? <Settings id={d.id} c={c} /> : <Streams id={d.id} c={c} />}
    </div>
  );
}

const yes = (b: boolean) => (b ? "Yes" : "No");
const port = (p: number | null) => (p == null ? "—" : String(p));

function Settings({ id, c }: { id: number; c: CameraInfo }) {
  const s = c.settings;
  const caps = c.capabilities;
  const ptz = [caps.pan && "pan", caps.tilt && "tilt", caps.zoom && "zoom"].filter(Boolean).join(", ");
  return (
    <div className="cam-settings">
      <div className="cam-fields">
        <div className="cam-group">
          <div className="cam-gh">Address</div>
          <dl>
            <dt>Hostname / IP</dt><dd className="mono">{s.address || <span className="dim">not set</span>}
              {caps.address_readonly && <Tip text="The driver sets this"><span className="cam-lock"><Lock size={11} strokeWidth={2} /></span></Tip>}</dd>
            <dt>HTTP port</dt><dd className="mono">{port(s.http_port)}</dd>
            <dt>HTTPS port</dt><dd className="mono">{port(s.https_port)}</dd>
            <dt>RTSP (H.264) port</dt>
            <dd className={cx("mono", !caps.video && "dim")}>{port(s.rtsp_port)}{!caps.video && <span className="cam-note">no H.264 stream</span>}</dd>
            <dt>Snapshot refresh</dt><dd>{s.snapshot_refresh_rate == null ? "—" : `${s.snapshot_refresh_rate} s`}</dd>
            <dt>Publicly accessible</dt><dd>{yes(s.publicly_accessible)}</dd>
            <dt>Use HTTPS</dt><dd>{yes(s.use_https)}</dd>
          </dl>
        </div>
        <div className="cam-group">
          <div className="cam-gh">Authentication</div>
          <dl>
            <dt>Required</dt><dd>{yes(s.authentication_required)}</dd>
            {s.authentication_required && <>
              <dt>Type</dt><dd>{titleCase(s.authentication_type) || "—"}</dd>
              <dt>Username</dt><dd className="mono">{s.username || <span className="dim">none</span>}</dd>
              <dt>Password</dt><dd>{s.has_password ? <span className="mono">••••••••</span> : <span className="dim">none</span>}</dd>
            </>}
          </dl>
        </div>
        <div className="cam-group">
          <div className="cam-gh">Picture</div>
          <dl>
            <dt>Aspect ratio</dt><dd>{s.aspect_ratio.replace("x", ":") || "—"}
              {s.aspect_ratios.length > 1 && <span className="cam-note">of {s.aspect_ratios.map((r) => r.replace("x", ":")).join(", ")}</span>}</dd>
            <dt>Streams</dt><dd>{caps.modes.length ? caps.modes.map(modeName).join(", ") : "—"}</dd>
            {(ptz || caps.presets > 0) && <><dt>Moves</dt><dd>{[ptz, caps.presets > 0 && `${caps.presets} presets`].filter(Boolean).join(" · ")}</dd></>}
          </dl>
        </div>
        <p className="hint flush">openComposer shows these settings but can't change them yet: use Composer to edit them.</p>
      </div>
      <Snapshot id={id} c={c} />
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
