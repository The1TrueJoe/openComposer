/** Cameras: every camera in the project with a live picture. Picking one shows it larger with
 *  its driver, address and stream URLs, a check that says whether a camera that shows nothing
 *  has a bad driver, address or login, and a place to type the camera's login. It only looks:
 *  nothing here changes a camera, its proxy or its driver (crates/opencomposer-core/src/camera_live.rs). */

import { AlertTriangle, Check, CircleSlash, ExternalLink, Eye, EyeOff, ImageOff, KeyRound, RefreshCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, localUrl, type CameraCheck, type CameraEntry, type CameraInfo, type CameraLive, type CameraLoginSource, type CameraStream } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Tabs } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { canPlay, h265Hint, mimeOf, playLive, type PlayerState } from "../../lib/livePlayer";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
// With the page, not the first load: nothing else uses it.
import "../../styles/cameras.css";

type Camera = CameraEntry & CameraInfo;
const working = (c: CameraEntry): c is Camera => !("error" in c && c.error);

export function CamerasPage({ shell }: { shell: Shell }) {
  const list = useLoad(() => api.cameras(), [shell.rev, shell.director?.id]);
  const [picked, setPicked] = useState<number | null>(null);
  // Bumped when a login changes, so every picture asks again with it.
  const [rev, setRev] = useState(0);
  if (!list.data) {
    return <div className="page">{list.error ? <Failure error={list.error} retry={list.reload} /> : <Loading what="Asking each camera's proxy" />}</div>;
  }
  const cams = list.data.cameras;
  const sel = cams.find((c) => c.device === picked) ?? null;
  return (
    <div className="page">
      <div className="cams-bar">
        <span><b>{cams.length}</b> {cams.length === 1 ? "camera" : "cameras"}</span>
        <span className="dim small">Pictures come from this computer, so they also show what it can reach. Nothing here changes a camera.</span>
        <span className="grow" />
        <button className="act small" onClick={() => { list.reload(); setRev((r) => r + 1); }}>
          {list.loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}Refresh
        </button>
      </div>
      {!cams.length ? (
        <div className="cams-none">
          <p>This project has no cameras.</p>
          <p className="dim">A camera is a device with a camera proxy (camera.c4i). Add one in Design and it shows up here.</p>
        </div>
      ) : (
        <div className={cx("cams", sel && "open")}>
          <ul className="cams-grid">
            {cams.map((c) => (
              <li key={c.device}>
                <Tile c={c} on={sel?.device === c.device} rev={rev} paused={!!sel && sel.device === c.device}
                  onPick={() => setPicked(picked === c.device ? null : c.device)} />
              </li>
            ))}
          </ul>
          {sel && (
            <Detail key={sel.device} c={sel} rev={rev} shell={shell} onClose={() => setPicked(null)}
              onLogin={() => { list.reload(); setRev((r) => r + 1); }} />
          )}
        </div>
      )}
    </div>
  );
}

const wide = (c: CameraEntry) => !working(c) || c.settings.aspect_ratio !== "4x3";
const where = (c: CameraEntry) => [c.room, c.name].filter(Boolean).join(" › ");

function Tile({ c, on, rev, paused, onPick }: { c: CameraEntry; on: boolean; rev: number; paused: boolean; onPick: () => void }) {
  const every = working(c) ? Math.min(10, Math.max(2, c.settings.snapshot_refresh_rate ?? 5)) : 5;
  return (
    <button className={cx("cams-tile", on && "on")} aria-pressed={on} onClick={onPick}>
      <div className={cx("cams-pic", !wide(c) && "r43")}>
        {!working(c) ? <Empty error={c.error} />
          : !c.settings.address ? <Empty error="No address in the camera's settings" />
          : paused ? <Empty text="Shown on the right" />
          : <Snapshot id={c.device} w={640} h={wide(c) ? 360 : 480} every={every} rev={rev} />}
      </div>
      <div className="cams-meta">
        <b>{c.name}</b>
        <span className="dim small">{c.room ?? "No room"}</span>
        <span className="mono dim small cams-ellipsis">{working(c) ? c.settings.address || "no address" : "proxy didn't answer"}</span>
      </div>
    </button>
  );
}

