import { useState } from "react";
import { api, type ItemDetail, type LightLedChanges, type LightLedColors } from "../../api";
import { Select } from "../../components/controls";
import type { Shell } from "../../lib/shell";

const slots = [
  ["top_on", "Top when on"], ["top_off", "Top when off"],
  ["bottom_on", "Bottom when on"], ["bottom_off", "Bottom when off"],
] as const;

export function PaddleLeds({ leds, shell, reload }: {
  leds: NonNullable<ItemDetail["light_leds"]>; shell: Shell; reload: () => void;
}) {
  const [draft, setDraft] = useState<LightLedChanges>({});
  const [busy, setBusy] = useState(false);
  const locked = busy || !shell.writable;
  const edit = (key: keyof LightLedColors, color: string) => {
    const next = { ...draft, [key]: color };
    if (leds[key] === color) delete next[key];
    setDraft(next);
  };
  const save = async () => {
    setBusy(true);
    const result = await shell.settle(api.setLightLeds(leds.device, draft));
    setBusy(false);
    if (result?.status === "applied" || result?.status === "unchanged") {
      setDraft({});
      reload();
    }
  };
  return <>
    <div className="section">Paddle LEDs</div>
    <table className="pg"><tbody>
      {slots.map(([key, label]) => {
        const hex = "#" + (draft[key] ?? leds[key]);
        return <tr key={key}>
          <td className="k">{label}</td>
          <td className="v"><input aria-label={label} type="color" value={hex} disabled={locked}
            onChange={(e) => edit(key, e.target.value.slice(1))} /> <span className="mono">{hex}</span></td>
        </tr>;
      })}
      <tr>
        <td className="k">LED attached</td>
        <td className="v">
          <Select label="LED attached" disabled={locked} value={String(draft.attached ?? "")}
            options={[{ value: "", label: "Leave unchanged" }, { value: "true", label: "Attach" }, { value: "false", label: "Detach" }]}
            onValueChange={(v) => {
              const next = { ...draft };
              if (v === "") delete next.attached;
              else next.attached = v === "true";
              setDraft(next);
            }} />
        </td>
      </tr>
    </tbody></table>
    <p className="small dim pad-x">The switch reports colors separately from attachment. Changing colors keeps the current attachment.</p>
    {shell.writable && <div className="chips pad-x">
      <button className="act" disabled={busy || !Object.keys(draft).length} onClick={() => void save()}>Apply LED changes</button>
      <button className="act" disabled={busy || !Object.keys(draft).length} onClick={() => setDraft({})}>Reset edits</button>
    </div>}
  </>;
}
