/** A project's build: how it builds, Build and Install on controller, its output as it's
 *  written, and the last package. */

import { Hammer, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { devApi, errText, type BuildPlan, type DriverProject } from "../../api";
import { Spinner } from "../../components/controls";
import { ago, plural, useFollow } from "../../lib/ui";

export function planText(b: BuildPlan): string {
  switch (b.kind) {
    case "make": return b.init ? "Builds with make init, then make package" : "Builds with make package";
    case "command": return `Builds with ${b.command}`;
    case "pack": return "No build of its own: packed by openComposer";
    default: return b.reason;
  }
}

/** The project's build output, read as the backend says it grows (`build-log`). */
export function useBuildLog(path: string) {
  const [lines, setLines] = useState<{ seq: number; text: string }[]>([]);
  const [running, setRunning] = useState(false);
  const last = useRef(0);
  const [tick, setTick] = useState(0);
  useEffect(() => { last.current = 0; setLines([]); }, [path]);
  const reading = useRef({ busy: false, again: false });
  const read = async () => {
    const me = reading.current;
    if (me.busy) { me.again = true; return; }
    me.busy = true;
    try {
      do {
        me.again = false;
        const r = await devApi.buildLog(path, last.current || undefined);
        // A new run starts the log again: its first line is numbered after the old ones, but
        // the old ones are gone, so start from what the backend has.
        if (r.lines.length && last.current && r.lines[0].seq > last.current + 1) setLines(r.lines);
        else if (r.lines.length) setLines((l) => [...l, ...r.lines].slice(-2000));
        last.current = r.last_seq;
        setRunning(r.running);
      } while (me.again);
    } catch {
      // The project went away; nothing to follow.
    } finally {
      me.busy = false;
    }
  };
  // Paths are compared as the backend spells them; a build is rare enough that any project's
  // log growing is reason to look.
  useFollow(() => void read(), `${path}:${tick}`, [["build-log"]]);
  return { lines, running, follow: () => setTick((t) => t + 1) };
}

export function BuildTab({ p, connected, reload }: { p: DriverProject; connected: boolean; reload: () => void }) {
  const log = useBuildLog(p.path);
  const [building, setBuilding] = useState(false);
  const [command, setCommand] = useState(p.build_command ?? "");
  const [filename, setFilename] = useState(p.filename ?? "");
  const out = useRef<HTMLPreElement>(null);
  useEffect(() => { out.current?.scrollTo({ top: out.current.scrollHeight }); }, [log.lines.length]);
  const b = p.last_build;

  const build = async () => {
    setBuilding(true);
    try {
      const r = await devApi.build(p.path);
      if (r.build.ok) toast.success(`Built ${r.build.filename}`, { description: r.build.version ? `Version ${r.build.version}` : undefined });
      else toast.error("The build failed", { description: r.build.message });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBuilding(false);
      log.follow();
      reload();
    }
  };
  const saveSettings = async () => {
    try {
      await devApi.addProject(p.path, { build_command: command, filename });
      toast.success("Saved");
      reload();
    } catch (e) {
      toast.error(errText(e));
    }
  };

  return (
    <div className="dd-build">
      <div className="filters">
        <button className="act primary" disabled={building || log.running} onClick={build}>
          {building ? <Spinner /> : <Hammer size={14} strokeWidth={1.8} />}Build
        </button>
        <PushButton p={p} disabled={!connected || building} onDone={() => { log.follow(); reload(); }} />
        <span className="dim small">{planText(p.build)}</span>
        <span className="grow" />
        {b && (
          <span className={b.ok ? "dd-ok small" : "dd-bad small"}>
            {b.ok ? `Built ${b.filename}${b.version ? ` ${b.version}` : ""}, ${plural(b.files.length, "file")}, ${ago(b.finished)}` : `Last build failed ${ago(b.finished)}`}
          </span>
        )}
      </div>
      {!connected && <p className="dd-note">Connect to a controller to install the driver or reload it.</p>}
      {p.devices && p.devices.length > 0 && (
        <p className="dd-note">Running on {p.devices.map((d) => d.name).join(", ")}. Pushing moves {p.devices.length === 1 ? "it" : "them"} onto the new build and reloads the driver.</p>
      )}
      <pre ref={out} className="dd-log mono" aria-label="Build output" aria-live="polite">
        {log.lines.length ? log.lines.map((l) => l.text).join("\n") : "Build output shows here."}
      </pre>
      <details className="dd-settings">
        <summary>Build settings</summary>
        <label>Build command<input value={command} placeholder="Empty: the project's make package, or openComposer's packager" onChange={(e) => setCommand(e.target.value)} /></label>
        <label>Driver file name<input value={filename} placeholder="Empty: the built package's name" onChange={(e) => setFilename(e.target.value)} /></label>
        <p className="dim small">openComposer's packager makes a plain, unencrypted .c4z with driver.xml at the top; encrypted drivers aren't supported. A <code>.c4zignore</code> file leaves more files out.</p>
        <button className="act small" onClick={saveSettings}>Save settings</button>
      </details>
    </div>
  );
}

/** Build and put the driver on the controller: installs it, or reloads the devices running it. */
export function PushButton({ p, disabled, onDone }: { p: DriverProject; disabled?: boolean; onDone?: () => void }) {
  const [busy, setBusy] = useState(false);
  const installed = !!p.devices?.length;
  return (
    <button className="act" disabled={disabled || busy} onClick={async () => {
      setBusy(true);
      try {
        const r = await devApi.push(p.path);
        if (r.status === "build_failed") toast.error("The build failed", { description: r.build.message });
        else if (r.status === "applied") toast.success(r.action === "update" ? `Reloaded ${r.devices?.length ?? 0} device(s) on the new build` : `Installed ${r.filename}`);
        else toast(`Push ${r.status}`);
      } catch (e) {
        toast.error(errText(e));
      } finally {
        setBusy(false);
        onDone?.();
      }
    }}>
      {busy ? <Spinner /> : <Upload size={14} strokeWidth={1.8} />}{installed ? "Push and reload" : "Install on controller"}
    </button>
  );
}
