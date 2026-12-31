// The UI's server mode on fixture data, for the perf trace: the built UI as opencomposer-server
// serves it (index.html told to use the server), its commands over `POST api/invoke/<cmd>` and
// its events over the `api/events` WebSocket, answered by ui/src/lib/mock.ts built for node.
// The wire protocol is crates/opencomposer-server/src/ui.rs's, compression (brotli or gzip at
// level 4, never on NDJSON) and asset caching included; keep the two in step. The network
// (round trip, bandwidth) is added by the browser (perf.mjs), not here.
//   node perf-server.mjs <ui/dist> <mock.js> <port>
// Needs the `ws` package next to this script.

import { createServer } from "node:http";
import { readFile, stat } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import { WebSocketServer } from "ws";

const [dist, mockPath, port = "4801"] = process.argv.slice(2);
// PERF_SCALE=n: the large house (ui/src/lib/fixtures.ts `scaleUp`).
if (process.env.PERF_SCALE) globalThis.__OC_FIXTURE_SCALE__ = Number(process.env.PERF_SCALE);
// A fresh copy of the fixtures per run (`POST /__reset`): a run that connected or changed
// something must not leave the next one a different app to walk.
let mock = await import(pathToFileURL(mockPath).href);
let copies = 0;
const sockets = new Set();
async function reset() {
  mock = await import(`${pathToFileURL(mockPath).href}?copy=${++copies}`);
  for (const ws of sockets) ws.terminate();
}
// The event names, from the UI's own list (api/types.ts `Events`), so every one is forwarded as
// the server forwards all of the app's.
const types = await readFile(join(dist, "..", "src", "api", "types.ts"), "utf8");
const block = types.match(/export interface Events \{([\s\S]*?)\n\}/)?.[1] ?? "";
const EVENTS = [...block.matchAll(/^\s*"?([\w-]+)"?\s*:/gm)].map((m) => m[1]);

const TYPES = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css",
  ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".jpg": "image/jpeg", ".webp": "image/webp",
  ".woff2": "font/woff2", ".woff": "font/woff", ".wasm": "application/wasm", ".ico": "image/x-icon",
};

/** As tower-http's CompressionLayer sends it: brotli, else gzip, when asked and worth it. */
function send(req, res, status, headers, body) {
  const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
  const accept = String(req.headers["accept-encoding"] ?? "");
  if (buf.length > 32 && /\bbr\b/.test(accept)) {
    res.writeHead(status, { ...headers, "content-encoding": "br", vary: "accept-encoding" });
    return void res.end(brotliCompressSync(buf, { params: { [constants.BROTLI_PARAM_QUALITY]: 4 } }));
  }
  if (buf.length > 32 && /\bgzip\b/.test(accept)) {
    res.writeHead(status, { ...headers, "content-encoding": "gzip", vary: "accept-encoding" });
    return void res.end(gzipSync(buf, { level: 4 }));
  }
  res.writeHead(status, headers);
  res.end(buf);
}

async function index(req, res) {
  const page = (await readFile(join(dist, "index.html"), "utf8")).replace("<head>", "<head><script>window.__OC_SERVER__ = {};</script>");
  send(req, res, 200, { "content-type": TYPES[".html"], "cache-control": "no-cache" }, page);
}

async function file(req, res, path) {
  const p = normalize(join(dist, decodeURIComponent(path)));
  if (!p.startsWith(normalize(dist))) return void res.writeHead(403).end();
  try {
    if (!(await stat(p)).isFile()) throw new Error("not a file");
    const cache = path.includes("/assets/") ? { "cache-control": "public, max-age=31536000, immutable" } : {};
    send(req, res, 200, { "content-type": TYPES[extname(p)] ?? "application/octet-stream", ...cache }, await readFile(p));
  } catch {
    res.writeHead(404).end();
  }
}

async function invoke(req, res, cmd) {
  let body = "";
  for await (const c of req) body += c;
  let args = {};
  try { if (body) args = JSON.parse(body); } catch (e) {
    res.writeHead(400, { "content-type": "application/json" });
    return void res.end(JSON.stringify(`bad arguments: ${e.message}`));
  }
  try {
    const out = await mock.invoke(cmd, args);
    send(req, res, 200, { "content-type": "application/json" }, JSON.stringify(out ?? null));
  } catch (e) {
    send(req, res, 422, { "content-type": "application/json" }, JSON.stringify(typeof e === "string" ? e : String(e?.message ?? e)));
  }
}

// `api/batch`: every call at once, an NDJSON line per answer as it comes (ui.rs `answer_lines`).
async function batch(req, res) {
  let body = "";
  for await (const c of req) body += c;
  let calls;
  try { calls = JSON.parse(body); if (!Array.isArray(calls)) throw new Error("send a list of {cmd, args}"); } catch (e) {
    res.writeHead(400, { "content-type": "application/json" });
    return void res.end(JSON.stringify(`bad batch: ${e.message}`));
  }
  res.writeHead(200, { "content-type": "application/x-ndjson", "cache-control": "no-store" });
  await Promise.all(calls.map(async (c, i) => {
    let line;
    try { line = { i, ok: true, value: (await mock.invoke(c.cmd, c.args ?? {})) ?? null }; } catch (e) {
      line = { i, ok: false, error: typeof e === "string" ? e : String(e?.message ?? e) };
    }
    res.write(`${JSON.stringify(line)}\n`);
  }));
  res.end();
}

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  const path = url.pathname;
  const m = path.match(/^\/api\/invoke\/([^/]+)$/);
  if (m && req.method === "POST") return void invoke(req, res, decodeURIComponent(m[1]));
  if (path === "/api/batch" && req.method === "POST") return void batch(req, res);
  if (path === "/__reset" && req.method === "POST") return void reset().then(() => res.writeHead(204).end());
  if (req.method !== "GET" && req.method !== "HEAD") return void res.writeHead(405).end();
  if (path === "/" || path === "/index.html") return void index(req, res);
  return void file(req, res, path);
});

const wss = new WebSocketServer({ noServer: true });
server.on("upgrade", (req, socket, head) => {
  if (new URL(req.url, "http://x").pathname !== "/api/events") return socket.destroy();
  wss.handleUpgrade(req, socket, head, async (ws) => {
    sockets.add(ws);
    const offs = await Promise.all(EVENTS.map((event) => mock.listen(event, (payload) => {
      if (ws.readyState === ws.OPEN) ws.send(JSON.stringify({ event, payload }));
    })));
    ws.on("close", () => { sockets.delete(ws); offs.forEach((off) => off()); });
  });
});

server.keepAliveTimeout = 60_000;
server.listen(Number(port), "127.0.0.1", () => console.log(`perf server on :${port} (${EVENTS.length} events)`));
