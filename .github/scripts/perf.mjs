// The perf trace: the UI in server mode (perf-server.mjs) over a slow network, timed by the app's
// own marks (ui/src/lib/perf.ts, `window.__ocPerf`). Each round opens a fresh browser context
// per target, so every run is a cold start, and alternates targets so a noisy runner hits both.
//   node perf.mjs <out dir> <name>=<url> [<name>=<url>...]
// Env: PERF_RTT_MS (default 75), PERF_DOWN_KBPS (10000), PERF_UP_KBPS (5000), PERF_ROUNDS (5).
// Writes <out>/perf-<name>.json and, for the first round, a Playwright trace <out>/trace-<name>.zip.

import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { chromium } from "playwright";

const [out = "perf", ...pairs] = process.argv.slice(2);
const targets = pairs.map((p) => { const i = p.indexOf("="); return { name: p.slice(0, i), url: p.slice(i + 1) }; });
const RTT = Number(process.env.PERF_RTT_MS ?? 75);
const DOWN = Number(process.env.PERF_DOWN_KBPS ?? 10_000);
const UP = Number(process.env.PERF_UP_KBPS ?? 5_000);
const ROUNDS = Number(process.env.PERF_ROUNDS ?? 5);
const PAGES = ["Network", "System", "Programming", "Drivers", "Agent", "Backups", "Reports", "History", "Settings", "Home", "Design"];
const ITEMS = [/Living TV/, /Living Receiver/, /Kitchen/, /Whole House Audio/];

await mkdir(out, { recursive: true });
const browser = await chromium.launch();
const results = Object.fromEntries(targets.map((t) => [t.name, { rtt: RTT, down_kbps: DOWN, up_kbps: UP, runs: [] }]));

for (let round = 0; round < ROUNDS; round++) {
  for (const t of targets) {
    const run = await once(t, round === 0 ? join(out, `trace-${t.name}.zip`) : null).catch((e) => ({ error: String(e?.stack ?? e) }));
    if (run.error) console.error(`[${t.name} #${round + 1}] ${run.error}`);
    else console.log(`[${t.name} #${round + 1}] ${run.samples.length} samples, ${run.calls.length} calls`);
    results[t.name].runs.push(run);
  }
}
await browser.close();
for (const t of targets) await writeFile(join(out, `perf-${t.name}.json`), JSON.stringify(results[t.name], null, 1));
if (Object.values(results).some((r) => r.runs.every((x) => x.error))) process.exit(1);

/** One cold start and a walk through the app. */
async function once(t, trace) {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", locale: "en-US", timezoneId: "America/Denver" });
  if (trace) await ctx.tracing.start({ screenshots: true, snapshots: true });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const cdp = await ctx.newCDPSession(page);
  await cdp.send("Network.enable");
  await cdp.send("Network.emulateNetworkConditions", {
    offline: false, latency: RTT, downloadThroughput: (DOWN * 1000) / 8, uploadThroughput: (UP * 1000) / 8,
  });
  const samples = [];
  // One timed interaction; one that fails is noted and the walk goes on.
  const take = async (name, label = name, act = async () => {}) => {
    try {
      const from = await page.evaluate(() => window.__ocPerf.count());
      await act();
      // An input that started nothing (a page that's already showing) would wait forever.
      const s = await page.evaluate(([n, f]) => Promise.race([
        window.__ocPerf.next(n, f), new Promise((_, no) => setTimeout(() => no(new Error(`no ${n} sample`)), 20_000)),
      ]), [name, from]);
      samples.push({ ...s, name: label });
    } catch (e) {
      samples.push({ name: label, error: String(e?.message ?? e).split("\n")[0] });
    }
  };
  try {
    const r = await fetch(new URL("__reset", t.url), { method: "POST" });
    if (!r.ok) throw new Error(`reset: ${r.status}`);
    await page.goto(t.url, { waitUntil: "commit" });
    await page.waitForFunction(() => !!window.__ocPerf, null, { timeout: 60_000 });
    await take("startup");
    await page.getByRole("button", { name: /On your network/ }).first().click({ timeout: 30_000 });
    const open = page.getByRole("button", { name: /^Open$/ }).first();
    await open.waitFor({ timeout: 30_000 });
    await take("open:*", "open project", () => open.click());
    for (const pass of ["", " (again)"]) {
      for (const label of PAGES) {
        const b = page.getByRole("button", { name: label, exact: true }).first();
        if (!(await b.count())) continue;
        await take("route:*", `page ${label.toLowerCase()}${pass}`, () => b.click());
      }
    }
    // Design is on screen now (last in PAGES).
    for (const re of ITEMS) {
      const row = page.getByRole("treeitem", { name: re }).first();
      if (!(await row.count())) continue;
      await take("inspector", "inspector", () => row.click());
    }
    for (let i = 0; i < 3; i++) {
      const fold = page.locator("[role=treeitem][aria-expanded=false] .tw-tw.hit").nth(i);
      if (!(await fold.count())) break;
      await take("tree-expand", "tree expand", () => fold.click());
    }
    for (let i = 0; i < 2; i++) {
      await take("palette", i ? "palette (again)" : "palette", () => page.keyboard.press("ControlOrMeta+k"));
      await page.keyboard.press("Escape");
    }
    const calls = await page.evaluate(() => window.__ocPerf.calls());
    const nav = await page.evaluate(() => {
      const n = performance.getEntriesByType("navigation")[0];
      const paint = Object.fromEntries(performance.getEntriesByType("paint").map((p) => [p.name, p.startTime]));
      return { dom_content_loaded: n?.domContentLoadedEventEnd ?? null, load: n?.loadEventEnd ?? null, fcp: paint["first-contentful-paint"] ?? null };
    });
    return { samples, calls, nav, errors };
  } finally {
    if (trace) await ctx.tracing.stop({ path: trace });
    await ctx.close();
  }
}
