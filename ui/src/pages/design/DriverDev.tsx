import DOMPurify from "dompurify";
import { marked } from "marked";
import { ArrowDownToLine, BookOpen, Bug, CircleDot, Eraser, ExternalLink, GitFork, GitPullRequest, Pause, Play, RefreshCw, Search, Tag, Terminal } from "lucide-react";
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { api, devApi, errText, type DriverDocs, type Events, type ItemDetail, type LuaLine, type PropertyView } from "../../api";
import { Tip } from "../../components/Dialogs";
import { CopyButton, Select, Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { pickDir } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { cx, feedHas, useFollow, useLoad } from "../../lib/ui";

// ---- documentation -------------------------------------------------------------------------

/** `src` as a path inside the package, read from the page at `dir`. */
function packagePath(dir: string, src: string): string {
  const parts = src.startsWith("/") ? [] : dir.split("/").filter(Boolean);
  for (const p of src.split(/[?#]/)[0].split("/")) {
    if (p === "" || p === ".") continue;
    if (p === "..") parts.pop();
    else {
      try { parts.push(decodeURIComponent(p)); } catch { parts.push(p); }
    }
  }
  return parts.join("/");
}

/** The driver's page made safe to show inside the app: no scripts, forms, styles or classes of
 *  its own (they'd restyle the app), pictures from the package as data URLs, and links to other
 *  pages in the package dropped (they lead nowhere here). Web links open in the browser. */
export function docHtml(doc: NonNullable<DriverDocs["documentation"]>): string {
  const raw = doc.format === "markdown"
    ? (marked.parse(doc.content, { async: false, gfm: true }) as string)
    : doc.format === "text"
      ? `<pre>${doc.content.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")}</pre>`
      : doc.content;
  const dir = doc.path.includes("/") ? doc.path.slice(0, doc.path.lastIndexOf("/")) : "";
  const images = new Map(Object.entries(doc.images ?? {}).map(([k, v]) => [k.toLowerCase(), v]));
  const local = (u: string) => !/^[a-z][a-z0-9+.-]*:/i.test(u) && !u.startsWith("//");
  DOMPurify.addHook("afterSanitizeAttributes", (node: Node) => {
    if (!(node instanceof Element)) return;
    if (node.tagName === "IMG") {
      const src = node.getAttribute("src") ?? "";
      if (local(src)) {
        const p = packagePath(dir, src).toLowerCase();
        const data = images.get(p) ?? images.get(`www/${p}`);
        if (data) node.setAttribute("src", data);
        else node.removeAttribute("src");
      }
    }
    if (node.tagName === "A") {
      const href = node.getAttribute("href") ?? "";
      if (href && local(href) && !href.startsWith("#")) node.removeAttribute("href");
    }
  });
  try {
    return DOMPurify.sanitize(raw, {
      FORBID_TAGS: ["style", "link", "meta", "base", "form", "input", "button", "textarea", "select", "iframe", "object", "embed"],
      FORBID_ATTR: ["class", "id", "style"],
    });
  } finally {
    DOMPurify.removeHook("afterSanitizeAttributes");
  }
}

/** The installed driver's own documentation, read from its package, and for a driver from Open
 *  C4 Drivers where to see its code, report a problem and get a release. */
// pdf.js is large: loaded only when a driver's documentation is a PDF.
const PdfView = lazy(() => import("./PdfView"));

export function DocsTab({ d }: { d: ItemDetail }) {
  const docs = useLoad(() => api.driverDocs(d.id), [d.id]);
  const html = useMemo(() => (docs.data?.documentation && docs.data.documentation.format !== "pdf" ? docHtml(docs.data.documentation) : null), [docs.data]);
  if (!docs.data) return docs.error ? <Failure error={docs.error} retry={docs.reload} /> : <Loading what="Reading the driver's documentation" />;
  const { documentation: doc, registry: reg, hint } = docs.data;
  return (
    <div className="doc-tab">
      {reg && (
        <div className="doc-registry">
          <span className="tag on">Open C4 Drivers</span>
          <span className="dim small">{reg.owner}{reg.tag && <> · {reg.tag}</>}</span>
          <span className="grow" />
          {reg.repo_url && <a className="doc-link" href={reg.repo_url}><GitPullRequest size={13} strokeWidth={1.8} />Code and pull requests</a>}
          {reg.issues_url && <a className="doc-link" href={reg.issues_url}><CircleDot size={13} strokeWidth={1.8} />Report a problem</a>}
          {reg.releases_url && <a className="doc-link" href={reg.releases_url}><Tag size={13} strokeWidth={1.8} />Releases</a>}
          <WorkOn id={reg.id} />
        </div>
      )}
      {doc?.format === "pdf" && doc.pdf ? (
        <>
          <div className="doc-source dim small"><BookOpen size={12} strokeWidth={1.8} /><code>{doc.path}</code></div>
          <Suspense fallback={<div className="flow-wait"><Spinner /></div>}><PdfView data={doc.pdf} /></Suspense>
        </>
      ) : doc && html != null ? (
        <>
          <div className="doc-source dim small"><BookOpen size={12} strokeWidth={1.8} /><code>{doc.path}</code>{doc.from_rtf && " (RTF, shown as plain formatted text; its pictures aren't shown)"}</div>
          <div className="md doc-body" dangerouslySetInnerHTML={{ __html: html }} />
        </>
      ) : (
        <div className="placeholder">
          <BookOpen size={22} strokeWidth={1.5} />
          <p>{doc?.format === "pdf" ? <>This driver's documentation is a PDF (<code>{doc.path}</code>) too large to show.</> : hint ?? "This driver has no documentation."}</p>
          {reg?.repo_url && <p className="dim small">Its repository may have more: <a href={reg.repo_url}>{reg.repo_url} <ExternalLink size={11} strokeWidth={1.8} /></a></p>}
        </div>
      )}
    </div>
  );
}

/** Fork and clone an Open C4 Drivers driver to fix it: it becomes one of the Drivers page's
 *  projects. With gh the fork is made under the user's account; with git alone it's a clone. */
function WorkOn({ id }: { id: string }) {
  const [busy, setBusy] = useState(false);
  return (
    <Tip text="Fork it on GitHub and clone it to this computer, to change, test and send back">
      <button className="act small" disabled={busy} onClick={async () => {
        const folder = await pickDir("Where should the copy go?");
        if (!folder) return;
        setBusy(true);
        try {
          const r = await devApi.workOn(id, folder);
          if (r.status === "ready") toast.success("Added to your driver projects", { description: r.note });
          else toast.error(r.message ?? "Couldn't clone it", { description: r.ran?.find((x) => !x.ok)?.output });
        } catch (e) {
          toast.error(errText(e));
        } finally {
          setBusy(false);
        }
      }}>{busy ? <Spinner /> : <GitFork size={13} strokeWidth={1.8} />}Work on this driver</button>
    </Tip>
  );
}

// ---- Lua -----------------------------------------------------------------------------------

/** Lines kept in the window; the backend keeps 500 per device. */
const KEEP = 2000;

/** The driver's debug property: Debug Mode, or Debug Level, or the like. */
export function debugProperty(d: ItemDetail): PropertyView | null {
  const ps = d.properties.filter((p) => /debug/i.test(p.name) && !p.readonly && (p.options?.length ?? 0) >= 2);
  return ps.find((p) => /^debug mode$/i.test(p.name)) ?? ps.find((p) => /^debug/i.test(p.name)) ?? ps[0] ?? null;
}

/** The values the switch flips between: off, and on as the Lua tab needs it (printed). */
export function debugValues(p: PropertyView): { off: string; on: string } | null {
  const opts = p.options ?? [];
  const off = opts.find((o) => /^(off|none|disabled?|false|0)$/i.test(o.trim()));
  if (!off) return null;
  const on = opts.find((o) => /^print$/i.test(o.trim())) ?? opts.find((o) => /^(on|enabled?|true|debug|1)$/i.test(o.trim()))
    ?? opts.find((o) => /print/i.test(o)) ?? opts.find((o) => o !== off);
  return on ? { off, on } : null;
}

const clock = (t: number) => (t ? new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" }) : "");

/** What the driver prints (Composer's Lua tab), its debug switch, and a console that runs Lua in
 *  it. Output is what openComposer saw since it connected; running Lua is approved like a change
 *  on an Approve controller, even from here. */
export function LuaTab({ d, shell }: { d: ItemDetail; shell: Shell }) {
  const [lines, setLines] = useState<LuaLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  const [follow, setFollow] = useState(true);
  const [q, setQ] = useState("");
  const after = useRef<number | undefined>(undefined);
  const held = useRef<LuaLine[]>([]);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  // New lines are read when Director says this driver printed (`pushed`), not on a timer.
  const luaKey = `${shell.director?.id}:${d.id}`;
  const reading = useRef({ busy: false, again: false, of: "" });
  const read = async () => {
    const st = reading.current;
    if (st.of !== luaKey) {
      reading.current = { busy: false, again: false, of: luaKey };
      after.current = undefined;
      held.current = [];
      setLines([]);
      setError(null);
    }
    const me = reading.current;
    if (me.busy) { me.again = true; return; }
    me.busy = true;
    try {
      do {
        me.again = false;
        const r = await api.luaOutput(d.id, after.current);
        if (reading.current !== me) return;
        after.current = r.last_seq;
        setError(null);
        if (r.lines.length) {
          if (pausedRef.current) held.current.push(...r.lines);
          else setLines((l) => trim([...l, ...r.lines]));
        }
      } while (me.again);
    } catch (e) {
      if (reading.current === me) setError(errText(e));
    } finally {
      me.busy = false;
    }
  };
  useFollow(() => void read(), luaKey, [["event-feed", (e: Events["event-feed"]) => feedHas(e, ["output"], (x) => x === d.id)]]);

  useEffect(() => {
    if (!paused && held.current.length) {
      const more = held.current;
      held.current = [];
      setLines((l) => trim([...l, ...more]));
    }
  }, [paused]);

  const needle = q.trim().toLowerCase();
  const shown = useMemo(() => (needle ? lines.filter((l) => l.text.toLowerCase().includes(needle)) : lines), [lines, needle]);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [shown.length, follow]);

  return (
    <div className="lua-tab">
      <DebugSwitch d={d} shell={shell} />
      <div className="lua-bar">
        <span className={cx("sys-live", (paused || error) && "paused", error && "bad")}><i />{error ? "Not reading" : paused ? "Paused" : "Live"}</span>
        <span className="grow" />
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter output" aria-label="Filter output" />
        </span>
        <Tip text={paused ? "Resume" : "Pause (lines are kept)"}><button className={cx("icon-btn", paused && "on")} aria-label={paused ? "Resume" : "Pause"} onClick={() => setPaused(!paused)}>{paused ? <Play size={13} strokeWidth={1.8} /> : <Pause size={13} strokeWidth={1.8} />}</button></Tip>
        <Tip text="Keep the newest line in view"><button className={cx("icon-btn", follow && "on")} aria-pressed={follow} aria-label="Follow" onClick={() => setFollow(!follow)}><ArrowDownToLine size={13} strokeWidth={1.8} /></button></Tip>
        <Tip text="Clear (from this window only)"><button className="icon-btn" aria-label="Clear" onClick={() => { setLines([]); held.current = []; }}><Eraser size={13} strokeWidth={1.8} /></button></Tip>
        <CopyButton text={shown.map((l) => (l.time ? `${clock(l.time)}  ${l.text}` : l.text)).join("\n")} label="Copy" />
      </div>
      {error && <p className="sys-log-error">{error}</p>}
      <div ref={box} className="sys-log-lines wrap mono lua-lines" onWheel={(e) => { if (e.deltaY < 0) setFollow(false); }}>
        {shown.length ? shown.map((l) => (
          <div key={l.seq} className="sys-log-line">{l.time > 0 && <span className="sys-log-ts">{clock(l.time)}</span>}{l.text}</div>
        )) : (
          <p className="dim lua-empty">{lines.length ? "No lines match the filter." : "Nothing printed since openComposer connected. Most drivers print only with their debug property on; turn it on above, then make the driver do something."}</p>
        )}
      </div>
      <div className="sys-log-foot dim small">{shown.length === lines.length ? `${lines.length} lines` : `${shown.length} of ${lines.length} lines`}{paused && held.current.length > 0 && ` · ${held.current.length} waiting`}</div>
      <LuaConsole d={d} shell={shell} />
    </div>
  );
}

function trim(l: LuaLine[]): LuaLine[] {
  return l.length > KEEP ? l.slice(l.length - KEEP) : l;
}

/** The driver's debug property as a switch (and its levels, when it has more than on and off). */
function DebugSwitch({ d, shell }: { d: ItemDetail; shell: Shell }) {
  const p = debugProperty(d);
  const [busy, setBusy] = useState(false);
  if (!p) return <div className="lua-debug dim small"><Bug size={13} strokeWidth={1.8} />This driver has no debug property, so it prints only what it always prints.</div>;
  const vals = debugValues(p);
  const set = async (value: string) => {
    if (value === p.value) return;
    setBusy(true);
    try { await shell.propose([{ op: "set_property", device: d.id, name: p.name, value }], `Set ${p.name} to ${value} to see its Lua output`); }
    finally { setBusy(false); }
  };
  const disabled = !shell.writable || busy;
  return (
    <div className="lua-debug">
      <Bug size={13} strokeWidth={1.8} />
      <b>{p.name}</b>
      {vals && <Switch checked={p.value !== vals.off} disabled={disabled} label={p.name} onCheckedChange={(on) => void set(on ? vals.on : vals.off)} />}
      {(!vals || (p.options?.length ?? 0) > 2) && (
        <Select value={p.value} onValueChange={(v) => void set(v)} disabled={disabled} label={p.name}
                options={(p.options ?? []).map((o) => ({ value: o, label: o }))} />
      )}
      {busy && <Spinner />}
      {!shell.writable && <span className="dim small">read-only</span>}
    </div>
  );
}

/** Lua typed here runs inside the driver (LUA_COMMANDS); what it prints shows above. */
// Lua that may have changed the project (C4:Set…, C4:AddVariable and the like), so the
// console points at Refresh project. Anything else ran in the driver only, as far as we know.
const CHANGES_PROJECT = /\bC4\s*:\s*(Set|Add|Delete|Remove|Update|Rename|Create|Bind|Unbind|Register|Unregister|Persist)/;

function LuaConsole({ d, shell }: { d: ItemDetail; shell: Shell }) {
  const [code, setCode] = useState("");
  const [running, setRunning] = useState(false);
  // After a run: whether it looked like it changed the project. Lua isn't followed by a re-read
  // (that took seconds a line); the user asks for one.
  const [ran, setRan] = useState<null | { changes: boolean }>(null);
  const [refreshing, setRefreshing] = useState(false);
  const asks = shell.director?.mode === "approve";
  const run = async () => {
    if (!code.trim() || running) return;
    setRunning(true);
    try {
      const r = await api.runLua(d.id, code);
      if (r.status !== "sent") toast(r.message);
      else setRan((was) => ({ changes: CHANGES_PROJECT.test(code) || !!was?.changes }));
    } catch (e) {
      toast.error("The Lua didn't run", { description: errText(e) });
    } finally {
      setRunning(false);
    }
  };
  const refresh = async () => {
    setRefreshing(true);
    try {
      await api.refreshProject();
      setRan(null);
    } catch (e) {
      toast.error("The project couldn't be re-read", { description: errText(e) });
    } finally {
      setRefreshing(false);
    }
  };
  return (
    <div className="lua-console">
      <div className="lua-console-head"><Terminal size={13} strokeWidth={1.8} /><b>Run Lua in this driver</b>
        <span className="dim small">{asks ? "Each run waits for your approval: Lua can do anything in the driver." : "Runs at once on this controller."}</span>
      </div>
      <div className="lua-console-row">
        <textarea className="mono" value={code} rows={3} spellCheck={false} placeholder={'print("hello from " .. C4:GetDeviceID())'} aria-label="Lua code"
                  disabled={!shell.writable} onChange={(e) => setCode(e.target.value)}
                  onKeyDown={(e) => { if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); void run(); } }} />
        <Tip text={shell.writable ? "Run (Ctrl or Cmd + Enter)" : `${shell.director?.name ?? "This Director"} is read-only`}>
          <span><button className="act primary" disabled={!shell.writable || running || !code.trim()} onClick={() => void run()}>
            {running ? <Spinner /> : <Play size={13} strokeWidth={1.8} />}{running && asks ? "Waiting" : "Run"}
          </button></span>
        </Tip>
      </div>
      {ran && (
        <div className="lua-refresh small">
          <span className={ran.changes ? "" : "dim"}>{ran.changes ? "This Lua may have changed the project." : "The project isn't re-read after Lua."}</span>
          <Tip text="Re-read the project from Director">
            <button className={cx("act", ran.changes && "primary")} disabled={refreshing} onClick={() => void refresh()}>
              <RefreshCw size={13} strokeWidth={1.8} className={refreshing ? "spinning" : ""} />Refresh project
            </button>
          </Tip>
        </div>
      )}
    </div>
  );
}
