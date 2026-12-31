import { FitAddon } from "@xterm/addon-fit";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { ClipboardPaste, Copy, Plus, RotateCcw, SquareTerminal, Trash2, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, type LanLogin, type LanOpenArgs, type LanOpened, type LanProtocol, type TerminalExitEvent, type TerminalOutputEvent } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { Select, Spinner, Switch } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, useBackendEvent, useLoad } from "../../lib/ui";
import { decode, themeFromPage } from "../system/Terminal";

const CONFIRM = "CONFIRM_ROOT_SHELL:";
const UNKNOWN = "HOST_KEY_UNKNOWN:";
const CHANGED = "HOST_KEY_CHANGED:";
const NEEDS_LOGIN = "NEEDS_LOGIN:";

interface Tab {
  /** One tab per device: protocol, host and port. */
  key: string;
  title: string;
  args: LanOpenArgs;
}

const tabKey = (a: LanOpenArgs) => `${a.protocol}:${a.host.trim().toLowerCase()}:${a.port ?? (a.protocol === "ssh" ? 22 : 23)}`;

/** Terminals to devices on the LAN, over SSH or, where a device only offers it, telnet. A
 *  site's controller follows the controller terminal's rules. Logins are typed here and kept
 *  only when asked, the password in this computer's keyring. */
export function LanTerminal({ shell }: { shell: Shell }) {
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState<string | null>(null);
  const [prefill, setPrefill] = useState<Partial<LanOpenArgs> | null>(null);

  const connect = (args: LanOpenArgs) => {
    const key = tabKey(args);
    const title = args.protocol === "telnet" ? `${args.host} (telnet)` : args.user ? `${args.user}@${args.host}` : args.host;
    setTabs((t) => (t.some((x) => x.key === key) ? t.map((x) => (x.key === key ? { ...x, args } : x)) : [...t, { key, title, args }]));
    setActive(key);
  };
  const close = (key: string) => {
    setTabs((t) => {
      const left = t.filter((x) => x.key !== key);
      if (active === key) setActive(left.length ? left[left.length - 1].key : null);
      return left;
    });
  };
  const editLogin = (args: LanOpenArgs) => { setPrefill({ ...args, password: null }); setActive(null); };

  return (
    <div className="sys-term">
      <div className="sys-term-tabs" role="tablist" aria-label="Terminals">
        {tabs.map((t) => (
          <div key={t.key} className={cx("sys-term-tab", t.key === active && "on")}>
            <button role="tab" aria-selected={t.key === active} onClick={() => setActive(t.key)}>{t.title}</button>
            <Tip text="Close this terminal"><button className="icon-btn" aria-label={`Close ${t.title}`} onClick={() => close(t.key)}><X size={12} strokeWidth={1.8} /></button></Tip>
          </div>
        ))}
        <div className={cx("sys-term-tab", active === null && "on")}>
          <button role="tab" aria-selected={active === null} onClick={() => setActive(null)}><Plus size={12} strokeWidth={1.8} /> Connect</button>
        </div>
      </div>
      {active === null && <ConnectForm shell={shell} prefill={prefill} onConnect={(a) => { setPrefill(null); connect(a); }} />}
      {tabs.map((t) => <Session key={t.key} tab={t} shown={t.key === active} onEditLogin={() => editLogin(t.args)} />)}
    </div>
  );
}

