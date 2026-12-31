import { ArrowUp, ChevronDown, CornerDownLeft, Eye, FileUp, MessageSquare, MessageSquarePlus, Sparkles, Square, SquareChevronRight } from "lucide-react";
import { useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type Ref } from "react";
import { toast } from "sonner";
import { api, errText, type ConversationInfo, type Provider } from "../api";
import { AgentSettings, AttachButton, AttachmentChips, ConversationSwitcher, ToolsMissing, useAttachments } from "./AgentControls";
import { ApprovalCard } from "./ApprovalCard";
import { remember, type PaletteEntry } from "./CommandPalette";
import { Tip } from "./Dialogs";
import { EdgeGrip, useStoredSize } from "./Panes";
import { Spinner } from "./controls";
import { Transcript } from "./Transcript";
import { AGENT_SOURCE, PROVIDER_NAMES, approvalFor, chatTitle, proposes, useAgentPrefs, withContext } from "../lib/agent";
import { useDropFiles } from "../lib/drop";
import { scoreEntry } from "../lib/fuzzy";
import type { FocusItem, InspectorTab, Shell } from "../lib/shell";
import { cx, useBackendEvent } from "../lib/ui";

const TAB_LABEL: Record<InspectorTab, string> = {
  properties: "Properties", navigator: "Navigator", channels: "Channels", connections: "Connections", network: "Network", variables: "Variables", events: "Events",
  documentation: "Documentation", lua: "Lua",
};

/** Commands shown for a `>` query. */
const COMMAND_ROWS = 8;

// The bar's conversation, for as long as the app runs: every question asked from it goes to the
// same one, whatever page it was asked on, so "and the other one?" has something to refer to.
let barChat: string | null = null;

/** What the shell can ask of the bar: Mod+J and the palette's "Ask the agent" row. */
export interface AgentBarHandle {
  /** Focus and expand it, or collapse it if it's open. */
  toggle: () => void;
  /** Open it and send this as a message. */
  ask: (text: string) => void;
  /** Put the cursor in it (which opens it). */
  focus: () => void;
}

/** Inside a popover, menu or dialog the bar opened (they're drawn outside it), focus and clicks
 *  still belong to the bar. */
const OWNED = "[data-radix-popper-content-wrapper], [role='dialog'], [role='alertdialog'], [role='menu'], [role='listbox'], [data-sonner-toaster]";
const ownedBy = (root: HTMLElement | null, t: EventTarget | null) =>
  t instanceof Node && !!root && (root.contains(t) || (t instanceof Element ? !!t.closest(OWNED) : !!t.parentElement?.closest(OWNED)));

/** The one place to talk to the agent, at the bottom of every page: a slim bar that grows into
 *  the conversation when you focus it or type, with proposed changes to approve, tool activity
 *  and a line saying what you're looking at. `>` runs the palette's commands instead. */