function Empty({ error, text, busy }: { error?: string; text?: string; busy?: boolean }) {
  return (
    <div className={cx("cam-empty", error && "err")}>
      {busy ? <Spinner /> : error ? <ImageOff size={20} strokeWidth={1.6} /> : null}
      <span>{error ?? text}</span>
    </div>
  );
}

/** Ask for a live view and give it back when the component goes. */
function useLive(id: number, stream: CameraStream, w: number, h: number, fps: number | undefined, rev: number) {
  const [state, setState] = useState<{ live?: CameraLive; url?: string; error?: string }>({});
  useEffect(() => {
    let token: string | null = null;
    let gone = false;
    setState({});
    api.cameraLive(id, stream, w, h, fps).then(
      (l) => {
        if (gone) return void api.cameraLiveStop(l.token).catch(() => {});
        token = l.token;
        setState({ live: l, url: localUrl(l.path, l.port) });
      },
      (e) => { if (!gone) setState({ error: errText(e) }); },
    );
    return () => {
      gone = true;
      if (token) void api.cameraLiveStop(token).catch(() => {});
    };
  }, [id, stream, w, h, fps, rev]);
  return state;
}

/** What openComposer said when a picture didn't load: its answer is one sentence. */
async function whyNot(url: string): Promise<string> {
  if (url.startsWith("data:")) return "The picture didn't load.";
  const stop = new AbortController();
  try {
    const r = await fetch(url, { signal: stop.signal });
    if (r.ok) {
      stop.abort();
      return "The camera stopped sending pictures.";
    }
    return (await r.text()).trim() || `openComposer answered ${r.status}.`;
  } catch {
    return "openComposer's local server didn't answer. Restart openComposer and try again.";
  }
}

/** A still picture, asked for again `every` seconds after the last one arrived. */
function Snapshot({ id, w, h, every, rev, onInfo }: { id: number; w: number; h: number; every: number; rev: number; onInfo?: (l: CameraLive) => void }) {
  const live = useLive(id, "snapshot", w, h, undefined, rev);
  const [n, setN] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => { if (live.live) onInfo?.(live.live); }, [live.live]);
  useEffect(() => () => clearTimeout(timer.current), []);
  if (live.error) return <Empty error={live.error} />;
  if (!live.url) return <Empty busy text="Asking the driver" />;
  const src = live.url.startsWith("data:") ? live.url : `${live.url}?n=${n}`;
  return (
    <>
      {!error && <img src={src} alt="" style={loaded ? undefined : { visibility: "hidden" }}
        onLoad={() => { setLoaded(true); timer.current = setTimeout(() => setN((x) => x + 1), every * 1000); }}
        onError={async () => {
          setError(await whyNot(src));
          // Try again later: a camera that was booting comes back by itself.
          timer.current = setTimeout(() => { setError(null); setN((x) => x + 1); }, 15_000);
        }} />}
      {error ? <Empty error={error} /> : !loaded && <Empty busy text="Asking the camera" />}
    </>
  );
}

function Mjpeg({ id, w, h, fps, rev, onInfo }: { id: number; w: number; h: number; fps: number; rev: number; onInfo: (l: CameraLive) => void }) {
  const live = useLive(id, "mjpeg", w, h, fps, rev);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => { if (live.live) onInfo(live.live); }, [live.live]);
  if (live.error) return <Empty error={live.error} />;
  if (!live.url) return <Empty busy text="Asking the driver" />;
  return (
    <>
      {!error && <img src={live.url} alt="" style={loaded ? undefined : { visibility: "hidden" }} onLoad={() => setLoaded(true)}
        onError={async () => setError(await whyNot(live.url!))} />}
      {error ? <Empty error={error} /> : !loaded && <Empty busy text="Asking the camera" />}
    </>
  );
}

