import { FitAddon } from "@xterm/addon-fit";
import { Terminal as XTerm, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { ClipboardPaste, Copy, Plus, RotateCcw, ShieldAlert, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, type TerminalExitEvent, type TerminalOutputEvent } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Spinner } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, useBackendEvent } from "../../lib/ui";

const CONFIRM = "CONFIRM_ROOT_SHELL:";

interface Tab {
  key: number;
  title: string;
}

/** Root shells on the controller, over openComposer's own SSH key from the takeover. This
 *  terminal is the user's own; the activity log notes when each opens and closes, never what's
 *  typed. */
export function TerminalTab({ shell }: { shell: Shell }) {
  const [tabs, setTabs] = useState<Tab[]>([{ key: 1, title: "Shell 1" }]);
  const [active, setActive] = useState(1);
  const next = useRef(2);
  const add = () => {
    const key = next.current++;
    setTabs((t) => [...t, { key, title: `Shell ${key}` }]);
    setActive(key);
  };
  const close = (key: number) => {
    setTabs((t) => {
      const left = t.filter((x) => x.key !== key);
      if (active === key && left.length) setActive(left[left.length - 1].key);
      return left;
    });
  };

  return (
    <div className="sys-term">
      <div className="sys-term-tabs" role="tablist" aria-label="Terminals">
        {tabs.map((t) => (
          <div key={t.key} className={cx("sys-term-tab", t.key === active && "on")}>
            <button role="tab" aria-selected={t.key === active} onClick={() => setActive(t.key)}>{t.title}</button>
            <Tip text="Close this shell"><button className="icon-btn" aria-label={`Close ${t.title}`} onClick={() => close(t.key)}><X size={12} strokeWidth={1.8} /></button></Tip>
          </div>
        ))}
        <Tip text="Open another shell"><button className="icon-btn" aria-label="Open another shell" onClick={add}><Plus size={13} strokeWidth={1.8} /></button></Tip>
      </div>
      {tabs.length === 0 && <div className="sys-pad dim">No shells open. <button className="link" onClick={add}>Open one</button></div>}
      {tabs.map((t) => <Session key={t.key} shell={shell} shown={t.key === active} />)}
    </div>
  );
}

/** The terminal's colours from the app's own tokens, so it follows light and dark. */
export function themeFromPage(): ITheme {
  const css = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  const dark = document.documentElement.dataset.theme === "dark";
  return {
    background: v("--field", dark ? "#16171b" : "#ffffff"),
    foreground: v("--text", dark ? "#e7e9ee" : "#1d2129"),
    cursor: v("--accent", "#2563eb"),
    cursorAccent: v("--field", "#ffffff"),
    selectionBackground: v("--sel", dark ? "#2a4d80" : "#dbe6fb"),
    selectionForeground: v("--sel-fg", dark ? "#ffffff" : "#0f1729"),
    black: dark ? "#3a3f4a" : "#1d2129",
    red: v("--bad", "#d1242f"),
    green: v("--on", "#17803d"),
    yellow: v("--warn", "#b45309"),
    blue: v("--accent-text", "#1e55c4"),
    magenta: dark ? "#d7b4ff" : "#7b3fc4",
    cyan: dark ? "#7fd6e0" : "#0e7490",
    white: dark ? "#e7e9ee" : "#5f6675",
    brightBlack: v("--dim", "#5f6675"),
    brightRed: v("--bad", "#d1242f"),
    brightGreen: v("--on", "#17803d"),
    brightYellow: v("--warn", "#b45309"),
    brightBlue: v("--accent", "#2563eb"),
    brightMagenta: dark ? "#e4ccff" : "#8b5cf6",
    brightCyan: dark ? "#a5e8ef" : "#0891b2",
    brightWhite: dark ? "#ffffff" : "#1d2129",
  };
}

