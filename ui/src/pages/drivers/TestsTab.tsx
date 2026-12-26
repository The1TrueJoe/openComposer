/** Saved tests (opencomposer-tests.json in the project folder): their steps, adding steps, and
 *  Run all with pass or fail for each step. */

import { Check, Play, Plus, Trash2, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { devApi, errText, type DriverProject, type DriverTest, type TestRun, type TestStep } from "../../api";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { cx, useLoad } from "../../lib/ui";

export function stepText(s: TestStep): string {
  switch (s.kind) {
    case "send_command": return `Send ${s.command}${s.params.length ? ` (${s.params.map((p) => `${p.name}=${p.value}`).join(", ")})` : ""}${s.to_proxy ? " to the proxy" : ""}`;
    case "wait_event": return `Wait for event ${s.event} (${s.timeout_ms / 1000} s)`;
    case "wait_variable": return `Wait for ${s.variable} ${s.contains ? "to contain" : "to be"} ${s.value} (${s.timeout_ms / 1000} s)`;
    case "lua_contains": return `Lua output says “${s.text}” (${s.timeout_ms / 1000} s)`;
    case "delay": return `Wait ${s.ms} ms`;
  }
}

type Kind = TestStep["kind"];
const KINDS: { value: Kind; label: string }[] = [
  { value: "send_command", label: "Send a command" },
  { value: "wait_event", label: "Wait for an event" },
  { value: "wait_variable", label: "Wait for a variable" },
  { value: "lua_contains", label: "Lua output contains" },
  { value: "delay", label: "Pause" },
];

export function TestsTab({ p, connected, reload }: { p: DriverProject; connected: boolean; reload: () => void }) {
  const file = useLoad(() => devApi.tests(p.path), [p.path]);
  const [run, setRun] = useState<TestRun | null>(null);
  const [running, setRunning] = useState(false);
  if (!file.data) return file.error ? <Failure error={file.error} retry={file.reload} /> : <Loading what="Reading the tests" />;
  const tests = file.data.tests;

  const save = async (next: DriverTest[]) => {
    try {
      await devApi.saveTests(p.path, next);
      file.reload();
      reload();
    } catch (e) {
      toast.error(errText(e));
    }
  };
  const runAll = async (test?: string) => {
    setRunning(true);
    try {
      const r = await devApi.runTests(p.path, undefined, test);
      setRun(r);
      if (r.failed) toast.error(`${r.failed} of ${r.passed + r.failed} failed`);
      else toast.success(`All ${r.passed} passed`);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setRunning(false);
    }
  };
  const result = (name: string) => run?.results.find((r) => r.name === name);

  return (
    <div className="dd-tests">
      <div className="filters">
        <button className="act primary" disabled={!connected || running || !tests.length} onClick={() => runAll()}>
          {running ? <Spinner /> : <Play size={14} strokeWidth={1.8} />}Run all
        </button>
        {run && <span className={run.failed ? "dd-bad small" : "dd-ok small"}>{run.passed} passed, {run.failed} failed</span>}
        <span className="grow" />
        <span className="dim small mono">{file.data.file}</span>
      </div>
      {!tests.length && <p className="dd-note">No tests yet. Add a step below, or use Add to a test on the test bench.</p>}
      {tests.map((t) => {
        const r = result(t.name);
        return (
          <section key={t.name} className="dd-card dd-test">
            <div className="dd-card-head">
              <h3>{r && (r.ok ? <Check size={14} className="dd-ok" /> : <X size={14} className="dd-bad" />)}{t.name}</h3>
              <span className="grow" />
              <button className="act small" disabled={!connected || running} onClick={() => runAll(t.name)}><Play size={13} strokeWidth={1.8} />Run</button>
              <button className="icon-btn" aria-label={`Delete ${t.name}`} onClick={() => save(tests.filter((x) => x !== t))}><Trash2 size={13} strokeWidth={1.8} /></button>
            </div>
            <ol className="dd-steps">
              {t.steps.map((s, i) => {
                const sr = r?.steps.find((x) => x.index === i);
                return (
                  <li key={i} className={cx(sr && (sr.ok ? "ok" : "bad"), r && !sr && "skipped")}>
                    <span>{stepText(s)}</span>
                    {sr && <span className="dim small">{sr.ok ? `${sr.ms} ms` : sr.detail}</span>}
                    {r && !sr && <span className="dim small">not run</span>}
                    <button className="icon-btn" aria-label="Remove step" onClick={() => save(tests.map((x) => x === t ? { ...x, steps: x.steps.filter((_, j) => j !== i) } : x))}>
                      <X size={12} strokeWidth={1.8} />
                    </button>
                  </li>
                );
              })}
            </ol>
          </section>
        );
      })}
      <AddStep tests={tests} onAdd={async (test, step) => {
        try {
          await devApi.addStep(p.path, test, step);
          file.reload();
          reload();
        } catch (e) {
          toast.error(errText(e));
        }
      }} />
    </div>
  );
}

function AddStep({ tests, onAdd }: { tests: DriverTest[]; onAdd: (test: string, step: TestStep) => void }) {
  const [test, setTest] = useState(tests[0]?.name ?? "Basics");
  const [kind, setKind] = useState<Kind>("send_command");
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const [timeout, setTimeoutS] = useState("5");
  const ms = Math.round(Number(timeout || "5") * 1000);
  const step = (): TestStep | null => {
    if (kind === "delay") return { kind, ms: Number(a) || 0 };
    if (!a.trim()) return null;
    switch (kind) {
      case "send_command": return { kind, command: a.trim(), params: b.trim() ? b.split(",").map((kv) => { const [name, ...v] = kv.split("="); return { name: name.trim(), value: v.join("=").trim() }; }) : [] };
      case "wait_event": return { kind, event: a.trim(), timeout_ms: ms };
      case "wait_variable": return { kind, variable: a.trim(), value: b, timeout_ms: ms };
      default: return { kind: "lua_contains", text: a, timeout_ms: ms };
    }
  };
  const first = { send_command: "Command", wait_event: "Event name", wait_variable: "Variable", lua_contains: "Text", delay: "Milliseconds" }[kind];
  const second = kind === "send_command" ? "Parameters (NAME=value, comma separated)" : kind === "wait_variable" ? "Value" : null;
  return (
    <section className="dd-card dd-add-step">
      <h3>Add a step</h3>
      <div className="dd-form row">
        <label>Test<input value={test} onChange={(e) => setTest(e.target.value)} /></label>
        <label>Step<Select value={kind} onValueChange={setKind} label="Step" options={KINDS} /></label>
        <label>{first}<input value={a} onChange={(e) => setA(e.target.value)} /></label>
        {second && <label>{second}<input value={b} onChange={(e) => setB(e.target.value)} /></label>}
        {kind !== "send_command" && kind !== "delay" && <label>Timeout (s)<input value={timeout} inputMode="decimal" onChange={(e) => setTimeoutS(e.target.value)} /></label>}
      </div>
      <button className="act small" disabled={!test.trim() || !step()} onClick={() => { const s = step(); if (s) { onAdd(test.trim(), s); setA(""); setB(""); } }}>
        <Plus size={13} strokeWidth={1.8} />Add step
      </button>
    </section>
  );
}
