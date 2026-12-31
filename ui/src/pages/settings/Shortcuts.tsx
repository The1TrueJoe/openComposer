import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText } from "../../api";
import { Switch } from "../../components/controls";
import { ShortcutsTable } from "../../components/Shortcuts";

/** Settings › Keyboard shortcuts: the same sheet F1 opens. */
export function ShortcutsCard() {
  return (
    <section className="card" id="shortcuts">
      <h3>Keyboard shortcuts</h3>
      <p className="hint flush">Press F1 anywhere to see these.</p>
      <ShortcutsTable />
    </section>
  );
}

/** Whether a launch after a crash offers to report it. */
export function CrashAskSwitch() {
  const [ask, setAsk] = useState<boolean | null>(null);
  useEffect(() => { api.crashAsks().then(setAsk, () => setAsk(null)); }, []);
  if (ask === null) return null;
  const set = (v: boolean) => {
    setAsk(v);
    void api.setCrashAsks(v).catch((e) => { setAsk(!v); toast.error(errText(e)); });
  };
  return (
    <label className="inline-switch">
      <Switch checked={ask} onCheckedChange={set} label="After a crash, offer to report it at the next launch" />
      After a crash, offer to report it at the next launch
    </label>
  );
}