function Video({ id, w, h, fps, rev, onInfo, onState }: {
  id: number; w: number; h: number; fps: number; rev: number; onInfo: (l: CameraLive) => void; onState: (s: PlayerState) => void;
}) {
  const live = useLive(id, "video", w, h, fps, rev);
  const ref = useRef<HTMLVideoElement>(null);
  const [state, setState] = useState<PlayerState>({ kind: "connecting" });
  useEffect(() => { if (live.live) onInfo(live.live); }, [live.live]);
  useEffect(() => {
    if (!live.url || !ref.current) return;
    const ws = live.url.replace(/^http/, "ws");
    return playLive(ref.current, ws, (s) => { setState(s); onState(s); });
  }, [live.url]);
  if (live.error) return <Empty error={live.error} />;
  return (
    <>
      <video ref={ref} muted playsInline autoPlay style={state.kind === "playing" ? undefined : { visibility: "hidden" }} />
      {state.kind === "connecting" && <Empty busy text="Connecting to the camera's RTSP stream" />}
      {state.kind === "error" && <Empty error={state.error} />}
      {state.kind === "unsupported" && (
        <Empty error={`${state.stalled ? `This window accepted ${state.name} (${state.codec}) but showed no picture, so it can't decode it.` : `This window can't play ${state.name} (${state.codec}).`}${state.name === "H.265" ? ` ${h265Hint()}` : ""} Try MJPEG or Snapshot.`} />
      )}
    </>
  );
}

const LOGIN_FROM: Record<CameraLoginSource, string> = {
  typed: "typed in for this run",
  saved: "saved in the system keyring",
  driver: "from the camera's settings",
  none: "none",
};

function Detail({ c, rev, shell, onClose, onLogin }: { c: CameraEntry; rev: number; shell: Shell; onClose: () => void; onLogin: () => void }) {
  return (
    <aside className="cams-detail" aria-label={`Camera ${c.name}`}>
      <header className="cams-head">
        <div>
          <h3>{c.name}</h3>
          <span className="dim small">{where(c)}</span>
        </div>
        <span className="grow" />
        <Tip text="Open this camera in Design, where its settings can be changed">
          <button className="act small" onClick={() => { shell.select(c.device); shell.go("design"); }}><ExternalLink size={13} strokeWidth={1.8} />Design</button>
        </Tip>
        <Tip text="Close"><button className="icon-btn" aria-label="Close" onClick={onClose}><X size={15} strokeWidth={1.8} /></button></Tip>
      </header>
      {working(c) ? <CameraView c={c} rev={rev} onLogin={onLogin} /> : <Failure error={`The camera's proxy didn't answer: ${c.error}`} />}
    </aside>
  );
}

