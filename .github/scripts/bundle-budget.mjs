// The UI bundle against its budget (ui/perf-budget.json): what a cold start must download before
// the first screen (index.html's own scripts, preloads and styles) and everything else, gzipped,
// as a browser in server mode gets it. The preview fixtures (lib/mock) are counted apart: only a
// page with no backend loads them. Prints Markdown; exits 1 when a budget is exceeded.
//   node bundle-budget.mjs <ui/dist> <budget.json> [<base ui/dist>]

import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import { brotliCompressSync, gzipSync } from "node:zlib";

const [dist, budgetPath, baseDist] = process.argv.slice(2);
const budget = JSON.parse(await readFile(budgetPath, "utf8").catch(() => "{}"));

async function measure(d) {
  const html = await readFile(join(d, "index.html"), "utf8");
  const refs = new Set([...html.matchAll(/(?:src|href)="\.?\/?(assets\/[^"]+)"/g)].map((m) => m[1]));
  const files = (await readdir(join(d, "assets"))).filter((f) => /\.(js|css)$/.test(f));
  const rows = [];
  for (const f of files) {
    const buf = await readFile(join(d, "assets", f));
    rows.push({ file: f, raw: buf.length, gzip: gzipSync(buf, { level: 9 }).length, br: brotliCompressSync(buf).length, initial: refs.has(`assets/${f}`) });
  }
  const sum = (xs, k) => xs.reduce((a, r) => a + r[k], 0);
  const fixture = (r) => /^mock-[\w-]+\.js$/.test(r.file);
  const js = rows.filter((r) => r.file.endsWith(".js") && !fixture(r)), css = rows.filter((r) => r.file.endsWith(".css"));
  return {
    rows,
    initial_js_gzip: sum(js.filter((r) => r.initial), "gzip"),
    initial_css_gzip: sum(css.filter((r) => r.initial), "gzip"),
    initial_js_raw: sum(js.filter((r) => r.initial), "raw"),
    total_js_gzip: sum(js, "gzip"),
    fixture_js_gzip: sum(rows.filter(fixture), "gzip"),
    chunks: js.length,
  };
}

const kb = (b) => (b == null ? "n/a" : (b / 1024).toFixed(1));
const head = await measure(dist);
const base = baseDist ? await measure(baseDist).catch(() => null) : null;
const checks = [
  ["First load JS (gzip)", "initial_js_gzip", "initial_js_gzip_kb"],
  ["First load CSS (gzip)", "initial_css_gzip", "initial_css_gzip_kb"],
  ["First load JS (raw, to parse)", "initial_js_raw", "initial_js_raw_kb"],
  ["All JS (gzip)", "total_js_gzip", "total_js_gzip_kb"],
  ["Preview fixtures (gzip, not in the app)", "fixture_js_gzip", "fixture_js_gzip_kb"],
];
const out = ["### Bundle", "", `| | head (KiB) | ${base ? "base (KiB) | " : ""}budget (KiB) | |`, `|---|--:|${base ? "--:|" : ""}--:|---|`];
let over = false;
for (const [label, k, b] of checks) {
  const limit = budget[b];
  const bad = limit != null && head[k] / 1024 > limit;
  over ||= bad;
  out.push(`| ${label} | ${kb(head[k])} | ${base ? `${kb(base[k])} | ` : ""}${limit ?? "none"} | ${bad ? "❌ over" : limit != null ? "ok" : ""} |`);
}
out.push("", "<details><summary>Largest chunks</summary>\n", "| Chunk | gzip KiB | brotli KiB | first load |", "|---|--:|--:|---|");
for (const r of [...head.rows].sort((a, b) => b.gzip - a.gzip).slice(0, 15)) out.push(`| \`${r.file}\` | ${kb(r.gzip)} | ${kb(r.br)} | ${r.initial ? "yes" : ""} |`);
out.push("\n</details>");
console.log(out.join("\n"));
if (over) {
  console.error("The UI bundle is over its budget (ui/perf-budget.json). Lazy-load what the first screen doesn't need, or raise the budget in the same PR and say why.");
  process.exit(1);
}