export function AgentBar({ shell, page, focus, actions, hidden, ref }: {
  shell: Shell;
  /** The page's name, sent with each message ("Network"). */
  page: string;
  /** Design's selection, when Design is the page. */
  focus: FocusItem | null;
  /** The palette's pages and commands, for `>`. */
  actions: PaletteEntry[];
  /** Kept mounted but out of sight (on the Agent page), so a half-typed message survives. */
  hidden?: boolean;
  ref?: Ref<AgentBarHandle>;
}) {
  const [conv, setConv] = useState<ConversationInfo | null>(null);
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [pick, setPick] = useState(0);
  const [prefs, setPrefs] = useAgentPrefs("design", shell.status.config.agent.provider);
  const att = useAttachments();
  const drop = useDropFiles(att.add, () => true);
  // The drop target is the whole bar, panel included; it is also what "inside the bar" means.
  const root = drop.ref;
  const box = useRef<HTMLTextAreaElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  // Picking the conversation up where it was, after a reload of the window.
  useEffect(() => {
    if (!barChat) return;
    api.agentList().then((list) => {
      const c = list.find((x) => x.id === barChat);
      if (c) setConv(c);
      else barChat = null;
    }, () => {});
  }, []);
  useBackendEvent("agent", (c) => { if (c.id === barChat) setConv(c); });

  const onDesign = page === "Design";
  const tab = shell.shownTab;
  const context = onDesign && focus ? `Design › ${focus.path} (#${focus.id}) · ${TAB_LABEL[tab]}` : page;
  const chip = onDesign && focus ? `${focus.name} · ${TAB_LABEL[tab]}` : page;
  const busy = !!conv?.busy || sending;
  const noTools = conv?.tools === 0;

  // `>` runs a command; a few letters that start a command's name offer it on Tab.
  const commandMode = text.startsWith(">");
  const commands = useMemo(() => {
    if (!commandMode) return [];
    const q = text.slice(1).trim();
    const scored = actions.map((e) => ({ e, s: q ? scoreEntry(q, e.title, e.words) : 1 })).filter((x) => x.s > 0);
    if (q) scored.sort((a, b) => b.s - a.s);
    return scored.slice(0, COMMAND_ROWS).map((x) => x.e);
  }, [commandMode, text, actions]);
  useEffect(() => setPick(0), [text]);
  const offer = useMemo(() => {
    const t = text.trim().toLowerCase();
    if (commandMode || t.length < 3 || t.includes("\n")) return null;
    return actions.find((e) => e.title.toLowerCase().startsWith(t)) ?? null;
  }, [commandMode, text, actions]);

  const entries = conv?.entries ?? [];
  const lastUser = entries.map((e) => e.role).lastIndexOf("user");
  const asked = lastUser >= 0 ? entries[lastUser] : null;
  const started = asked?.role === "user" ? asked.at : null;
  const turn = useMemo(() => (lastUser < 0 ? entries : entries.slice(lastUser)), [entries, lastUser]);

  // Cards this turn is waiting on that no tool call in it accounts for (a tool this UI doesn't
  // know proposes): still this conversation's, so still shown here.
  const loose = useMemo(() => {
    if (!conv?.busy || !started) return [];
    const claimed = new Set(turn.flatMap((e) => (e.role === "tool" && proposes(e) ? [approvalFor(e, shell.approvals)?.id] : [])));
    return shell.approvals.filter((a) => a.source === AGENT_SOURCE && a.status === "pending" && a.created >= started && !claimed.has(a.id));
  }, [conv, started, turn, shell.approvals]);
  const waiting = useMemo(() => {
    const inTurn = turn.flatMap((e) => (e.role === "tool" && proposes(e) ? [approvalFor(e, shell.approvals)] : []));
    return [...inTurn, ...loose].filter((a) => a?.status === "pending").length;
  }, [turn, loose, shell.approvals]);

  // A new card to decide, or a chat that can't see the project, opens the panel once; collapsing
  // it again is the person's call, and the bar keeps showing that something waits.
  const seen = useRef(0);
  useEffect(() => {
    if (waiting > seen.current || noTools) setOpen(true);
    seen.current = waiting;
  }, [waiting, noTools]);

  // Collapses on a click or a Tab away; popovers it opened (model, conversations) don't count.
  useEffect(() => {
    if (!open) return;
    const down = (e: PointerEvent) => { if (!ownedBy(root.current, e.target)) setOpen(false); };
    const leave = (e: FocusEvent) => { if (e.relatedTarget && !ownedBy(root.current, e.relatedTarget)) setOpen(false); };
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("focusout", leave, true);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("focusout", leave, true);
    };
  }, [open]);

  // Grow with what is typed (and with a resize rewrapping it), up to a few lines.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const fit = () => {
      el.style.height = "auto";
      el.style.height = el.value ? `${Math.min(el.scrollHeight, 140)}px` : "";
    };
    fit();
    let w = el.clientWidth;
    const ro = new ResizeObserver(() => { if (el.clientWidth !== w) { w = el.clientWidth; fit(); } });
    ro.observe(el);
    return () => ro.disconnect();
  }, [text]);

  const last = entries[entries.length - 1];
  const signature = `${entries.length}:${last && "text" in last ? last.text.length : 0}:${loose.length}`;
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [signature, open, shell.approvals]);

  const startChat = async () => {
    const c = await api.agentNew(prefs.provider, prefs.model, prefs.effort || null);
    barChat = c.id;
    setConv(c);
    return c;
  };

  const newChat = async () => {
    try {
      await startChat();
      setOpen(true);
      box.current?.focus();
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const pickChat = (c: ConversationInfo) => {
    barChat = c.id;
    setConv(c);
    setOpen(true);
  };

  // Another CLI can't carry on this conversation: the next message starts one with it.
  const switchProvider = (p: Provider) => {
    if (conv && conv.provider !== p) {
      barChat = null;
      setConv(null);
      toast.message(`Your next message starts a new ${PROVIDER_NAMES[p]} chat.`);
    }
  };

  const collapse = () => {
    setOpen(false);
    box.current?.blur();
  };

  const run = (e: PaletteEntry) => {
    remember(e.key);
    setText("");
    collapse();
    e.run();
  };

  const send = async (typed = text) => {
    const t = typed.trim();
    if (!t || busy) return;
    const files = att.files;
    setText("");
    att.clear();
    setOpen(true);
    stick.current = true;
    setSending(true);
    const message = withContext(context, t);
    try {
      try {
        if (!barChat) throw new Error("no conversation yet");
        await api.agentSend(barChat, message, files);
      } catch (first) {
        // The conversation may have been deleted from the Agent tab: start another.
        if (barChat && conv?.busy) throw first;
        const c = await startChat();
        await api.agentSend(c.id, message, files);
      }
    } catch (e) {
      toast.error(errText(e));
      setText(t);
      att.set(files);
    } finally {
      setSending(false);
    }
  };

  // The latest `send` and `open`, for the handle the shell keeps.
  const live = useRef({ send, open });
  live.current = { send, open };
  useImperativeHandle(ref, () => ({
    toggle: () => {
      if (live.current.open) collapse();
      else { setOpen(true); box.current?.focus(); }
    },
    ask: (t: string) => {
      setOpen(true);
      void live.current.send(t);
    },
    focus: () => box.current?.focus(),
  }), []);

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (commandMode && commands.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setPick((i) => (i + (e.key === "ArrowDown" ? 1 : commands.length - 1)) % commands.length);
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        run(commands[Math.min(pick, commands.length - 1)]);
        return;
      }
    }
    if (e.key === "Tab" && offer && !e.shiftKey) {
      e.preventDefault();
      run(offer);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !commandMode) {
      e.preventDefault();
      void send();
    }
  };

  const stop = () => { if (conv) api.agentStop(conv.id).catch((e) => toast.error(errText(e))); };
  // The panel grows with the conversation until you drag its top edge; from then on it keeps the
  // height you gave it, still clear of the top of a short window.
  const [tall, setTall, sized] = useStoredSize("ask-panel", 520, 160, 1200);

  return (
    <div ref={root} hidden={hidden} className={cx("ab", open && "open", drop.over && "drop-over")} {...drop.handlers}
         onKeyDown={(e) => {
           if (e.key !== "Escape" || !open || !root.current?.contains(e.target as Node)) return;
           e.stopPropagation();
           if (commandMode) setText("");
           collapse();
         }}>
      <div className="ab-panel" data-state={open ? "open" : "closed"} inert={!open} role="region" aria-label="Assistant">
        <div className="ab-sheet" style={sized ? { height: `min(${tall}px, calc(100vh - 170px))`, maxHeight: "none" } : undefined}>
          <EdgeGrip edge="top" size={tall} onSize={setTall} label="Resize the assistant" min={160} max={1200} />
          <div className="ab-head">
            <Sparkles size={14} strokeWidth={1.8} className="accent" />
            <b>Assistant</b>
            {conv && entries.length > 0 && <span className="dim ellip ab-title">{chatTitle(conv.title)}</span>}
            {busy && <span className="ab-working dim small" aria-live="polite"><i /><i /><i />working</span>}
            <span className="grow" />
            {conv && conv.cost_usd > 0 && <Tip text="Reported by the CLI for this conversation"><span className="dim small">${conv.cost_usd.toFixed(3)}</span></Tip>}
            <ConversationSwitcher current={conv?.id ?? null} onPick={pickChat} onNew={() => void newChat()} />
            <Tip text="New chat"><button className="icon-btn" aria-label="New chat" onClick={() => void newChat()}><MessageSquarePlus size={14} strokeWidth={1.8} /></button></Tip>
            {conv && (
              <Tip text="Open in the Agent tab"><button className="icon-btn" aria-label="Open in Agent tab" onClick={() => { collapse(); shell.openChat(conv.id); }}>
                <MessageSquare size={14} strokeWidth={1.8} /></button></Tip>
            )}
            <Tip text="Collapse (Esc)"><button className="icon-btn" aria-label="Collapse" onClick={collapse}><ChevronDown size={14} strokeWidth={1.8} /></button></Tip>
          </div>
          {commandMode ? (
            <div className="ab-scroll ab-commands" role="listbox" aria-label="Commands">
              {commands.length ? commands.map((c, i) => (
                <button key={c.key} role="option" aria-selected={i === pick} className={cx("ab-cmd", i === pick && "on")}
                        onMouseEnter={() => setPick(i)} onClick={() => run(c)}>
                  <SquareChevronRight size={13} strokeWidth={1.8} />
                  <span className="ab-cmd-title">{c.title}</span>
                  {c.sub && <span className="dim small ellip">{c.sub}</span>}
                  {c.shortcut && <kbd className="kbd">{c.shortcut}</kbd>}
                </button>
              )) : <p className="dim small">No command matches “{text.slice(1).trim()}”. Remove the {">"} to ask the agent instead.</p>}
            </div>
          ) : (
            <>
              <ToolsMissing conv={conv} onNew={() => void newChat()} />
              <div className="ab-scroll" ref={scroller}
                   onScroll={(e) => { const el = e.currentTarget; stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40; }}>
                {entries.length ? <Transcript entries={entries} busy={!!conv?.busy} approvals={shell.approvals} />
                  : sending ? <p className="dim small"><Spinner />Starting the conversation…</p>
                  : <p className="dim small ab-empty">Ask about <b>{chip}</b>, or tell me what to change: renames, connections, new devices.
                      Every change comes back as a card for you to approve. Drop a PDF or a photo of the rack to attach it.
                      Start with {">"} to run a command.</p>}
                {loose.map((a) => <div key={a.id} className="msg-card"><ApprovalCard approval={a} /></div>)}
              </div>
            </>
          )}
        </div>
      </div>

      <div className={cx("ab-field", busy && "busy", waiting > 0 && "waiting")}>
        <AttachmentChips files={att.files} onRemove={att.remove} />
        {offer && (
          <button className="ab-offer" onMouseDown={(e) => e.preventDefault()} onClick={() => run(offer)}>
            <SquareChevronRight size={12} strokeWidth={1.8} />Run <b>{offer.title}</b><kbd className="kbd">Tab</kbd>
          </button>
        )}
        <div className="ab-row">
          <AttachButton onPick={() => void att.pick()} />
          <Tip text={`Sent with your message: ${context}`}>
            <span className="ab-chip"><Eye size={11} strokeWidth={1.8} /><span>{chip}</span></span>
          </Tip>
          <textarea ref={box} rows={1} value={text} aria-label="Ask the agent, or type > for a command"
                    placeholder={busy ? "Working… (Stop to interrupt)" : "Ask or describe a change, or > for a command"}
                    onChange={(e) => { setText(e.target.value); if (!open) setOpen(true); }}
                    onFocus={() => setOpen(true)}
                    onKeyDown={onKey} />
          <AgentSettings conv={conv} prefs={prefs} onPrefs={setPrefs} onProvider={switchProvider} compact />
          {waiting > 0 && !open && (
            <Tip text="A change is waiting for you">
              <button className="icon-btn ab-wait" aria-label="Show the change waiting" onClick={() => setOpen(true)}>{waiting}</button>
            </Tip>
          )}
          {commandMode ? (
            <button className="send" aria-label="Run" disabled={!commands.length} onClick={() => commands.length && run(commands[Math.min(pick, commands.length - 1)])}>
              <CornerDownLeft size={14} strokeWidth={2.2} /></button>
          ) : busy && conv?.busy ? (
            <Tip text="Stop"><button className="send stop" aria-label="Stop" onClick={stop}><Square size={12} strokeWidth={2.2} /></button></Tip>
          ) : (
            <button className="send" aria-label="Send" disabled={!text.trim() || busy} onClick={() => void send()}><ArrowUp size={15} strokeWidth={2.2} /></button>
          )}
        </div>
      </div>
      {drop.over && <div className="ab-drop"><FileUp size={16} strokeWidth={1.8} />Drop to attach</div>}
    </div>
  );
}
