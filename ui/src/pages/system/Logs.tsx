import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDownToLine, Eraser, FileText, Pause, Play, Search, SlidersHorizontal, WrapText } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type ControllerLogEvent, type SysLogs } from "../../api";
import { Tip } from "../../components/Dialogs";
import { CopyButton, Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useBackendEvent, useLoad } from "../../lib/ui";

/** Lines kept per log; older ones drop off the top. */
const KEEP = 5000;

type Level = "error" | "warn" | "info" | "debug" | "trace" | null;

/** The level a line was logged at, from the word the controller's logs put after the source. */
function levelOf(line: string): Level {
  const m = /\b(FATAL|EMERG|ALERT|CRIT|ERROR|WARN|WARNING|NOTICE|INFO|DEBUG|TRACE)\b/.exec(line.slice(0, 160));
  if (!m) return null;
  switch (m[1]) {
    case "FATAL": case "EMERG": case "ALERT": case "CRIT": case "ERROR": return "error";
    case "WARN": case "WARNING": return "warn";
    case "NOTICE": case "INFO": return "info";
    case "DEBUG": return "debug";
    default: return "trace";
  }
}

/** A short name for a log file: `director` for `/var/log/debug/director.log`. */
const short = (f: string) => f.split("/").pop()?.replace(/\.log$/, "") ?? f;

/** The controller's log files, followed as they're written, and its log levels. Lines stay in
 *  this window only; nothing here reaches an assistant. */
export function Logs({ shell }: { shell: Shell }) {
  const logs = useLoad(() => api.systemLogs(), [shell.director?.id, shell.rev]);
  const [file, setFile] = useState<string | null>(null);
  const [levels, setLevels] = useState(false);

  if (!logs.data) return logs.error ? <Failure error={logs.error} retry={logs.reload} /> : <Loading what="Listing the controller's logs" />;
  const files = logs.data.files;
  const chosen = file ?? files.find((f) => f.endsWith("/director.log")) ?? files[0] ?? null;

  return (
    <div className="sys-logs">
      <aside className="sys-log-files">
        <div className="sys-log-files-head"><FileText size={13} strokeWidth={1.8} />Log files<span className="grow" />
          <Tip text="Log levels"><button className={cx("icon-btn", levels && "on")} aria-pressed={levels} aria-label="Log levels" onClick={() => setLevels(!levels)}><SlidersHorizontal size={13} strokeWidth={1.8} /></button></Tip>
        </div>
        <ul>
          {files.map((f) => (
            <li key={f}><button className={cx(f === chosen && !levels && "on")} onClick={() => { setFile(f); setLevels(false); }} title={f}>{short(f)}</button></li>
          ))}
        </ul>
      </aside>
      <div className="sys-log-main">
        {levels ? <LogLevels logs={logs.data} shell={shell} onChanged={logs.reload} />
          : chosen ? <Viewer key={chosen} file={chosen} />
          : <p className="dim sys-pad">The controller lists no log files.</p>}
      </div>
    </div>
  );
}

function Viewer({ file }: { file: string }) {
  const [lines, setLines] = useState<string[]>([]);
  const [state, setState] = useState<"starting" | "live" | "ended">("starting");
  const [error, setError] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  const [follow, setFollow] = useState(true);
  const [wrap, setWrap] = useState(false);
  const [q, setQ] = useState("");
  const [only, setOnly] = useState<NonNullable<Level> | "all">("all");
  const id = useRef<number | null>(null);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  const held = useRef<string[]>([]);

  useEffect(() => {
    let gone = false;
    setLines([]); setError(null); setState("starting");
    api.logStart(file).then((n) => {
      if (gone) void api.logStop(n);
      else { id.current = n; setState("live"); }
    }, (e) => { setError(errText(e)); setState("ended"); });
    return () => {
      gone = true;
      if (id.current != null) void api.logStop(id.current);
      id.current = null;
    };
  }, [file]);

  useBackendEvent("controller-log", (e: ControllerLogEvent) => {
    if (e.id !== id.current) return;
    if (e.lines.length) {
      if (pausedRef.current) held.current.push(...e.lines);
      else setLines((l) => trim([...l, ...e.lines]));
    }
    if (e.ended) { setState("ended"); if (e.error) setError(e.error); }
  });

  // Lines that came in while paused join when it resumes.
  useEffect(() => {
    if (!paused && held.current.length) {
      const more = held.current;
      held.current = [];
      setLines((l) => trim([...l, ...more]));
    }
  }, [paused]);

  const needle = q.trim().toLowerCase();
  const shown = useMemo(() => lines.filter((l) => (only === "all" || levelOf(l) === only) && (!needle || l.toLowerCase().includes(needle))), [lines, only, needle]);
  const box = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: shown.length, getScrollElement: () => box.current, estimateSize: () => 19, overscan: 30 });
  useEffect(() => {
    if (follow && shown.length) v.scrollToIndex(shown.length - 1, { align: "end" });
  }, [shown.length, follow, v]);
  const counts = useMemo(() => {
    const c = { error: 0, warn: 0 };
    for (const l of lines) { const lv = levelOf(l); if (lv === "error") c.error++; else if (lv === "warn") c.warn++; }
    return c;
  }, [lines]);

  return (
    <div className="sys-viewer">
      <div className="sys-toolbar">
        <span className={cx("sys-live", state !== "live" && "paused", error && "bad")}><i />{state === "starting" ? "Connecting" : state === "live" ? (paused ? "Paused" : "Live") : "Ended"}</span>
        <b className="mono small sys-file" title={file}>{file}</b>
        <span className="grow" />
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter lines" aria-label="Filter lines" />
        </span>
        <Select<NonNullable<Level> | "all"> label="Level" value={only} onValueChange={setOnly} options={[
          { value: "all", label: "All levels" }, { value: "error", label: `Errors (${counts.error})` }, { value: "warn", label: `Warnings (${counts.warn})` },
          { value: "info", label: "Info" }, { value: "debug", label: "Debug" }, { value: "trace", label: "Trace" },
        ]} />
        <Tip text={paused ? "Resume" : "Pause (lines are kept)"}><button className={cx("icon-btn", paused && "on")} aria-label={paused ? "Resume" : "Pause"} onClick={() => setPaused(!paused)}>{paused ? <Play size={13} strokeWidth={1.8} /> : <Pause size={13} strokeWidth={1.8} />}</button></Tip>
        <Tip text="Keep the newest line in view"><button className={cx("icon-btn", follow && "on")} aria-pressed={follow} aria-label="Follow" onClick={() => setFollow(!follow)}><ArrowDownToLine size={13} strokeWidth={1.8} /></button></Tip>
        <Tip text="Wrap long lines"><button className={cx("icon-btn", wrap && "on")} aria-pressed={wrap} aria-label="Wrap lines" onClick={() => setWrap(!wrap)}><WrapText size={13} strokeWidth={1.8} /></button></Tip>
        <Tip text="Clear"><button className="icon-btn" aria-label="Clear" onClick={() => { setLines([]); held.current = []; }}><Eraser size={13} strokeWidth={1.8} /></button></Tip>
        <CopyButton text={shown.join("\n")} label="Copy" />
      </div>
      {error && <p className="sys-log-error">{error}</p>}
      <div ref={box} className={cx("sys-log-lines mono", wrap && "wrap")} onWheel={(e) => { if (e.deltaY < 0) setFollow(false); }}>
        {state === "starting" && !lines.length ? <div className="sys-pad dim"><Spinner /> Waiting for the first lines…</div> : null}
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((r) => {
            const l = shown[r.index];
            return (
              <div key={r.key} data-index={r.index} ref={v.measureElement} className={cx("sys-log-line", levelOf(l))}
                   style={{ position: "absolute", top: 0, left: 0, right: 0, transform: `translateY(${r.start}px)` }}>
                <Line text={l} needle={needle} />
              </div>
            );
          })}
        </div>
      </div>
      <div className="sys-log-foot dim small">{shown.length === lines.length ? `${lines.length} lines` : `${shown.length} of ${lines.length} lines`}{lines.length >= KEEP && ` · keeping the newest ${KEEP}`}{paused && held.current.length > 0 && ` · ${held.current.length} waiting`}</div>
    </div>
  );
}

