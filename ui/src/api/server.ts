// The backend over HTTP, for a browser: opencomposer-server (with OC_UI_PORT) runs the same
// commands as the app's window. A command is a POST of its arguments; events come down one
// WebSocket as {event, payload}.

import type { Events } from "./types";

/** Set by a page that embeds the UI, or by the server when it serves this bundle. */
export interface ServerConfig {
  /** Where the server's API is; default: next to this page. */
  url?: string;
  /** The server's token; default: the one this browser was given. */
  token?: string;
}

const KEY = "oc.server.token";

export function connect(cfg: ServerConfig) {
  const base = new URL(cfg.url ?? ".", document.baseURI);
  if (!base.pathname.endsWith("/")) base.pathname += "/";
  let token = cfg.token ?? fromHash() ?? localStorage.getItem(KEY) ?? "";

  // Calls turned away together ask once; after "cancel", the page stops asking.
  let declined = false;
  function askToken(sent: string): boolean {
    if (token !== sent) return true;
    if (declined) return false;
    const t = window.prompt("This server needs its token. It is in the mcp-token file in the server's data folder.")?.trim();
    if (!t) return !(declined = true);
    token = t;
    if (!cfg.token) localStorage.setItem(KEY, t);
    return true;
  }

  async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    for (let tries = 0; ; tries++) {
      const sent = token;
      const r = await fetch(new URL(`api/invoke/${encodeURIComponent(cmd)}`, base), {
        method: "POST",
        headers: { "content-type": "application/json", ...(token ? { authorization: `Bearer ${token}` } : {}) },
        body: JSON.stringify(args ?? {}),
      });
      if (r.status === 401 && tries === 0 && askToken(sent)) continue;
      const body: unknown = await r.json().catch(() => null);
      // Rejects with the backend's sentence, as the app's IPC does.
      if (!r.ok) throw typeof body === "string" ? body : `${cmd}: ${r.status} ${r.statusText}`;
      return body as T;
    }
  }

  const handlers = new Map<string, Set<(payload: unknown) => void>>();
  const fire = (event: string, payload: unknown) => handlers.get(event)?.forEach((h) => h(payload));
  let ws: WebSocket | null = null;
  // Events missed while the socket was down are gone: after a reconnect the window hears
  // `resync` and reads what it shows once, then follows events again. `link` drives the
  // quiet "reconnecting" in the window.
  let dropped = false;
  let wait = 1000;
  function open() {
    const u = new URL("api/events", base);
    u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
    if (token) u.searchParams.set("token", token);
    ws = new WebSocket(u);
    ws.onopen = () => {
      wait = 1000;
      fire("link", { state: "live" });
      if (dropped) fire("resync", {});
      dropped = false;
    };
    ws.onmessage = (m) => {
      const { event, payload } = JSON.parse(String(m.data)) as { event: string; payload: unknown };
      fire(event, payload);
    };
    ws.onclose = () => {
      ws = null;
      if (!handlers.size) return;
      if (!dropped) fire("link", { state: "reconnecting" });
      dropped = true;
      setTimeout(() => ws || open(), wait);
      wait = Math.min(wait * 2, 15_000);
    };
  }

  async function listen<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void) {
    const h = handler as (payload: unknown) => void;
    const set = handlers.get(event) ?? new Set<(payload: unknown) => void>();
    set.add(h);
    handlers.set(event, set);
    if (!ws) open();
    return () => {
      set.delete(h);
      if (!set.size) handlers.delete(event);
    };
  }

  return { invoke, listen };
}

/** A token handed over in the address (`#token=…`), kept and taken out of the address bar. */
function fromHash(): string | null {
  const t = new URLSearchParams(location.hash.slice(1)).get("token");
  if (!t) return null;
  localStorage.setItem(KEY, t);
  history.replaceState(null, "", location.pathname + location.search);
  return t;
}
