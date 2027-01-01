import { useLayoutEffect, useRef, useState } from "react";
import { api, type RoutineField } from "../../api";
import type { Shell } from "../../lib/shell";
import "./RoutineEditor.css";

type Props = { id: number; fields: RoutineField[]; shell: Shell; reload: () => void };
export function RoutineEditor({ id, fields, shell, reload }: Props) {
  const [busy, setBusy] = useState(false);
  // An approval can finish after the inspector has switched to another device.
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const save = async (f: RoutineField, value: string) => {
    setBusy(true);
    try {
      const result = await shell.settle(api.setRoutineField(id, f.id, f.value, value));
      // Writes emit project-changed. A stale value can be rejected before approval.
      if (!result && mounted.current) reload();
    } finally {
      setBusy(false);
    }
  };
  return <>
    <div className="section">Routine settings</div>
    {!fields.length && <p className="small dim pad-x">No supported settings are visible.</p>}
    {fields.map(f => <Setting key={JSON.stringify([f.id, f.kind, f.value])} f={f}
      locked={busy || !shell.writable} save={save} />)}
  </>;
}

const entries = (value: string) => value ? value.split(",") : [];
const clock = (s: string) => s ? s.slice(0, 2) + ":" + s.slice(2) : "";

function Setting({ f, locked, save }: {
  f: RoutineField; locked: boolean; save: (field: RoutineField, value: string) => Promise<void>;
}) {
  const [draft, setDraft] = useState(f.value);
  const [query, setQuery] = useState("");
  const label = f.label || f.id;
  const list = f.kind === "list";
  const selected = list ? entries(draft) : [];
  const initial = list ? entries(f.value) : [];
  const choices = new Map(f.choices.map(o => [o.value, o.text]));
  const counts = new Map<string, number>();
  for (const text of choices.values()) counts.set(text, (counts.get(text) ?? 0) + 1);
  const checked = new Set(selected);
  const original = new Set(initial);
  const display = (v: string) => {
    const text = choices.get(v);
    if (text == null) return "Unavailable (#" + v + ")";
    return (counts.get(text) ?? 0) > 1 ? text + " (#" + v + ")" : text;
  };
  const summary = list ? initial.map(display).join(", ") : f.kind === "time" ? clock(f.value) : f.value;
  const dirty = list ? selected.length !== initial.length || selected.some(v => !original.has(v)) : draft !== f.value;
  const valid = list ? selected.length >= f.min && selected.length <= f.max && selected.every(v => choices.has(v))
    : f.kind === "number" ? draft !== "" && String(Number(draft)) === draft && Number(draft) >= f.min &&
      Number(draft) <= f.max && (Number(draft) - f.min) % f.step === 0
    : f.kind === "time" ? draft.length === 4 : Array.from(draft).length <= f.max;
  const options = [...new Set([...initial, ...choices.keys()])];
  const shown = options.filter(v => display(v).toLowerCase().includes(query.trim().toLowerCase()) || v.includes(query.trim()));
  return <details className="routine-setting">
    <summary><strong>{label}</strong>
      {f.incomplete && <span className="routine-warning">Needs setup</span>}
      {dirty && <span className="routine-warning">Unsaved</span>}
      <span className="routine-summary dim" title={summary}>{summary || "None selected"}</span>
    </summary>
    <fieldset disabled={locked} aria-label={label}>
      {list && f.max === 1 ? <select aria-label={label} value={draft} onChange={e => setDraft(e.target.value)}>
        <option value="" disabled={f.min > 0}>None</option>
        {options.map(v => <option key={v} value={v} disabled={!choices.has(v)}>{display(v)}</option>)}
      </select> : list ? <>
        {options.length > 8 && <input aria-label={"Filter " + label} type="search" placeholder="Filter by name or ID"
          value={query} onChange={e => setQuery(e.target.value)} />}
        <div className="routine-options">
          {shown.map(v => <label key={v}><input type="checkbox" checked={checked.has(v)}
            disabled={!checked.has(v) && (!choices.has(v) || selected.length >= f.max)}
            onChange={e => setDraft((e.target.checked ? [...selected, v] : selected.filter(x => x !== v)).join(","))} />
            {display(v)}</label>)}
          {!shown.length && <span className="dim">No matching options</span>}
        </div>
        <span className="small dim">{selected.length} selected · Choose {f.min}–{f.max}</span>
      </> : f.kind === "time" ? <input type="time" aria-label={label} value={clock(draft)}
        onChange={e => setDraft(e.target.value.replace(":", ""))} />
        : f.kind === "number" ? <><input type="number" aria-label={label} value={draft} min={f.min} max={f.max}
          step={f.step} onChange={e => setDraft(e.target.value)} />
          <span className="small dim">{f.min} to {f.max} · Step {f.step}</span></>
        : <input type="text" aria-label={label} value={draft} onChange={e => setDraft(e.target.value)} />}
      {f.kind === "textfield" && !valid && <span className="routine-warning">Use up to {f.max} characters.</span>}
      {list && dirty && !selected.length && <span className="routine-warning">This will clear the selection.</span>}
      <div className="chips">
        <button className="act" disabled={!dirty || !valid || locked} onClick={() => void save(f, draft)}>Apply</button>
        <button className="act" disabled={!dirty || locked} onClick={() => setDraft(f.value)}>Reset edits</button>
      </div>
    </fieldset>
  </details>;
}
