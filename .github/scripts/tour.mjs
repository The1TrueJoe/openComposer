// A screen recording of the UI in server mode (perf-server.mjs) over the same slow network as
// the perf trace, at a person's pace and with motion on, for a PR to show how it feels.
//   node tour.mjs <out dir> <name>=<url>
// Env: PERF_RTT_MS (default 75), PERF_DOWN_KBPS (10000), PERF_UP_KBPS (5000).
// Writes <out>/tour-<name>.webm.

import { mkdir, rename } from "node:fs/promises";
import { join } from "node:path";
import { chromium } from "playwright";

const [out = "perf", pair] = process.argv.slice(2);
const i = pair.indexOf("=");
const name = pair.slice(0, i), url = pair.slice(i + 1);
const RTT = Number(process.env.PERF_RTT_MS ?? 75);
const DOWN = Number(process.env.PERF_DOWN_KBPS ?? 10_000);
const UP = Number(process.env.PERF_UP_KBPS ?? 5_000);
const size = { width: 1280, height: 800 };

await mkdir(out, { recursive: true });
const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: size, recordVideo: { dir: out, size }, locale: "en-US", timezoneId: "America/Denver" });
const page = await ctx.newPage();
const cdp = await ctx.newCDPSession(page);
await cdp.send("Network.enable");
await cdp.send("Network.emulateNetworkConditions", {
  offline: false, latency: RTT, downloadThroughput: (DOWN * 1000) / 8, uploadThroughput: (UP * 1000) / 8,
});
const beat = (ms = 700) => page.waitForTimeout(ms);
// A step that can't be done here (a control that isn't on this build) is skipped.
const step = async (f) => { try { await f(); } catch (e) { console.error(`skipped: ${String(e?.message ?? e).split("\n")[0]}`); } await beat(); };

try {
  await fetch(new URL("__reset", url), { method: "POST" });
  await page.goto(url);
  await step(() => page.getByRole("button", { name: /On your network/ }).first().click({ timeout: 30_000 }));
  await step(() => page.getByRole("button", { name: /^Open$/ }).first().click({ timeout: 30_000 }));
  await beat(1200);
  // A project opens on Home; the tree is in Design.
  await step(() => page.getByRole("button", { name: "Design", exact: true }).first().click());
  // The tree: expand a room, walk it with the keyboard, pick a device.
  await step(() => page.locator("[role=treeitem][aria-expanded=false] .tw-tw.hit").first().click());
  await step(() => page.getByRole("treeitem").first().focus());
  for (const k of ["ArrowDown", "ArrowDown", "ArrowRight", "ArrowDown"]) await step(() => page.keyboard.press(k));
  await step(() => page.getByRole("treeitem", { name: /Living TV/ }).first().click());
  // Pages, there and back.
  for (const label of ["Network", "System", "Programming", "Drivers", "Reports", "Design", "Network"]) {
    await step(() => page.getByRole("button", { name: label, exact: true }).first().click());
  }
  // The palette: open, type, move, close.
  await step(() => page.keyboard.press("ControlOrMeta+k"));
  await step(() => page.keyboard.type("kitchen", { delay: 90 }));
  await beat(1500);
  await step(() => page.keyboard.press("ArrowDown"));
  await step(() => page.keyboard.press("Escape"));
  await beat(1000);
} finally {
  const video = page.video();
  await ctx.close();
  await browser.close();
  if (video) {
    const p = await video.path();
    await rename(p, join(out, `tour-${name}.webm`));
    console.log(`tour-${name}.webm`);
  }
}
