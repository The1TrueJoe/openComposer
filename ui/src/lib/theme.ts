// Appearance maths with no DOM or app types: the accent shades derived from one colour, kept at
// WCAG AA against the surfaces they sit on, and contrast checks for connection colours.
// Self-contained so it could become its own package; lib/appearance.ts applies the result.
import { colord, extend, type Colord } from "colord";
import a11yPlugin from "colord/plugins/a11y";
import lchPlugin from "colord/plugins/lch";
import mixPlugin from "colord/plugins/mix";

extend([a11yPlugin, lchPlugin, mixPlugin]);

export type Mode = "light" | "dark";

/** WCAG AA: 4.5:1 for text, 3:1 for icons, lines and other graphics. */
export const AA_TEXT = 4.5;
export const AA_GRAPHIC = 3;

/** The surfaces accent text and connection colours sit on, from styles/base.css (keep in step).
 *  `low` is the one text contrasts least with, `high` the one it contrasts most with. */
export const SURFACES: Record<Mode, { low: string; high: string; line: string }> = {
  light: { low: "#f5f6f8", high: "#ffffff", line: "#dadde3" },   // --bg, --side, --line
  dark: { low: "#262932", high: "#16171b", line: "#2c2f36" },    // --btn, --bar, --line
};

/** Accent presets: the first is the built-in blue (stored as no accent at all). */
export const ACCENTS: { name: string; color: string | null }[] = [
  { name: "Blue", color: null },
  { name: "Indigo", color: "#4f46e5" },
  { name: "Violet", color: "#7c3aed" },
  { name: "Teal", color: "#0d9488" },
  { name: "Green", color: "#15803d" },
  { name: "Amber", color: "#d97706" },
  { name: "Red", color: "#dc2626" },
  { name: "Graphite", color: "#4b5563" },
];
/** What "Blue" is, for the custom picker's starting value. */
export const DEFAULT_ACCENT = "#2563eb";

/** `#rgb` or `#rrggbb` as lower-case `#rrggbb`, or null. */
export function hexColor(s: string | null | undefined): string | null {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec((s ?? "").trim());
  if (!m) return null;
  const h = m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1];
  return `#${h.toLowerCase()}`;
}

export const contrast = (a: string, b: string) => colord(a).contrast(b);

/** An LCH colour as the `#rrggbb` it will be written as, so a contrast checked is the one shown. */
const lch = (l: number, c: number, h: number) => colord(colord({ l: Math.min(100, Math.max(0, l)), c, h }).toHex());

/** Move a colour's LCH lightness by `step` until `ok`, keeping its hue and chroma. */
function walk(c: Colord, ok: (c: Colord) => boolean, step: number): Colord {
  const { l, c: chroma, h } = c.toLch();
  let out = colord(c.toHex());
  for (let i = 1; i <= 100 && !ok(out); i++) out = lch(l + step * i, chroma, h);
  return out;
}
const shift = (c: Colord, by: number) => { const { l, c: chroma, h } = c.toLch(); return lch(l + by, chroma, h); };

export interface AccentShades {
  /** CSS custom properties to set on :root. */
  tokens: Record<string, string>;
  /** The accent as shown: the chosen colour, or a shade of it that is readable. */
  shown: string;
  /** The chosen colour's own contrast with the background. */
  contrast: number;
  /** The chosen colour wasn't readable as text here, so a lighter or darker shade is used. */
  adjusted: boolean;
}

/** The accent and everything drawn from it (hover, text on tints, selection, its own text
 *  colour), for one mode. Text shades hold AA: 4.5:1 on the surfaces they're used on. */
export function accentShades(input: string, mode: Mode): AccentShades {
  const base = colord(input);
  const s = SURFACES[mode];
  const readable = (on: string) => (x: Colord) => x.contrast(on) >= AA_TEXT;
  if (mode === "light") {
    // Darken until it reads as text on the grey canvas; white then reads on it too.
    const accent = walk(base, readable(s.low), -1);
    const tint = colord(s.high).mix(accent, 0.13);
    const text = walk(shift(accent, -5), (x) => x.contrast(tint.toHex()) >= AA_TEXT && x.contrast(s.low) >= AA_TEXT, -1);
    const sel = colord(s.high).mix(accent, 0.16);
    const { c, h } = accent.toLch();
    const selDim = walk(lch(38, Math.min(c, 35), h), readable(sel.toHex()), -1);
    return {
      tokens: {
        "--accent": accent.toHex(), "--accent-hover": shift(accent, -6).toHex(), "--accent-text": text.toHex(), "--syn-key": text.toHex(),
        "--on-accent": accent.contrast("#ffffff") >= AA_TEXT ? "#ffffff" : "#0b0d12",
        "--sel": sel.toHex(), "--sel-fg": lch(10, Math.min(c, 18), h).toHex(), "--sel-dim": selDim.toHex(),
        "--bubble": colord(s.high).mix(accent, 0.1).toHex(), "--bubble-line": colord(s.line).mix(accent, 0.12).toHex(),
      },
      shown: accent.toHex(), contrast: base.contrast(s.low), adjusted: accent.toHex() !== base.toHex(),
    };
  }
  // Dark: lighten until it reads on the lightest dark surface (buttons); dark text then reads on it.
  const accent = walk(base, readable(s.low), 1);
  const tint = colord(s.low).mix(accent, 0.13);
  const text = walk(shift(accent, 10), (x) => x.contrast(tint.toHex()) >= AA_TEXT, 1);
  const { c, h } = accent.toLch();
  const sel = lch(32, Math.min(c * 0.64, 40), h);
  const selDim = walk(lch(88, Math.min(c * 0.25, 14), h), readable(sel.toHex()), 1);
  return {
    tokens: {
      "--accent": accent.toHex(), "--accent-hover": shift(accent, 6).toHex(), "--accent-text": text.toHex(), "--syn-key": text.toHex(),
      "--on-accent": accent.contrast("#04060c") >= AA_TEXT ? "#04060c" : "#ffffff",
      "--sel": sel.toHex(), "--sel-fg": "#ffffff", "--sel-dim": selDim.toHex(),
    },
    shown: accent.toHex(), contrast: base.contrast(s.low), adjusted: accent.toHex() !== base.toHex(),
  };
}

/** A connection colour's contrast with the surface it shows least on (graphics need 3:1). */
export function graphicContrast(color: string, mode: Mode): number {
  const s = SURFACES[mode];
  return Math.min(contrast(color, s.low), contrast(color, s.high));
}
