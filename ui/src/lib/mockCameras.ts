/** The Cameras page for the fixture backend (mock.ts): four cameras, one of each kind of
 *  trouble the check tells apart. Every name, address and picture here is invented. */

import type { CameraCheck, CameraEntry, CameraLive, CameraLoginSource } from "../api/types";

type Sleep = (ms: number) => Promise<unknown>;

export const CAMERA_ACTIONS = new Set(["cameras", "camera_live", "camera_live_stop", "camera_check", "camera_login", "camera_forget_login"]);

interface Fixture {
  device: number;
  name: string;
  room: string;
  driver: string;
  address: string;
  modes: string[];
  ratio: "16x9" | "4x3";
  login: CameraLoginSource;
  username: string;
  /** What the check finds. */
  trouble: null | "login" | "address" | "driver";
  sky: string;
  ground: string;
}

const CAMS: Fixture[] = [
  { device: 70, name: "Driveway Camera", room: "Living Room", driver: "luma_dvr_stream.c4z", address: "192.168.1.107", modes: ["SNAPSHOT", "MJPEG"],
    ratio: "16x9", login: "driver", username: "viewer", trouble: null, sky: "#5d7391", ground: "#2b3036" },
  { device: 700, name: "Front Door", room: "Front Porch", driver: "doorbell_camera.c4z", address: "192.168.1.121", modes: ["SNAPSHOT", "MJPEG", "H264"],
    ratio: "4x3", login: "saved", username: "porch", trouble: null, sky: "#8a7f6a", ground: "#3a342c" },
  { device: 710, name: "Back Yard", room: "Patio", driver: "ip_camera_h264.c4z", address: "192.168.1.122", modes: ["SNAPSHOT", "MJPEG", "H264"],
    ratio: "16x9", login: "driver", username: "admin", trouble: "login", sky: "#4f6b58", ground: "#25301f" },
  { device: 720, name: "Garage", room: "Garage", driver: "camera_generic.c4z", address: "192.168.1.140", modes: ["SNAPSHOT", "MJPEG"],
    ratio: "16x9", login: "none", username: "", trouble: "address", sky: "#3d4450", ground: "#1d2026" },
];

const typed = new Map<number, CameraLoginSource>();

function entry(f: Fixture): CameraEntry {
  const login = typed.get(f.device) ?? f.login;
  return {
    proxy: f.device + 1, device: f.device, name: f.name, room: f.room, driver: f.driver, login, saved_login: login === "saved",
    settings: {
      address: f.address, http_port: 80, https_port: 443, rtsp_port: 554, use_https: false, publicly_accessible: false, snapshot_refresh_rate: 5,
      authentication_required: f.login !== "none", authentication_type: "BASIC", username: f.username, has_password: f.login !== "none",
      aspect_ratio: f.ratio, aspect_ratios: ["16x9", "4x3"], dynamic_snapshot_urls: false, dynamic_stream_urls: false,
    },
    capabilities: {
      video: f.modes.includes("H264"), modes: f.modes, address_readonly: false, http_port_readonly: false, show_test_url: true,
      pan: false, tilt: false, zoom: false, home: false, presets: 0,
      defaults: { http_port: 80, rtsp_port: 554, authentication_required: true, authentication_type: "BASIC", username: "admin", password: "" },
    },
  };
}

