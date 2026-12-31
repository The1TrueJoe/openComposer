// The UI's server mode on fixture data, for the perf trace: the built UI as opencomposer-server
// serves it (index.html told to use the server), its commands over `POST api/invoke/<cmd>` and
// its events over the `api/events` WebSocket, answered by ui/src/lib/mock.ts built for node.
// The wire protocol is crates/opencomposer-server/src/ui.rs's; keep the two in step. The network
// (round trip, bandwidth) is added by the browser (perf.mjs), not here.
//   node perf-server.mjs <ui/dist> <mock.js> <port>
// Needs the `ws` package next to this script.

import { createServer } from "node:http";
import { readFile, stat } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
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

async function index(res) {
  const page = (await readFile(join(dist, "index.html"), "utf8")).replace("<head>", "<head><script>window.__OC_SERVER__ = {};</script>");
  res.writeHead(200, { "content-type": TYPES[".html"], "cache-control": "no-cache" });
  res.end(page);
}

async function file(res, path) {
  const p = normalize(join(dist, decodeURIComponent(path)));
  if (!p.startsWith(normalize(dist))) return void res.writeHead(403).end();
  try {
    if (!(await stat(p)).isFile()) throw new Error("not a file");
    res.writeHead(200, { "content-type": TYPES[extname(p)] ?? "application/octet-stream" });
    res.end(await readFile(p));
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
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(out ?? null));
  } catch (e) {
    res.writeHead(422, { "content-type": "application/json" });
    res.end(JSON.stringify(typeof e === "string" ? e : String(e?.message ?? e)));
  }
}

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  const path = url.pathname;
  const m = path.match(/^\/api\/invoke\/([^/]+)$/);
  if (m && req.method === "POST") return void invoke(req, res, decodeURIComponent(m[1]));
  if (path === "/__reset" && req.method === "POST") return void reset().then(() => res.writeHead(204).end());
  if (req.method !== "GET" && req.method !== "HEAD") return void res.writeHead(405).end();
  if (path === "/" || path === "/index.html") return void index(res);
  return void file(res, path);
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
