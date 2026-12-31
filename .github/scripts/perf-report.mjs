// Summarise perf.mjs runs as Markdown: the median of each interaction and of each command's
// round trip, for `head` and, when there is one, `base` beside it.
//   node perf-report.mjs <dir with perf-head.json [perf-base.json]> > summary.md
// Also writes <dir>/summary.json (the medians) for the next tool to read.

import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const dir = process.argv[2] ?? "perf";
// `big`: the large-house runs (head-big, base-big).
const big = process.argv[3] === "big";
const load = async (n) => JSON.parse(await readFile(join(dir, `perf-${n}${big ? "-big" : ""}.json`), "utf8").catch(() => "null"));
const head = await load("head");
const base = await load("base");
if (!head) { console.log(big ? "" : "No perf results."); process.exit(0); }

const median = (xs) => { if (!xs.length) return null; const s = [...xs].sort((a, b) => a - b); const m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const p95 = (xs) => { if (!xs.length) return null; const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(s.length * 0.95))]; };

function interactions(r) {
  const by = new Map();
  for (const run of r?.runs ?? []) for (const s of run.samples ?? []) {
    const e = by.get(s.name) ?? { settled: [], first: [], calls: [], blocked: [], failed: 0, timeouts: 0 };
    if (s.error) e.failed++;
    else {
      e.settled.push(s.settled); e.first.push(s.first); e.calls.push(s.calls); e.blocked.push(s.blocked);
      if (s.timeout) e.timeouts++;
    }
    by.set(s.name, e);
  }
  return new Map([...by].map(([k, e]) => [k, {
    settled: median(e.settled), first: median(e.first), calls: median(e.calls), blocked: median(e.blocked), n: e.settled.length, failed: e.failed, timeouts: e.timeouts,
  }]));
}

function commands(r) {
  const by = new Map();
  for (const run of r?.runs ?? []) for (const c of run.calls ?? []) {
    const e = by.get(c.cmd) ?? [];
    e.push(c.duration);
    by.set(c.cmd, e);
  }
  const runs = Math.max(1, (r?.runs ?? []).filter((x) => !x.error).length);
  return new Map([...by].map(([k, xs]) => [k, { median: median(xs), p95: p95(xs), per_run: xs.length / runs }]));
}

const ms = (v) => (v == null ? "n/a" : `${Math.round(v)}`);
const delta = (h, b) => {
  if (h == null || b == null) return "";
  const d = h - b;
  const pct = b ? Math.round((d / b) * 100) : 0;
  return `${d > 0 ? "+" : ""}${Math.round(d)} (${pct > 0 ? "+" : ""}${pct}%)`;
};

const hi = interactions(head), bi = base ? interactions(base) : null;
const hc = commands(head), bc = base ? commands(base) : null;
const ok = (r) => (r?.runs ?? []).filter((x) => !x.error).length;
const out = [];
out.push(`### Perf trace${big ? ", large house (every room 25 times over)" : ""}, server mode, ${head.rtt} ms round trip, ${head.down_kbps / 1000}/${head.up_kbps / 1000} Mbps`);
out.push("");
out.push(`Cold start per run, medians of ${ok(head)} run(s)${base ? ` (base: ${ok(base)})` : ""}. ms from the input; *data* = calls answered, no loading indicator, two quiet frames; *first* = the next frame.`);
out.push("");
out.push(base
  ? "| Interaction | data (head) | data (base) | Δ | first (head) | first (base) | calls (head) | calls (base) |\n|---|--:|--:|--:|--:|--:|--:|--:|"
  : "| Interaction | data | first | calls | blocked | runs |\n|---|--:|--:|--:|--:|--:|");
for (const [k, h] of hi) {
  const b = bi?.get(k);
  const flag = h.failed || h.timeouts ? ` ⚠ ${h.failed ? `${h.failed} failed` : ""}${h.timeouts ? ` ${h.timeouts} timed out` : ""}` : "";
  out.push(base
    ? `| ${k}${flag} | ${ms(h.settled)} | ${ms(b?.settled)} | ${delta(h.settled, b?.settled)} | ${ms(h.first)} | ${ms(b?.first)} | ${h.calls ?? ""} | ${b?.calls ?? ""} |`
    : `| ${k}${flag} | ${ms(h.settled)} | ${ms(h.first)} | ${h.calls ?? ""} | ${ms(h.blocked)} | ${h.n} |`);
}
out.push("");
out.push("<details><summary>Round trip per command (ms, as the page saw it)</summary>\n");
out.push(base ? "| Command | median (head) | p95 (head) | per run (head) | median (base) | per run (base) |\n|---|--:|--:|--:|--:|--:|" : "| Command | median | p95 | per run |\n|---|--:|--:|--:|");
for (const [k, h] of [...hc].sort((a, b) => b[1].per_run * b[1].median - a[1].per_run * a[1].median)) {
  const b = bc?.get(k);
  out.push(base
    ? `| \`${k}\` | ${ms(h.median)} | ${ms(h.p95)} | ${h.per_run.toFixed(1)} | ${ms(b?.median)} | ${b ? b.per_run.toFixed(1) : ""} |`
    : `| \`${k}\` | ${ms(h.median)} | ${ms(h.p95)} | ${h.per_run.toFixed(1)} |`);
}
out.push("\n</details>");
const errs = [...new Set((head.runs ?? []).flatMap((r) => [r.error, ...(r.errors ?? [])]).filter(Boolean))];
if (errs.length) out.push(`\nPage errors (head): ${errs.slice(0, 5).map((e) => `\`${String(e).split("\n")[0].slice(0, 160)}\``).join(", ")}`);
console.log(out.join("\n"));
await writeFile(join(dir, big ? "summary-big.json" : "summary.json"), JSON.stringify({
  head: Object.fromEntries(hi), base: bi && Object.fromEntries(bi),
  commands: { head: Object.fromEntries(hc), base: bc && Object.fromEntries(bc) },
}, null, 1));
