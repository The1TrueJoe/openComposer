// The backend over HTTP, for a browser: opencomposer-server (with OC_UI_PORT) runs the same
// commands as the app's window. A command is a POST of its arguments; events come down one
// WebSocket as {event, payload}. Calls made in the same tick go as one `api/batch` request whose
// answers stream back one line each as they finish: a page's first load is one round trip, not
// one per call (and not six at a time, a browser's limit per server).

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

  const post = (path: string, body: unknown) => fetch(new URL(path, base), {
    method: "POST",
    headers: { "content-type": "application/json", ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: JSON.stringify(body),
  });

  async function single<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
    for (let tries = 0; ; tries++) {
      const sent = token;
      const r = await post(`api/invoke/${encodeURIComponent(cmd)}`, args);
      if (r.status === 401 && tries === 0 && askToken(sent)) continue;
      const body: unknown = await r.json().catch(() => null);
      // Rejects with the backend's sentence, as the app's IPC does.
      if (!r.ok) throw typeof body === "string" ? body : `${cmd}: ${r.status} ${r.statusText}`;
      return body as T;
    }
  }

  interface Queued { cmd: string; args: Record<string, unknown>; resolve: (v: unknown) => void; reject: (e: unknown) => void }
  let queue: Queued[] = [];
  // An older server has no batch endpoint: one request per call from then on.
  let batching = true;

  function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    if (!batching) return single<T>(cmd, args ?? {});
    return new Promise<T>((resolve, reject) => {
      queue.push({ cmd, args: args ?? {}, resolve: resolve as (v: unknown) => void, reject });
      // The calls a render's effects start all land before this runs.
      if (queue.length === 1) queueMicrotask(() => void flush());
    });
  }

  async function flush() {
    const calls = queue;
    queue = [];
    if (calls.length === 1 || !batching) {
      for (const c of calls) single(c.cmd, c.args).then(c.resolve, c.reject);
      return;
    }
    const left = new Set(calls.map((_, i) => i));
    try {
      for (let tries = 0; ; tries++) {
        const sent = token;
        const r = await post("api/batch", calls.map((c) => ({ cmd: c.cmd, args: c.args })));
        if (r.status === 401 && tries === 0 && askToken(sent)) continue;
        if (r.status === 404 || r.status === 405) {
          batching = false;
          for (const c of calls) single(c.cmd, c.args).then(c.resolve, c.reject);
          left.clear();
          return;
        }
        if (!r.ok || !r.body) {
          const body: unknown = await r.json().catch(() => null);
          const why = typeof body === "string" ? body : `${r.status} ${r.statusText}`;
          for (const i of left) calls[i].reject(why);
          left.clear();
          return;
        }
        const lines = r.body.pipeThrough(new TextDecoderStream()).getReader();
        let buf = "";
        for (;;) {
          const { value, done } = await lines.read();
          if (done) break;
          buf += value;
          for (let nl = buf.indexOf("\n"); nl >= 0; nl = buf.indexOf("\n")) {
            const line = buf.slice(0, nl).trim();
            buf = buf.slice(nl + 1);
            if (!line) continue;
            const a = JSON.parse(line) as { i: number; ok: boolean; value?: unknown; error?: unknown };
            if (!left.delete(a.i)) continue;
            if (a.ok) calls[a.i].resolve(a.value);
            else calls[a.i].reject(a.error);
          }
        }
        return;
      }
    } catch (e) {
      for (const i of left) calls[i].reject(e);
      left.clear();
    } finally {
      for (const i of left) calls[i].reject(`${calls[i].cmd}: the server sent no answer`);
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
