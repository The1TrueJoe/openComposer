import { Check, Lightbulb, Wand2 } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { api, errText, type LightingDefaults, type LightingDefaultsView } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";

type Paddle = NonNullable<LightingDefaults["paddle"]>;
type Keypad = NonNullable<LightingDefaults["keypad"]>;
type Rates = NonNullable<LightingDefaults["rates"]>;

const PADDLE: [keyof Paddle, string][] = [["top_on", "Top, on"], ["top_off", "Top, off"], ["bottom_on", "Bottom, on"], ["bottom_off", "Bottom, off"]];
const KEYPAD: [keyof Keypad, string][] = [["on", "On"], ["off", "Off"]];
const RATES: [keyof Rates, string][] = [["click_up", "Click up"], ["click_down", "Click down"], ["hold_up", "Hold up"], ["hold_down", "Hold down"]];

const hex = (c: string) => `#${(c || "000000").replace(/^#/, "")}`;

/** House-wide LED colours and ramp rates for new dimmers and keypads (lighting_defaults.rs). */
export function LightingDefaultsPanel({ shell }: { shell: Shell }) {
  const v = useLoad(() => api.lightingDefaults(), [shell.rev]);
  if (!v.data) return v.error ? <Failure error={v.error} retry={v.reload} /> : <Loading what="Reading the lighting defaults" />;
  return <Form key={JSON.stringify(v.data.defaults)} v={v.data} shell={shell} reload={v.reload} />;
}

function Form({ v, shell, reload }: { v: LightingDefaultsView; shell: Shell; reload: () => void }) {
  const [d, setD] = useState<LightingDefaults>(v.defaults);
  const [busy, setBusy] = useState(false);
  const dirty = JSON.stringify(d) !== JSON.stringify(v.defaults);
  const r = d.rates;
  const bad = r && (r.click_up > r.hold_up || r.click_down > r.hold_down) ? "A click rate can't be longer than the hold rate in the same direction"
    : r && Object.values(r).some((n) => !Number.isInteger(n) || n < 0 || n > 65535) ? "Rates are whole milliseconds, 0 to 65535" : null;
  const fromDirector: Paddle = { top_on: v.director.top_on, top_off: v.director.top_off, bottom_on: v.director.bottom_on, bottom_off: v.director.bottom_off };
  const empty = !d.paddle && !d.keypad && !d.rates;

  const save = async () => {
    setBusy(true);
    try {
      await api.setLightingDefaults(d);
      toast.success("Lighting defaults saved");
      reload();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const applyAll = async () => {
    setBusy(true);
    try {
      const o = await api.applyLightingDefaults();
      if (o.status === "unchanged") toast.success(o.message);
      else await shell.settle(Promise.resolve(o));
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const colour = <T extends string>(group: Record<T, string>, k: T, label: string, set: (k: T, c: string) => void) => (
    <label key={k} className="ld-colour">
      <input type="color" aria-label={label} value={hex(group[k])} disabled={busy} onChange={(e) => set(k, e.target.value.slice(1))} />
      <span>{label}</span>
      <code className="dim">{group[k]}</code>
    </label>
  );

  return (
    <div className="proj-group">
      <div className="proj-gh"><Lightbulb size={12} strokeWidth={2} />Lighting defaults for new devices</div>
      <p className="hint flush">
        What a dimmer, switch or keypad gets when it's added with Add device, on one approval card after the device is in.
        openComposer keeps these for this project; Director has no setting for them. Newer dimmers take only the rates:
        Director gives them its own project colours.
      </p>
      <div className="ld-row">
        <Switch checked={d.offer_on_add} disabled={busy} label="Offer them for each new device" onCheckedChange={(on) => setD({ ...d, offer_on_add: on })} />
        <span>Offer them for each new dimmer or keypad</span>
      </div>

      <div className="ld-part">
        <div className="ld-head">
          <Switch checked={!!d.paddle} disabled={busy} label="Set paddle LEDs" onCheckedChange={(on) => setD({ ...d, paddle: on ? (d.paddle ?? fromDirector) : null })} />
          <b>Dimmer and switch paddle LEDs</b>
          <span className="dim small">Control4's older dimmers and switches</span>
        </div>
        {d.paddle && <div className="ld-colours">{PADDLE.map(([k, label]) => colour(d.paddle!, k, label, (key, c) => setD({ ...d, paddle: { ...d.paddle!, [key]: c } })))}</div>}
      </div>

      <div className="ld-part">
        <div className="ld-head">
          <Switch checked={!!d.keypad} disabled={busy} label="Set keypad button LEDs" onCheckedChange={(on) => setD({ ...d, keypad: on ? (d.keypad ?? { on: v.director.toggle_on || "0000ff", off: v.director.toggle_off || "000000" }) : null })} />
          <b>Keypad button LEDs</b>
          <span className="dim small">every button; a button that follows its link's colours keeps them</span>
        </div>
        {d.keypad && <div className="ld-colours">{KEYPAD.map(([k, label]) => colour(d.keypad!, k, label, (key, c) => setD({ ...d, keypad: { ...d.keypad!, [key]: c } })))}</div>}
      </div>

      <div className="ld-part">
        <div className="ld-head">
          <Switch checked={!!d.rates} disabled={busy} label="Set ramp rates" onCheckedChange={(on) => setD({ ...d, rates: on ? (d.rates ?? { click_up: 750, click_down: 750, hold_up: 5000, hold_down: 5000 }) : null })} />
          <b>Dimmer ramp rates</b>
          <span className="dim small">milliseconds; newer dimmers take at least 250 for a click and 1000 for a hold</span>
        </div>
        {d.rates && (
          <div className={cx("ld-rates", bad && "bad")}>
            {RATES.map(([k, label]) => (
              <label key={k}>
                <span>{label}</span>
                <input className="mono" type="number" min={0} max={65535} step={50} aria-label={`${label} rate in milliseconds`} value={d.rates![k]} disabled={busy}
                  onChange={(e) => setD({ ...d, rates: { ...d.rates!, [k]: Math.round(Number(e.target.value)) } })} />
              </label>
            ))}
            {bad && <span className="proj-err">{bad}</span>}
          </div>
        )}
      </div>

      <div className="proj-bar">
        <Tip text={shell.writable ? `One approval card for the ${v.devices} dimmers, switches and keypads in the project that differ` : `${shell.director?.name ?? "This Director"} is read-only in openComposer`}>
          <span>
            <button className="act small" disabled={busy || dirty || empty || !shell.writable || v.devices === 0} onClick={() => void applyAll()}>
              <Wand2 size={13} strokeWidth={1.8} />Apply to every device now
            </button>
          </span>
        </Tip>
        <span className="grow" />
        {dirty && <button className="act small" disabled={busy} onClick={() => setD(v.defaults)}>Discard</button>}
        <button className="act small primary" disabled={busy || !dirty || !!bad} onClick={() => void save()}>
          {busy ? <Spinner /> : <Check size={13} strokeWidth={1.8} />}Save defaults
        </button>
      </div>
    </div>
  );
}
