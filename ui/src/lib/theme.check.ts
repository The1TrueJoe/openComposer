// Run by `npm run check` and CI under node: the accent shades hold WCAG AA for any colour.
import assert from "node:assert/strict";
import { AA_TEXT, ACCENTS, DEFAULT_ACCENT, SURFACES, accentShades, contrast, graphicContrast, hexColor, type Mode } from "./theme.ts";

const MODES: Mode[] = ["light", "dark"];

/** Every pairing the app draws text in, for one accent and mode. */
function holds(input: string, mode: Mode) {
  const { tokens: t, shown } = accentShades(input, mode);
  const s = SURFACES[mode];
  const at = (a: string, b: string, what: string) =>
    assert.ok(contrast(a, b) >= AA_TEXT, `${input} ${mode}: ${what} ${a} on ${b} is ${contrast(a, b)}:1`);
  assert.equal(t["--accent"], shown);
  at(t["--accent"], s.low, "accent as text");
  at(t["--accent"], s.high, "accent as text");
  at(t["--on-accent"], t["--accent"], "text on an accent button");
  at(t["--accent-text"], s.low, "accent text");
  at(t["--sel-fg"], t["--sel"], "selected row text");
  at(t["--sel-dim"], t["--sel"], "selected row secondary text");
}

// The presets and the built-in blue, both modes.
for (const p of ACCENTS) for (const m of MODES) holds(p.color ?? DEFAULT_ACCENT, m);

// A sweep of hues at light, middle and dark lightness, including ones far off AA.
for (let h = 0; h < 360; h += 20) {
  for (const l of [12, 50, 92]) {
    const c = `hsl(${h}, 90%, ${l}%)`;
    for (const m of MODES) holds(c, m);
  }
}
for (const c of ["#000000", "#ffffff", "#808080", "#ffff00", "#00ffff"]) for (const m of MODES) holds(c, m);

// The built-in blue reads as is in light and is lifted in dark (as base.css's own dark blue is);
// a pale yellow is darkened in light, a navy lightened in dark.
assert.equal(accentShades(DEFAULT_ACCENT, "light").adjusted, false);
assert.equal(accentShades(DEFAULT_ACCENT, "dark").adjusted, true);
{
  const y = accentShades("#ffd400", "light");
  assert.ok(y.adjusted && y.contrast < AA_TEXT);
  assert.ok(contrast(y.shown, SURFACES.light.low) >= AA_TEXT);
  const n = accentShades("#1e3a8a", "dark");
  assert.ok(n.adjusted && contrast(n.shown, SURFACES.dark.low) >= AA_TEXT);
}

// Connection colours: the stock dark-mode yellow is fine in dark, too pale in light.
assert.ok(graphicContrast("#ffd23f", "dark") >= 3);
assert.ok(graphicContrast("#ffd23f", "light") < 3);

assert.equal(hexColor("#ABC"), "#aabbcc");
assert.equal(hexColor(" 0d9488 "), "#0d9488");
assert.equal(hexColor("teal"), null);
assert.equal(hexColor(null), null);

console.log("theme: ok");
