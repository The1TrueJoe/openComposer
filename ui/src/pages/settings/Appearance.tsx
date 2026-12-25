// Settings > Appearance: mode, accent, density, text size and the connection colours. Every
// change shows at once (lib/appearance.ts) and is saved to the config; colour pickers save once
// they settle, so dragging one doesn't write the config on every step.
import { AlertTriangle, RotateCcw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, type Appearance as Look } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select, Switch } from "../../components/controls";
import { ConnChip, ConnIcon } from "../../components/icons";
import { applyAppearance, useAppearance, useResolvedMode } from "../../lib/appearance";
import { AA_GRAPHIC, AA_TEXT, ACCENTS, DEFAULT_ACCENT, accentShades, graphicContrast, hexColor, type Mode } from "../../lib/theme";
import { classLook } from "../../lib/connections";

const MODES = [
  { value: "system", label: "Same as the system" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
] as const;
const DENSITIES = [
  { value: "comfortable", label: "Comfortable" },
  { value: "compact", label: "Compact" },
] as const;
const SIZES = [
  { value: "small", label: "Small" },
  { value: "default", label: "Default" },
  { value: "large", label: "Large" },
] as const;

/** The `--conn-<kind>` colours (styles/design.css), each with a class that draws it. */
const KINDS: { key: string; cls: string; label?: string }[] = [
  { key: "hdmi", cls: "HDMI" }, { key: "dvi", cls: "DVI" }, { key: "vga", cls: "VGA" },
  { key: "composite", cls: "COMPOSITE" }, { key: "svideo", cls: "SVIDEO" }, { key: "rf", cls: "RF_CABLE", label: "Cable, antenna and radio" },
  { key: "app", cls: "RF_MINI_APP", label: "Apps" }, { key: "coax", cls: "DIGITAL_COAX" }, { key: "optical", cls: "DIGITAL_OPTICAL" },
  { key: "speaker", cls: "SPEAKER" }, { key: "stream", cls: "DIGITAL_AUDIO_SERVER" }, { key: "ir", cls: "IR_OUT" },
  { key: "serial", cls: "RS_232" }, { key: "relay", cls: "RELAY", label: "Relay and contact" }, { key: "zigbee", cls: "ZIGBEE" },
  { key: "zwave", cls: "ZWAVE_MANAGEMENT_LINK" }, { key: "usb", cls: "USB" }, { key: "net", cls: "ETHERNET", label: "Network" },
];

export function Appearance() {
  const look = useAppearance();
  useResolvedMode(); // re-render on a mode change, for the default colours below
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef<Look | null>(null);
  const save = (next: Look) => {
    window.clearTimeout(timer.current);
    pending.current = null;
    void api.setAppearance(next).catch((e) => toast.error(errText(e)));
  };
  // Leaving the page mid-drag still keeps the colour.
  useEffect(() => () => { if (pending.current) save(pending.current); }, []);

  const set = (patch: Partial<Look>) => {
    const next = { ...look, ...patch };
    applyAppearance(next);
    save(next);
  };
  /** Show now, save when the picker has been still for a moment. */
  const drag = (patch: Partial<Look>) => {
    const next = { ...look, ...patch };
    applyAppearance(next);
    window.clearTimeout(timer.current);
    pending.current = next;
    timer.current = window.setTimeout(() => save(next), 400);
  };
  const setConn = (key: string, color: string | null, now: boolean) => {
    const colors = { ...look.connection_colors };
    if (color) colors[key] = color;
    else delete colors[key];
    (now ? set : drag)({ connection_colors: colors });
  };

  return (
    <section className="card" id="appearance">
      <h3>Appearance</h3>
      <p className="hint flush">Changes show as you make them. They are kept with your other settings, so computers sharing a data folder look the same.</p>
      <div className="kv">
        <span className="k">Mode</span>
        <Select value={look.mode} onValueChange={(m) => set({ mode: m })} options={MODES} label="Mode" />
        <span className="k">Accent</span>
        <AccentPicker accent={look.accent} onPick={(accent) => set({ accent })} onDrag={(accent) => drag({ accent })} />
        <span className="k">Density</span>
        <Select value={look.density} onValueChange={(density) => set({ density })} options={DENSITIES} label="Density" />
        <span className="k">Text size</span>
        <Select value={look.text_size} onValueChange={(text_size) => set({ text_size })} options={SIZES} label="Text size" />
      </div>

      <div className="section flush">Preview</div>
      <Preview />

      <div className="section flush">
        Connection colours
        <button className="act small spread" disabled={!Object.keys(look.connection_colors).length}
                onClick={() => set({ connection_colors: {} })}><RotateCcw size={12} strokeWidth={1.8} />Reset to defaults</button>
      </div>
      <p className="hint flush">Used in the connections table and graph. A colour you pick is used in light and dark mode.</p>
      <div className="ap-conn">
        {KINDS.map((k) => (
          <ConnColor key={k.key} kind={k} value={look.connection_colors[k.key] ?? null}
                     onDrag={(c) => setConn(k.key, c, false)} onReset={() => setConn(k.key, null, true)} />
        ))}
      </div>
    </section>
  );
}

function AccentPicker({ accent, onPick, onDrag }: { accent: string | null; onPick: (c: string | null) => void; onDrag: (c: string) => void }) {
  const custom = accent != null && !ACCENTS.some((p) => p.color === accent);
  const [hex, setHex] = useState(accent ?? DEFAULT_ACCENT);
  useEffect(() => setHex(accent ?? DEFAULT_ACCENT), [accent]);
  const commit = () => {
    const h = hexColor(hex);
    if (h && h !== accent) onPick(h);
    else setHex(accent ?? DEFAULT_ACCENT);
  };
  return (
    <div className="ap-accent">
      <div className="ap-swatches" role="radiogroup" aria-label="Accent colour">
        {ACCENTS.map((p) => (
          <Tip key={p.name} text={p.name}>
            <button role="radio" aria-checked={p.color === accent} aria-label={p.name} className="ap-swatch"
                    style={{ "--sw": p.color ?? DEFAULT_ACCENT } as React.CSSProperties} onClick={() => onPick(p.color)} />
          </Tip>
        ))}
        <span className="ap-custom">
          <Tip text="Any colour">
            <input type="color" className={custom ? "ap-color on" : "ap-color"} aria-label="Custom accent colour" value={accent ?? DEFAULT_ACCENT}
                   onChange={(e) => onDrag(e.target.value)} />
          </Tip>
          <input className="ap-hex" value={hex} aria-label="Accent colour as hex" spellCheck={false} maxLength={7}
                 onChange={(e) => setHex(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
        </span>
      </div>
      {custom && accent && <AccentNote accent={accent} />}
    </div>
  );
}

/** How a custom accent reads as text in each mode, and the shade used where it doesn't. The
 *  presets are mid tones that are always lifted in dark mode, as the built-in blue is. */
function AccentNote({ accent }: { accent: string }) {
  const by = (m: Mode) => ({ m, ...accentShades(accent, m) });
  const modes = [by("light"), by("dark")];
  const fixed = modes.filter((x) => x.adjusted);
  const ratio = (n: number) => `${n.toFixed(1)}:1`;
  if (!fixed.length) {
    return <p className="ap-note">Text in this colour reads at {ratio(modes[0].contrast)} in light mode and {ratio(modes[1].contrast)} in dark mode (AA needs {AA_TEXT}:1).</p>;
  }
  return (
    <>
      {fixed.map((x) => (
        <p key={x.m} className="ap-note">
          <span className="ap-chip" style={{ background: x.shown }} />
          In {x.m} mode this colour reads at {ratio(x.contrast)} on the background, under the {AA_TEXT}:1 AA needs for text,
          so {x.m} mode uses a {x.m === "light" ? "darker" : "lighter"} shade, <span className="mono">{x.shown}</span>.
        </p>
      ))}
    </>
  );
}

function ConnColor({ kind, value, onDrag, onReset }: {
  kind: { key: string; cls: string; label?: string }; value: string | null; onDrag: (c: string) => void; onReset: () => void;
}) {
  const label = kind.label ?? classLook(kind.cls).label;
  // Not overridden: the stylesheet's colour for the mode shown. A mode change re-renders the card.
  const shown = value ?? (hexColor(getComputedStyle(document.documentElement).getPropertyValue(`--conn-${kind.key}`)) ?? "#888888");
  const low = value ? (["light", "dark"] as const).map((m) => ({ m, r: graphicContrast(value, m) })).filter((x) => x.r < AA_GRAPHIC) : [];
  return (
    <div className="ap-conn-row">
      <ConnIcon cls={kind.cls} />
      <span className="grow ellip">{label}</span>
      {low.length > 0 && (
        <Tip text={`Hard to see in ${low.map((x) => `${x.m} mode (${x.r.toFixed(1)}:1)`).join(" and ")}. Lines and icons need ${AA_GRAPHIC}:1 against the background.`}>
          <span className="warn ap-warn" aria-label={`Low contrast in ${low.map((x) => x.m).join(" and ")} mode`}><AlertTriangle size={13} strokeWidth={1.8} /></span>
        </Tip>
      )}
      <input type="color" className="ap-color" value={shown} aria-label={`${label} colour`} onChange={(e) => onDrag(e.target.value)} />
      <Tip text={value ? "Back to the default" : "Default colour"}>
        <button className="icon-btn" aria-label={`Reset ${label} to the default`} disabled={!value} onClick={onReset}><RotateCcw size={12} strokeWidth={1.8} /></button>
      </Tip>
    </div>
  );
}

/** A few of the app's own pieces, drawn with the live tokens: tabs, a selected row, buttons. */
function Preview() {
  return (
    <div className="ap-preview" inert aria-hidden>
      <div className="page-tabs">
        <button className="on">Design</button><button>Network</button><button>Programming</button>
      </div>
      <div className="ap-preview-body">
        <div className="dt">
          <table>
            <tbody>
              <tr><td>Living Receiver</td><td><ConnChip cls="HDMI" /></td><td className="dim">Living Room</td></tr>
              <tr className="sel"><td>Living TV</td><td><ConnChip cls="IR_OUT" /></td><td className="dim">Living Room</td></tr>
              <tr><td>Kitchen Speakers</td><td><ConnChip cls="SPEAKER" /></td><td className="dim">Kitchen</td></tr>
            </tbody>
          </table>
        </div>
        <div className="row ap-preview-controls">
          <button className="act primary">Approve</button>
          <button className="act on">Selected</button>
          <button className="act">Cancel</button>
          <span className="chip on">Video</span>
          <span className="accent">Open the driver's documentation</span>
          <Switch checked onCheckedChange={() => {}} label="Example switch" />
        </div>
      </div>
    </div>
  );
}