function CameraView({ c, rev, onLogin }: { c: Camera; rev: number; onLogin: () => void }) {
  const modes = c.capabilities.modes;
  const streams: { id: CameraStream; label: string }[] = [
    ...(c.capabilities.video ? [{ id: "video" as const, label: "Video" }] : []),
    ...(modes.includes("MJPEG") || !modes.length ? [{ id: "mjpeg" as const, label: "MJPEG" }] : []),
    { id: "snapshot" as const, label: "Snapshot" },
  ];
  // MJPEG first when there is one: every webview plays it, and it is lighter than polling.
  const [stream, setStream] = useState<CameraStream>(streams.find((s) => s.id === "mjpeg")?.id ?? streams[0].id);
  const [info, setInfo] = useState<CameraLive | null>(null);
  const [player, setPlayer] = useState<PlayerState | null>(null);
  const [n, setN] = useState(0);
  const r43 = !wide(c);
  const [w, h] = r43 ? [960, 720] : [1280, 720];
  const pick = (s: CameraStream) => { setStream(s); setInfo(null); setPlayer(null); };
  const ports = [`HTTP ${c.settings.http_port ?? "?"}`, `HTTPS ${c.settings.https_port ?? "?"}`, c.capabilities.video ? `RTSP ${c.settings.rtsp_port ?? "?"}` : null];

  return (
    <>
      <Tabs<CameraStream> className="cam-tabs cams-streams" value={stream} onChange={pick} tabs={streams}>
        <span className="grow" />
        <Tip text="Start the picture again">
          <button className="icon-btn" aria-label="Start the picture again" onClick={() => { setN((x) => x + 1); setInfo(null); setPlayer(null); }}>
            <RefreshCw size={13} strokeWidth={1.8} />
          </button>
        </Tip>
      </Tabs>
      <div className={cx("cams-pic big", r43 && "r43")}>
        {!c.settings.address ? <Empty error="The camera has no address in its settings." />
          : stream === "snapshot" ? <Snapshot key={n} id={c.device} w={w} h={h} every={2} rev={rev} onInfo={setInfo} />
          : stream === "mjpeg" ? <Mjpeg key={n} id={c.device} w={w} h={h} fps={10} rev={rev} onInfo={setInfo} />
          : <Video key={n} id={c.device} w={w} h={h} fps={15} rev={rev} onInfo={setInfo} onState={setPlayer} />}
      </div>
      <div className="cams-caption">
        <code className="cams-ellipsis" title={info?.shown}>{info?.shown ?? "Asking the driver for the URL"}</code>
        {player?.kind === "playing" && <span className="dim small">{player.name}, {player.width}×{player.height}</span>}
        {stream === "snapshot" && <span className="dim small">every 2 s</span>}
      </div>

      <div className="cam-group">
        <div className="cam-gh">Camera</div>
        <dl>
          <dt>Driver</dt><dd className="mono">{c.driver ?? "unknown"}</dd>
          <dt>Address</dt><dd className="mono">{c.settings.address || <span className="dim">not set</span>}</dd>
          <dt>Ports</dt>
          <dd className="mono">{ports.filter(Boolean).join(", ")}{c.settings.use_https && <span className="cam-note">uses HTTPS</span>}</dd>
          <dt>Streams</dt><dd>{modes.length ? modes.map((m) => m.replace("H264", "H.264")).join(", ") : "Snapshot, MJPEG"}</dd>
          <dt>Login</dt>
          <dd>{c.login === "none" ? <span className="dim">none</span> : <>{c.login === "driver" ? c.settings.username : "set"}<span className="cam-note">{LOGIN_FROM[c.login]}</span></>}</dd>
        </dl>
      </div>

      <CheckPanel id={c.device} rev={rev} />
      <LoginForm c={c} onDone={onLogin} />
      <p className="cams-note dim small">This page reads only. The camera's own settings are in Design, under its Properties.</p>
    </>
  );
}

const STEP_ICON = {
  ok: <Check size={14} strokeWidth={2} />,
  fail: <X size={14} strokeWidth={2} />,
  warn: <AlertTriangle size={14} strokeWidth={1.8} />,
  skip: <CircleSlash size={13} strokeWidth={1.8} />,
};

