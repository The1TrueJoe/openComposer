// Play the live view's fragmented MP4 recordings in a real browser through Media Source, the
// way the Cameras page does in the app's webview, and say which codecs played.
//   node camera-playback.mjs <recordings dir> <chrome|msedge|webkit> <runner os>
// H.264 has to play in Chromium (Chrome, Edge: WebView2's engine) and in WebKit on macOS (the
// macOS webview); everything else is reported, not required.
import { createServer } from "node:http";
import { readFile, appendFile } from "node:fs/promises";
import { join } from "node:path";
import { chromium, webkit } from "playwright";

const [dir, browserName, os] = process.argv.slice(2);
const types = { ".mp4": "video/mp4", ".json": "application/json", ".html": "text/html" };
const server = createServer(async (req, res) => {
  const name = req.url === "/" ? null : req.url.slice(1);
  try {
    const body = name ? await readFile(join(dir, name)) : "<!doctype html><title>play</title>";
    res.writeHead(200, { "content-type": types[name?.slice(name.lastIndexOf(".")) ?? ".html"] ?? "application/octet-stream" });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const base = `http://127.0.0.1:${server.address().port}/`;

const launch = browserName === "webkit" ? webkit.launch() : chromium.launch({ channel: browserName });
const browser = await launch;
const page = await browser.newPage();
await page.goto(base);

const results = [];
for (const name of ["h264", "h265"]) {
  const run = page.evaluate(async (name) => {
    const info = await (await fetch(`/${name}.json`)).json();
    // A browser that can't decode can stall instead of failing: every wait has an end.
    const within = (ms, p, what) => Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error(`${what} never finished`)), ms))]);
    const out = { name, codec: info.codec, mse: typeof MediaSource !== "undefined", supported: false, frames: 0, error: null };
    if (!out.mse) return out;
    out.supported = MediaSource.isTypeSupported(info.mime);
    if (!out.supported) return out;
    const data = await (await fetch(`/${name}.mp4`)).arrayBuffer();
    const video = document.createElement("video");
    video.muted = true;
    document.body.append(video);
    const ms = new MediaSource();
    video.src = URL.createObjectURL(ms);
    try {
      await within(10000, new Promise((r) => ms.addEventListener("sourceopen", r, { once: true })), "opening the media source");
      const sb = ms.addSourceBuffer(info.mime);
      await within(
        15000,
        new Promise((res, rej) => {
          sb.addEventListener("updateend", res, { once: true });
          sb.addEventListener("error", () => rej(new Error("the browser refused the segments")), { once: true });
          sb.appendBuffer(data);
        }),
        "appending the segments",
      );
      if (!sb.buffered.length) throw new Error("nothing was buffered");
      out.buffered = [sb.buffered.start(0), sb.buffered.end(0)];
      video.currentTime = out.buffered[0];
      await within(10000, video.play(), "starting playback");
      await new Promise((r) => setTimeout(r, 2500));
      out.frames = video.getVideoPlaybackQuality ? video.getVideoPlaybackQuality().totalVideoFrames : 0;
      out.played = video.currentTime - out.buffered[0];
      if (video.error) out.error = video.error.message || `media error ${video.error.code}`;
    } catch (e) {
      out.error = String(e?.message ?? e);
    }
    return out;
  }, name);
  const stalled = new Promise((r) => setTimeout(() => r({ name, codec: "?", supported: false, frames: 0, error: "the page stalled" }), 60000));
  const r = await Promise.race([run, stalled]);
  r.plays = r.supported && !r.error && (r.frames > 0 || r.played > 0.5);
  results.push(r);
  console.log(JSON.stringify(r));
}
const version = browser.version();
// A stalled page may never close: the results are in, so don't wait on it.
await Promise.race([browser.close(), new Promise((r) => setTimeout(r, 10000))]);
server.close();
const rows = results.map((r) => `| ${os} | ${browserName} ${version} | ${r.name} | ${r.codec} | ${r.supported ? "yes" : "no"} | ${r.plays ? "plays" : r.error ?? "doesn't play"} |`);
if (process.env.GITHUB_STEP_SUMMARY) {
  await appendFile(process.env.GITHUB_STEP_SUMMARY, ["| Runner | Browser | Stream | Codec | isTypeSupported | Result |", "|---|---|---|---|---|---|", ...rows, ""].join("\n"));
}

const required = browserName !== "webkit" || os.startsWith("macos");
const h264 = results.find((r) => r.name === "h264");
if (required && !h264.plays) {
  console.error(`H.264 has to play in ${browserName} on ${os}: ${h264.error ?? "it didn't"}`);
  process.exit(1);
}
process.exit(0);