function ConnectForm({ shell, prefill, onConnect }: { shell: Shell; prefill: Partial<LanOpenArgs> | null; onConnect: (a: LanOpenArgs) => void }) {
  const [host, setHost] = useState(prefill?.host ?? "");
  const [protocol, setProtocol] = useState<LanProtocol>(prefill?.protocol ?? "ssh");
  const [port, setPort] = useState(prefill?.port ? String(prefill.port) : "");
  const [user, setUser] = useState(prefill?.user ?? "");
  const [password, setPassword] = useState("");
  const [save, setSave] = useState(false);
  const saved = useLoad(() => api.lanLogins(), []);
  const controllers = shell.status.config.directors.map((d) => d.host.replace(/:\d+$/, ""));
  const isController = controllers.some((c) => c.toLowerCase() === host.trim().toLowerCase());

  const submit = (e?: React.FormEvent) => {
    e?.preventDefault();
    const p = port.trim() ? Number(port) : null;
    if (!host.trim()) return toast.error("Enter the device's address");
    if (p != null && (!Number.isInteger(p) || p < 1 || p > 65535)) return toast.error("The port is a whole number from 1 to 65535");
    onConnect({ host: host.trim(), port: p, protocol, user: user.trim() || null, password: password || null, save, accept_host_key: null, confirmed: false });
  };
  const connectSaved = (l: LanLogin) => onConnect({ host: l.host, port: l.port, protocol: l.protocol, user: l.user || null, password: null, save: false, accept_host_key: null, confirmed: false });
  const forget = async (l: LanLogin) => {
    try { await api.forgetLanLogin(l); saved.reload(); } catch (e) { toast.error(errText(e)); }
  };

  return (
    <div className="lt-connect">
      <form className="kv lt-form" onSubmit={submit}>
        <label className="k" htmlFor="lt-host">Device</label>
        <input id="lt-host" className="mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.40 or switch.local" autoFocus spellCheck={false} />
        <span className="k">Protocol</span>
        <span className="row" style={{ gap: 8 }}>
          <Select value={protocol} onValueChange={setProtocol} label="Protocol" options={[{ value: "ssh", label: "SSH" }, { value: "telnet", label: "Telnet" }]} />
          <label className="tool-label" htmlFor="lt-port">Port</label>
          <input id="lt-port" className="mono lt-port" value={port} onChange={(e) => setPort(e.target.value)} placeholder={protocol === "ssh" ? "22" : "23"} />
        </span>
        {isController ? (
          <>
            <span />
            <p className="hint flush">This is a site's controller: it opens as root with openComposer's own key, as System › Terminal does, so no login is asked for.</p>
          </>
        ) : protocol === "ssh" ? (
          <>
            <label className="k" htmlFor="lt-user">User</label>
            <input id="lt-user" className="mono" value={user} onChange={(e) => setUser(e.target.value)} autoComplete="off" spellCheck={false} />
            <label className="k" htmlFor="lt-pass">Password</label>
            <input id="lt-pass" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" placeholder="Leave empty to use a saved one" />
            <span />
            <label className="inline-switch"><Switch checked={save} onCheckedChange={setSave} label="Save this login" />Save this login, the password in this computer's keyring</label>
          </>
        ) : (
          <>
            <span />
            <p className="hint flush">Telnet sends everything, passwords included, unencrypted. The device asks for its login on screen.</p>
            <span />
            <label className="inline-switch"><Switch checked={save} onCheckedChange={setSave} label="Remember this device" />Remember this device</label>
          </>
        )}
        <span />
        <span><button type="submit" className="act primary"><SquareTerminal size={14} strokeWidth={1.8} />Connect</button></span>
      </form>
      <p className="hint flush">The first time a device is reached over SSH, its key is shown to accept; a key that changes later is refused until you forget the old one. Nothing typed in a terminal is logged.</p>

      <h3 className="h">Saved logins <span className="n">{saved.data?.logins.length ?? 0}</span></h3>
      {saved.data?.logins.length ? (
        <table className="grid-table">
          <thead><tr><th>Device</th><th>Protocol</th><th>User</th><th /></tr></thead>
          <tbody>
            {saved.data.logins.map((l) => (
              <tr key={`${l.protocol}-${l.host}-${l.port}-${l.user}`}>
                <td className="mono">{l.host}{l.port !== (l.protocol === "ssh" ? 22 : 23) && `:${l.port}`}</td>
                <td>{l.protocol === "ssh" ? "SSH" : "Telnet"}</td>
                <td className="mono">{l.user || <span className="dim">asked on screen</span>}</td>
                <td className="right nowrap">
                  <button className="act small" onClick={() => connectSaved(l)}><SquareTerminal size={13} strokeWidth={1.8} />Connect</button>
                  <Tip text="Forget this login and its saved password"><button className="act small quiet" onClick={() => void forget(l)}><Trash2 size={13} strokeWidth={1.8} />Forget</button></Tip>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : <p className="empty">None saved. Turn on “Save this login” when you connect.</p>}
    </div>
  );
}

type State = { phase: "opening" } | { phase: "live"; opened: LanOpened } | { phase: "ended"; message: string } | { phase: "failed"; error: string; login: boolean };

interface KeyInfo { host: string; port: number; algorithm: string; fingerprint: string; previous?: string }

function Session({ tab, shown, onEditLogin }: { tab: Tab; shown: boolean; onEditLogin: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const term = useRef<XTerm | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const id = useRef<number | null>(null);
  const [state, setState] = useState<State>({ phase: "opening" });
  const [attempt, setAttempt] = useState(0);
  const pending = useRef("");
  const sending = useRef(false);
  const dialog = useDialog();

  const flush = useCallback(async () => {
    if (sending.current) return;
    sending.current = true;
    try {
      while (pending.current && id.current != null) {
        const data = pending.current;
        pending.current = "";
        await api.lanInput(id.current, data).catch(() => {});
      }
    } finally {
      sending.current = false;
    }
  }, []);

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
    const typed = t.onData((d) => { pending.current += d; void flush(); });
    const resized = t.onResize(({ cols, rows }) => { if (id.current != null) void api.lanResize(id.current, cols, rows).catch(() => {}); });
    const watch = new MutationObserver(() => { t.options.theme = themeFromPage(); });
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "style"] });
    const ro = new ResizeObserver(() => { if (box.current?.offsetParent) { try { f.fit(); } catch { /* hidden */ } } });
    ro.observe(box.current!);
    return () => { typed.dispose(); resized.dispose(); watch.disconnect(); ro.disconnect(); t.dispose(); term.current = null; };
  }, [flush]);

  // Connect, asking about host keys and the controller warning as they come up.
  useEffect(() => {
    let gone = false;
    const t = term.current!;
    try { fit.current?.fit(); } catch { /* hidden */ }
    setState({ phase: "opening" });
    const open = async (args: LanOpenArgs): Promise<LanOpened> => {
      try {
        return await api.lanOpen(args, t.cols, t.rows);
      } catch (e) {
        const msg = errText(e);
        if (msg.startsWith(UNKNOWN)) {
          const k = JSON.parse(msg.slice(UNKNOWN.length)) as KeyInfo;
          const ok = await dialog.confirm({ title: `Trust ${k.host}?`, confirmLabel: "Trust and connect",
            description: `This is the first connection to ${k.host}:${k.port} from openComposer. Its ${k.algorithm} key's fingerprint is ${k.fingerprint}. If you can, check it against the device's own; once trusted, a different key is refused.` });
          if (!ok) throw "You didn't trust the device's key, so nothing was sent to it.";
          return open({ ...args, accept_host_key: k.fingerprint });
        }
        if (msg.startsWith(CHANGED)) {
          const k = JSON.parse(msg.slice(CHANGED.length)) as KeyInfo;
          const ok = await dialog.confirm({ title: `${k.host}'s key has changed`, confirmLabel: "Forget the old key and connect", danger: true,
            description: `${k.host}:${k.port} now shows ${k.fingerprint}, not the ${k.previous} accepted before. A reset or replaced device does this; so does someone in between. Only go on if you know why it changed.` });
          if (!ok) throw "The device's key has changed, so nothing was sent to it.";
          await api.forgetHostKey(k.host, k.port);
          return open({ ...args, accept_host_key: k.fingerprint });
        }
        if (msg.startsWith(CONFIRM)) {
          const ok = await dialog.confirm({ title: "Open a root shell?", description: msg.slice(CONFIRM.length).trim(), confirmLabel: "Open the shell", danger: true });
          if (!ok) throw "You didn't open the shell. Reconnect to be asked again.";
          return open({ ...args, confirmed: true });
        }
        throw e;
      }
    };
    open(tab.args).then((o) => {
      if (gone) { void api.lanClose(o.id); return; }
      id.current = o.id;
      setState({ phase: "live", opened: o });
      o.notes.forEach((n) => toast.message(n));
      t.focus();
    }, (e) => {
      if (gone) return;
      const msg = errText(e);
      const login = msg.startsWith(NEEDS_LOGIN);
      setState({ phase: "failed", error: login ? msg.slice(NEEDS_LOGIN.length).trim() : msg, login });
    });
    return () => {
      gone = true;
      if (id.current != null) void api.lanClose(id.current);
      id.current = null;
    };
  }, [attempt, dialog, tab.args]);

  useEffect(() => {
    if (shown) requestAnimationFrame(() => { try { fit.current?.fit(); } catch { /* hidden */ } term.current?.focus(); });
  }, [shown]);

  useBackendEvent("lan-terminal-output", (e: TerminalOutputEvent) => {
    if (e.id === id.current) term.current?.write(decode(e.data));
  });
  useBackendEvent("lan-terminal-exit", (e: TerminalExitEvent) => {
    if (e.id !== id.current) return;
    id.current = null;
    const message = e.error ? `The connection dropped: ${e.error}` : e.code != null ? `The session ended (exit ${e.code}).` : "The session ended.";
    term.current?.write(`\r\n\x1b[2m[${message}]\x1b[0m\r\n`);
    setState({ phase: "ended", message });
  });

  const copy = () => {
    const text = term.current?.getSelection();
    if (text) void navigator.clipboard.writeText(text);
    term.current?.focus();
  };
  const paste = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (text) term.current?.paste(text);
    } catch { /* no clipboard access */ }
    term.current?.focus();
  };
  const live = state.phase === "live" ? state.opened : null;

  return (
    <div className="sys-term-session" hidden={!shown}>
      <div className={cx("sys-term-banner", live?.controller && "live")}>
        <SquareTerminal size={14} strokeWidth={1.8} />
        {live ? <p className="sys-term-text">{live.controller
            ? <>Root shell on <b>{live.controller}</b>. What you type runs at once, without approvals or undo.</>
            : <><b>{live.label}</b> over {live.protocol === "ssh" ? "SSH" : "telnet, unencrypted"}.</>}</p>
          : state.phase === "opening" ? <span><Spinner /> Connecting to {tab.args.host}…</span>
          : state.phase === "ended" ? <span>{state.message}</span>
          : <span>Not connected</span>}
        <span className="grow" />
        <Tip text="Copy the selection"><button className="icon-btn" aria-label="Copy the selection" onClick={copy}><Copy size={13} strokeWidth={1.8} /></button></Tip>
        <Tip text="Paste"><button className="icon-btn" aria-label="Paste" onClick={() => void paste()} disabled={!live}><ClipboardPaste size={13} strokeWidth={1.8} /></button></Tip>
        {(state.phase === "ended" || state.phase === "failed") && (
          <button className="act small" onClick={() => setAttempt((n) => n + 1)}><RotateCcw size={13} strokeWidth={1.8} />Reconnect</button>
        )}
      </div>
      {state.phase === "failed" && (
        <div className="sys-term-error">
          <b>{state.login ? "The login didn't work." : "It didn't connect."}</b> {state.error}
          {state.login && <> <button className="link" onClick={onEditLogin}>Change the login</button></>}
        </div>
      )}
      <div ref={box} className="sys-term-screen" onClick={() => term.current?.focus()} />
    </div>
  );
}
