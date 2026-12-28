// Settings > Appearance, applied to the page: <html data-theme> (light or dark, "system"
// resolved and followed live), data-density, the accent shades and connection colours as inline
// custom properties on :root. index.html sets data-theme before the first paint; this keeps it.
// The text size is the webview's zoom, set by the app (commands::apply_appearance); only the
// browser build zooms with CSS.
import { useSyncExternalStore } from "react";
import { api, inTauri, on, type Appearance, type ThemeMode } from "../api";
import { accentShades, hexColor, type Mode } from "./theme";
import "../styles/appearance.css";

declare global {
  interface Window { __OC_APPEARANCE__?: Partial<Appearance> | null }
}

export const DEFAULT_APPEARANCE: Appearance = { mode: "system", accent: null, density: "comfortable", text_size: "default", connection_colors: {} };
/** The browser build's copy, read by index.html before the first paint. */
export const STORAGE_KEY = "oc.appearance";

/** Fill gaps and drop anything that isn't a colour, as the backend does when it saves. */
export function normalize(a: Partial<Appearance> | null | undefined): Appearance {
  const pick = <T extends string>(v: unknown, of: readonly T[], d: T) => (of.includes(v as T) ? (v as T) : d);
  const colors: Record<string, string> = {};
  for (const [k, v] of Object.entries(a?.connection_colors ?? {})) {
    const hex = hexColor(v);
    if (hex && /^[a-z0-9]{1,24}$/.test(k)) colors[k] = hex;
  }
  return {
    mode: pick(a?.mode, ["system", "light", "dark"] as const, "system"),
    accent: hexColor(a?.accent),
    density: pick(a?.density, ["comfortable", "compact"] as const, "comfortable"),
    text_size: pick(a?.text_size, ["small", "default", "large"] as const, "default"),
    connection_colors: colors,
  };
}

/** The saved copy in this browser, if any (the browser build's fixture starts from it). */
export function stored(): Appearance | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? normalize(JSON.parse(raw)) : null;
  } catch {
    return null;
  }
}

const media = typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;
let current: Appearance = normalize(typeof window !== "undefined" ? window.__OC_APPEARANCE__ ?? stored() : null);
let mode: Mode = "light";
let applied = new Set<string>();
const listeners = new Set<() => void>();

const resolve = (m: ThemeMode): Mode => (m === "dark" || (m === "system" && media?.matches) ? "dark" : "light");

function paint() {
  const root = document.documentElement;
  mode = resolve(current.mode);
  root.dataset.theme = mode;
  root.dataset.density = current.density;
  if (!inTauri) root.dataset.zoom = current.text_size;
  const vars: Record<string, string> = current.accent ? { ...accentShades(current.accent, mode).tokens } : {};
  for (const [kind, color] of Object.entries(current.connection_colors)) vars[`--conn-${kind}`] = color;
  for (const k of applied) if (!(k in vars)) root.style.removeProperty(k);
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
  applied = new Set(Object.keys(vars));
  for (const l of listeners) l();
}

/** Show an appearance now (live preview); `save` it separately. */
export function applyAppearance(a: Partial<Appearance> | null | undefined) {
  current = normalize(a);
  try { localStorage.setItem(STORAGE_KEY, JSON.stringify(current)); } catch { /* private mode */ }
  paint();
}

/** Paint the saved appearance and follow changes: the OS theme (for "system") and the config,
 *  which another window or the backend may change. Call once, before the first render. */
export function startAppearance() {
  paint();
  media?.addEventListener("change", () => { if (current.mode === "system") paint(); });
  void on("config", (c) => { if (c.appearance) applyAppearance(c.appearance); });
  // The browser build's fixture and a reloaded window start from the config itself.
  void api.status().then((s) => { if (s.config.appearance) applyAppearance(s.config.appearance); }, () => {});
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => { listeners.delete(l); };
}

export const useAppearance = () => useSyncExternalStore(subscribe, () => current);
/** Light or dark as shown now, for libraries that take a theme (sonner, xyflow). */
export const useResolvedMode = () => useSyncExternalStore(subscribe, () => mode);