export function decode(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

type State = { phase: "opening" } | { phase: "live"; id: number; director: string; host: string } | { phase: "ended"; message: string } | { phase: "failed"; error: string };

function Session({ shell, shown }: { shell: Shell; shown: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const term = useRef<XTerm | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const id = useRef<number | null>(null);
  const [state, setState] = useState<State>({ phase: "opening" });
  const pending = useRef("");
  const sending = useRef(false);
  const flush = useCallback(async () => {
    if (sending.current) return;
    sending.current = true;
    try {
      while (pending.current && id.current != null) {
        const data = pending.current;
        pending.current = "";
        await api.terminalInput(id.current, data).catch(() => {});
      }
    } finally {
      sending.current = false;
    }
  }, []);
  const [attempt, setAttempt] = useState(0);
  const dialog = useDialog();

  // The terminal itself, once.
  useEffect(() => {
    const t = new XTerm({
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono").trim() || "Menlo, monospace",
      fontSize: 12.5, lineHeight: 1.15, cursorBlink: true, scrollback: 5000, theme: themeFromPage(), allowProposedApi: false,
    });
    const f = new FitAddon();
    t.loadAddon(f);
    t.open(box.current!);
    term.current = t;
    fit.current = f;
    // One send at a time, in order: separate calls could arrive out of order.
    const typed = t.onData((d) => { pending.current += d; void flush(); });
    const resized = t.onResize(({ cols, rows }) => { if (id.current != null) void api.terminalResize(id.current, cols, rows).catch(() => {}); });
    // Follow the app's light and dark.
    const watch = new MutationObserver(() => { t.options.theme = themeFromPage(); });
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "style"] });
    const ro = new ResizeObserver(() => { if (box.current?.offsetParent) { try { f.fit(); } catch { /* hidden */ } } });
    ro.observe(box.current!);
    return () => { typed.dispose(); resized.dispose(); watch.disconnect(); ro.disconnect(); t.dispose(); term.current = null; };
  }, []);

  // A shell for it: asked again on Reconnect.
  useEffect(() => {
    let gone = false;
    const t = term.current!;
    try { fit.current?.fit(); } catch { /* hidden */ }
    setState({ phase: "opening" });
    const open = async () => {
      try {
        return await api.terminalOpen(t.cols, t.rows, false);
      } catch (e) {
        const msg = errText(e);
        if (!msg.startsWith(CONFIRM)) throw e;
        const ok = await dialog.confirm({ title: "Open a root shell?", description: msg.slice(CONFIRM.length).trim(), confirmLabel: "Open the shell", danger: true });
        if (!ok) throw "You didn't open the shell. Reconnect to be asked again.";
        return api.terminalOpen(t.cols, t.rows, true);
      }
    };
    open().then((o) => {
      if (gone) { void api.terminalClose(o.id); return; }
      id.current = o.id;
      setState({ phase: "live", ...o });
      t.focus();
    }, (e) => { if (!gone) setState({ phase: "failed", error: errText(e) }); });
    return () => {
      gone = true;
      if (id.current != null) void api.terminalClose(id.current);
      id.current = null;
    };
  }, [attempt, dialog, shell.director?.id]);

  useEffect(() => {
    if (shown) {
      requestAnimationFrame(() => { try { fit.current?.fit(); } catch { /* hidden */ } term.current?.focus(); });
    }
  }, [shown]);

  useBackendEvent("terminal-output", (e: TerminalOutputEvent) => {
    if (e.id === id.current) term.current?.write(decode(e.data));
  });
  useBackendEvent("terminal-exit", (e: TerminalExitEvent) => {
    if (e.id !== id.current) return;
    id.current = null;
    const message = e.error ? `The connection dropped: ${e.error}` : e.code != null ? `The shell ended (exit ${e.code}).` : "The shell ended.";
    term.current?.write(`\r\n\x1b[2m[${message}]\x1b[0m\r\n`);
    setState({ phase: "ended", message });
  });

  const copy = useCallback(() => {
    const text = term.current?.getSelection();
    if (text) void navigator.clipboard.writeText(text);
    term.current?.focus();
  }, []);
  const paste = useCallback(async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (text) term.current?.paste(text);
    } catch { /* no clipboard access */ }
    term.current?.focus();
  }, []);

  return (
    <div className="sys-term-session" hidden={!shown}>
      <div className={cx("sys-term-banner", state.phase === "live" && "live")}>
        <ShieldAlert size={14} strokeWidth={1.8} />
        {state.phase === "live" ? <p className="sys-term-text">Root shell on <b>{state.director}</b> (<span className="mono">{state.host}</span>). What you type runs at once, without approvals or undo.</p>
          : state.phase === "opening" ? <span><Spinner /> Opening a root shell on {shell.director?.name ?? "the controller"}…</span>
          : state.phase === "ended" ? <span>{state.message}</span>
          : <span>No shell</span>}
        <span className="grow" />
        <Tip text="Copy the selection"><button className="icon-btn" aria-label="Copy the selection" onClick={copy}><Copy size={13} strokeWidth={1.8} /></button></Tip>
        <Tip text="Paste"><button className="icon-btn" aria-label="Paste" onClick={() => void paste()} disabled={state.phase !== "live"}><ClipboardPaste size={13} strokeWidth={1.8} /></button></Tip>
        {(state.phase === "ended" || state.phase === "failed") && (
          <button className="act small" onClick={() => setAttempt((n) => n + 1)}><RotateCcw size={13} strokeWidth={1.8} />Reconnect</button>
        )}
      </div>
      {state.phase === "failed" && <div className="sys-term-error"><b>The shell didn't open.</b> {state.error}</div>}
      <div ref={box} className="sys-term-screen" onClick={() => term.current?.focus()} />
    </div>
  );
}