/** The check, run as the camera opens: driver, address, snapshot, MJPEG, video. */
function CheckPanel({ id, rev }: { id: number; rev: number }) {
  const check = useLoad(() => api.cameraCheck(id), [id, rev]);
  const r: CameraCheck | undefined = check.data;
  return (
    <div className="cam-group cams-check">
      <div className="cams-check-head">
        <div className="cam-gh">Check</div>
        <span className="grow" />
        <button className="act small" disabled={check.loading} onClick={check.reload}>
          {check.loading ? <Spinner /> : <RefreshCw size={12} strokeWidth={1.8} />}{check.loading ? "Checking" : "Check again"}
        </button>
      </div>
      {!r ? (check.error ? <p className="cams-verdict bad">{check.error}</p> : <p className="cams-note dim small">Asking the driver, then the camera…</p>) : (
        <>
          <p className={cx("cams-verdict", r.ok ? "good" : "bad")}>{r.summary}</p>
          <ul>
            {r.steps.map((s) => {
              const plays = s.id === "video" && s.state === "ok" && s.codec?.includes(".") ? canPlay(mimeOf(s.codec)) : null;
              return (
                <li key={s.id} className={s.state}>
                  <span className="cams-step-icon" aria-label={s.state}>{STEP_ICON[s.state]}</span>
                  <b>{s.label}</b>
                  <span>
                    {s.detail}
                    {plays === false && <span className="cams-warn"> This window can't decode it.{/hvc|hev/.test(s.codec ?? "") ? ` ${h265Hint()}` : ""}</span>}
                    {plays === true && <span className="dim"> This window says it can play it.</span>}
                  </span>
                </li>
              );
            })}
          </ul>
          <p className="cams-note dim small">Login used: {r.login}.</p>
        </>
      )}
    </div>
  );
}

/** Type the camera's login when the camera's settings don't hold a working one. It is used from
 *  this computer only; the camera's settings in Director are left as they are. */
function LoginForm({ c, onDone }: { c: Camera; onDone: () => void }) {
  const [open, setOpen] = useState(false);
  const [user, setUser] = useState(c.settings.username);
  const [pass, setPass] = useState("");
  const [show, setShow] = useState(false);
  const [save, setSave] = useState(false);
  const [busy, setBusy] = useState(false);
  const own = c.login === "typed" || c.login === "saved";
  const use = async () => {
    setBusy(true);
    try {
      const r = await api.cameraLogin(c.device, user, pass, save);
      if (r.warning) toast.warning(r.warning);
      else toast.success(r.saved ? "Login saved in the system keyring" : "Login in use until openComposer quits");
      setPass("");
      setOpen(false);
      onDone();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const forget = async () => {
    setBusy(true);
    try {
      await api.cameraForgetLogin(c.device);
      toast.success("Login forgotten");
      onDone();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="cam-group cams-login">
      <div className="cams-check-head">
        <div className="cam-gh">Login</div>
        <span className="grow" />
        {own && <button className="act small" disabled={busy} onClick={() => void forget()}>Forget</button>}
        {!open && <button className="act small" onClick={() => setOpen(true)}><KeyRound size={12} strokeWidth={1.8} />Enter a login</button>}
      </div>
      {!open ? (
        <p className="cams-note dim small">
          {c.login === "driver" ? "The pictures use the login in the camera's settings. If the camera refuses it, enter the right one here."
            : own ? `The pictures use a login ${LOGIN_FROM[c.login]}.`
            : "No login is set. If the camera asks for one, enter it here."}
        </p>
      ) : (
        <form className="cams-login-form" onSubmit={(e) => { e.preventDefault(); void use(); }}>
          <label><span>Username</span><input className="mono" value={user} autoComplete="off" spellCheck={false} onChange={(e) => setUser(e.target.value)} /></label>
          <label>
            <span>Password</span>
            <span className="cam-pass">
              <input className="mono" type={show ? "text" : "password"} value={pass} autoComplete="new-password" spellCheck={false} onChange={(e) => setPass(e.target.value)} />
              <button type="button" className="icon-btn" aria-label={show ? "Hide password" : "Show password"} onClick={() => setShow((v) => !v)}>
                {show ? <EyeOff size={13} strokeWidth={1.8} /> : <Eye size={13} strokeWidth={1.8} />}
              </button>
            </span>
          </label>
          <label className="cams-save"><input type="checkbox" checked={save} onChange={(e) => setSave(e.target.checked)} /><span>Save it in the system keyring for next time</span></label>
          <p className="cams-note dim small">Used from this computer only. The camera's settings in the project stay as they are.</p>
          <div className="cams-login-acts">
            <button type="button" className="act small" disabled={busy} onClick={() => setOpen(false)}>Cancel</button>
            <button type="submit" className="act small primary" disabled={busy || !user.trim()}>{busy ? <Spinner /> : <Check size={13} strokeWidth={1.8} />}Use this login</button>
          </div>
        </form>
      )}
    </div>
  );
}