function trim(l: string[]): string[] {
  return l.length > KEEP ? l.slice(l.length - KEEP) : l;
}

/** A line with its timestamp dimmed and the filter text marked. */
function Line({ text, needle }: { text: string; needle: string }) {
  const ts = /^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(\.\d+)?( [+-]\d{4})?/.exec(text);
  const head = ts ? ts[0] : "";
  const rest = text.slice(head.length);
  return (
    <>
      {head && <span className="sys-log-ts">{head.slice(11, 23)}</span>}
      {needle ? mark(rest, needle) : rest}
    </>
  );
}

function mark(text: string, needle: string): React.ReactNode {
  const out: React.ReactNode[] = [];
  const low = text.toLowerCase();
  let at = 0;
  for (let i = low.indexOf(needle); i >= 0 && out.length < 40; i = low.indexOf(needle, at)) {
    out.push(text.slice(at, i), <mark key={i}>{text.slice(i, i + needle.length)}</mark>);
    at = i + needle.length;
  }
  out.push(text.slice(at));
  return out;
}

/** Each logger's level, as the controller's Logging settings show them; changing one is an
 *  approved change that takes effect at once. */
function LogLevels({ logs, shell, onChanged }: { logs: SysLogs; shell: Shell; onChanged: () => void }) {
  const [q, setQ] = useState("");
  const needle = q.trim().toLowerCase();
  // One row per name: a name with several rows (syslog and program) is set as one.
  const rows = useMemo(() => {
    const by = new Map<string, SysLogs["loggers"]>();
    for (const l of logs.loggers) by.set(l.logger, [...(by.get(l.logger) ?? []), l]);
    return [...by.entries()].filter(([n]) => !needle || n.toLowerCase().includes(needle));
  }, [logs, needle]);
  const set = async (logger: string, level: string) => {
    await shell.settle(api.setLogLevel(logger, level));
    onChanged();
  };
  return (
    <div className="sys-levels">
      <div className="sys-toolbar">
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a logger" aria-label="Find a logger" />
        </span>
        <span className="grow" />
        <span className="dim small">Trace and debug fill the log fast; set them back when you're done.</span>
      </div>
      <div className="sys-level-list">
        {rows.map(([name, rs]) => {
          const main = rs.find((r) => r.type === "program") ?? rs[0];
          return (
            <div key={name} className="sys-level">
              <div className="sys-level-name"><b>{name}</b><span className="dim small">{rs.map((r) => r.type).join(" · ")}{rs.some((r) => r.destination.startsWith("/")) && ` · ${short(rs.find((r) => r.destination.startsWith("/"))!.destination)}`}</span></div>
              <span className={cx("sys-level-pill", levelOf(main.level.toUpperCase()) ?? "default", main.status === "defaulted" && "defaulted")}>{main.level}{main.status === "defaulted" && " (default)"}</span>
              {shell.writable && (
                <Select label={`Level for ${name}`} value={main.status === "defaulted" ? "default" : main.level}
                        options={logs.levels.map((l) => ({ value: l, label: l }))} onValueChange={(l) => void set(name, l)} />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