/** A made-up scene with the time on it, so polling visibly ticks. */
function scene(f: Fixture, w: number, h: number): string {
  const t = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`
    + `<rect width="100%" height="100%" fill="${f.sky}"/>`
    + `<path d="M0 ${h * 0.7} L${w * 0.4} ${h * 0.6} L${w} ${h * 0.66} L${w} ${h} L0 ${h}Z" fill="${f.ground}"/>`
    + `<rect x="${w * 0.56}" y="${h * 0.34}" width="${w * 0.26}" height="${h * 0.3}" fill="#1b1e22" opacity=".85"/>`
    + `<rect x="${w * 0.62}" y="${h * 0.44}" width="${w * 0.06}" height="${h * 0.2}" fill="#c9b27a" opacity=".6"/>`
    + `<text x="${w * 0.02}" y="${h * 0.07}" fill="#fff" font-family="monospace" font-size="${Math.round(h * 0.045)}">${f.name.toUpperCase()}  ${t}</text></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

const fixture = (id: number) => {
  const f = CAMS.find((c) => c.device === id || c.device + 1 === id);
  if (!f) throw `item ${id} isn't a camera`;
  return f;
};

export async function camerasAct(name: string, a: Record<string, unknown>, sleep: Sleep): Promise<unknown> {
  switch (name) {
    case "cameras":
      await sleep(250);
      return { cameras: CAMS.map(entry) };
    case "camera_live": {
      const f = fixture(Number(a.id));
      const stream = String(a.stream) as CameraLive["stream"];
      await sleep(150);
      if (f.trouble === "address") throw `Couldn't reach the camera at http://${f.address}:80/snapshot.jpg: nothing answered at that address and port`;
      if (f.trouble === "login" && !typed.has(f.device)) throw "The camera answered 401 Unauthorized: it refused the username or password.";
      if (stream === "video") throw "The fixture build has no RTSP camera to play; video plays in the app.";
      const [w, h] = [Number(a.width ?? 640), Number(a.height ?? 360)];
      const path = stream === "snapshot" ? "snapshot.jpg?size=640x360" : "video.mjpg?fps=10";
      return {
        token: `mock-${f.device}-${stream}`, path: scene(f, w, h), port: 0, stream, width: w, height: h, fps: stream === "snapshot" ? null : 10,
        shown: `http://${f.address}:80/${path}${f.login === "none" ? "" : "&user=" + f.username + "&password=••••"}`, login: typed.get(f.device) ?? f.login,
      } satisfies CameraLive;
    }
    case "camera_live_stop":
      return { status: "ok" };
    case "camera_check": {
      const f = fixture(Number(a.id));
      await sleep(600);
      const url = `http://${f.address}:80/snapshot.jpg`;
      const steps: CameraCheck["steps"] = [{ id: "driver", label: "Driver", state: "ok", detail: `The driver gives a snapshot URL: ${url}` }];
      if (f.trouble === "address") {
        steps.push({ id: "address", label: "Address", state: "fail", blame: "address",
          detail: `Nothing answered at ${f.address} port 80. The address or port is wrong, or the camera is off or on a network this computer can't reach.` });
        return { ok: false, blame: "address", summary: "The address is the problem: nothing answers where the camera's settings point.", login: "no login", steps } satisfies CameraCheck;
      }
      steps.push({ id: "address", label: "Address", state: "ok", detail: `${f.address} answers on port 80.` });
      const refused = f.trouble === "login" && !typed.has(f.device);
      steps.push(refused
        ? { id: "snapshot", label: "Snapshot", state: "fail", blame: "login", detail: "The camera answered 401 Unauthorized: it refused the username or password." }
        : { id: "snapshot", label: "Snapshot", state: "ok", detail: "48 KB JPEG." });
      steps.push(refused
        ? { id: "mjpeg", label: "MJPEG", state: "fail", blame: "login", detail: "The camera answered 401 Unauthorized: it refused the username or password." }
        : { id: "mjpeg", label: "MJPEG", state: "ok", detail: "The camera sends motion JPEG." });
      steps.push(f.modes.includes("H264")
        ? refused
          ? { id: "video", label: "Video", state: "fail", blame: "login", detail: `The camera refused the login for its RTSP stream at rtsp://${f.address}:554/stream1. Enter the camera's username and password.` }
          : f.device === 700
            ? { id: "video", label: "Video", state: "ok", codec: "hvc1.1.6.L120.B0", detail: "The camera sends H.265 (hvc1.1.6.L120.B0) over RTSP." }
            : { id: "video", label: "Video", state: "ok", codec: "avc1.640028", detail: "The camera sends H.264 (avc1.640028) over RTSP." }
        : { id: "video", label: "Video", state: "skip", detail: "The driver doesn't offer H.264 video." });
      const login = { typed: "the login typed in this run", saved: "the saved login", driver: "the login in the camera's settings", none: "no login" }[typed.get(f.device) ?? f.login];
      return refused
        ? { ok: false, blame: "login", summary: "The login is the problem: the camera wants one, or refused the one used.", login, steps } satisfies CameraCheck
        : { ok: true, blame: null, summary: "The camera works from this computer.", login, steps } satisfies CameraCheck;
    }
    case "camera_login": {
      const f = fixture(Number(a.id));
      if (!String(a.username ?? "").trim()) throw "Enter the camera's username.";
      await sleep(200);
      typed.set(f.device, a.save ? "saved" : "typed");
      return { status: "ok", saved: !!a.save, warning: null };
    }
    case "camera_forget_login": {
      const f = fixture(Number(a.id));
      typed.delete(f.device);
      if (f.login === "saved") f.login = "none";
      return { status: "ok" };
    }
  }
  throw `unknown camera action ${name}`;
}
