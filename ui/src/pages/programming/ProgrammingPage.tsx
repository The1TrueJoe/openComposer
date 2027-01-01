/** Composer's Programming view, modernised. Left, Device Events: the project tree and the
 *  selected item's events (or every event that has programming). Centre: the open event's
 *  script. Right, Actions: commands, conditionals, loops, variables and Composer's controls
 *  (Else, Delay, Stop, Break, comments) to add to it. Every change is an op (`add_code`,
 *  `add_conditional`, `move_code`, `set_code_enabled`…) through the approval card; read-only
 *  Directors can be read, not changed.
 *
 *  Lines inside a new If go in once Director has given it an id, so an If and its contents are
 *  two approvals. A line is changed in place (`edit_code`), and lines are copied and pasted
 *  into any event (`copy_code`). An If's test takes AND/OR parts (`add_condition_part`): the
 *  next conditional picked in Actions joins it.
 *
 *  The Live events tab (LiveEvents.tsx) shows what Director pushes as the house runs, and opens
 *  an entry's programming here. */

import { ArrowLeft, ClipboardPaste, Copy, GitMerge, Info, List, Lock, Play, Search, Trash2, Workflow, X, Zap } from "lucide-react";
import { toast } from "sonner";
import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from "react";
import { api, errText, type CodeLineView, type CodePart, type CommandParam, type EditedLine, type Joiner, type Op, type ProgrammingEvent, type ShortItem, type TreeNode } from "../../api";
import { Tabs } from "../../components/controls";
import { CodeRow } from "../../components/DiffView";
import { Tip, useDialog } from "../../components/Dialogs";
import { DriverIcon, KindIcon } from "../../components/icons";
import { BottomPane, Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Failure, Loading, ReadOnlyLock } from "../../components/shell";
import type { Available } from "../../lib/control";
import { TABS } from "../../lib/nav";
import { usePageTab } from "../../lib/pageTab";
import type { ProgramFocus, Shell } from "../../lib/shell";
import { cx, plural, useLoad } from "../../lib/ui";
import { ProjectTree } from "../design/ProjectTree";
import { Actions } from "./Actions";
import { displayFor, editDraft, editProblem, elseSlot, nestedUnder, nodeIndex, roleOf, slotFrom, slotProblem, slotWhere, withName, type Place, type Slot } from "./code";
import { draftLabel, LineDialog, ready, type Draft, type LineInit, type LineSpec } from "./Lines";
import { ParamsDialog } from "./Params";
import { LiveEvents } from "./LiveEvents";
import { Script } from "./Script";

// The chart brings the layout engine with it: fetched the first time it's shown.
const ScriptChart = lazy(() => import("./ScriptChart").then((m) => ({ default: m.ScriptChart })));
type Shape = "list" | "chart";
const SHAPE_KEY = "oc.programming.shape";

type Mode = "devices" | "programmed";
/** An open event: `owner` is the item that fires it (a proxy, for most devices' events). */
type Ev = { owner: number; event: number };

/** Lines copied for pasting into any event: where they came from and what to call them. */
type Clip = { from: Ev; ids: number[]; label: string };

/** What the page had open, kept across switching tabs (the page unmounts) — per Director. */
const memory: { dir: string | null; mode: Mode; node: number | null; ev: Ev | null; target: number | null; applied: ProgramFocus | null; clip: Clip | null } = {
  dir: null, mode: "devices", node: null, ev: null, target: null, applied: null, clip: null,
};

const sameEv = (a: Ev | null, b: Ev | null) => !!a && !!b && a.owner === b.owner && a.event === b.event;

/** The page's two tabs: the editor, and the feed of what the house pushes as it runs. */
const IDS = ["editor", "live"] as const;
type PageTab = (typeof IDS)[number];
const pageMemory: { tab: PageTab; focus: ProgramFocus | null } = { tab: "editor", focus: null };

export function ProgrammingPage({ shell }: { shell: Shell }) {
  // A rail click asks for no tab: the one open last time comes back.
  const [tab, setTab] = usePageTab(shell, "programming", IDS, pageMemory.tab);
  useEffect(() => { pageMemory.tab = tab; }, [tab]);
  // An event opened from elsewhere (Design, the feed) shows in the editor.
  useEffect(() => {
    if (shell.programFocus && shell.programFocus !== pageMemory.focus) { pageMemory.focus = shell.programFocus; setTab("editor"); }
  }, [shell.programFocus]);
  return (
    <div className="page prog-page">
      <Tabs className="page-tabs" value={tab} onChange={setTab} tabs={TABS.programming!.map((t) => ({ id: t.id as PageTab, label: t.label }))} />
      <div className="page-fill">
        {tab === "editor" ? <Editor shell={shell} /> : <LiveEvents key={shell.director?.id ?? ""} shell={shell} onProgram={(f) => { shell.program(f); setTab("editor"); }} />}
      </div>
    </div>
  );
}

function Editor({ shell }: { shell: Shell }) {
  const dir = shell.director?.id ?? null;
  if (memory.dir !== dir) Object.assign(memory, { dir, mode: "devices", node: null, ev: null, target: null, clip: null });

  const treeRes = useLoad(() => api.tree(), [shell.rev, dir]);
  const progRes = useLoad(() => api.programming(), [shell.rev, dir]);
  const root = treeRes.data?.tree ?? null;
  const nodes = useMemo(() => nodeIndex(root), [root]);

  const [mode, setMode] = useState<Mode>(memory.mode);
  const [node, setNode] = useState<number | null>(memory.node);
  const [ev, setEv] = useState<Ev | null>(memory.ev);
  const [target, setTarget] = useState<number | null>(memory.target);
  const [running, setRunning] = useState(false);
  const dialog = useDialog();
  const [line, setLine] = useState<number | null>(null);
  // Where new lines go, in add_code's terms; the marker's row follows from the lines.
  const [place, setPlace] = useState<Place>({ parent: 0, before: 0 });
  const [dragging, setDragging] = useState<Draft | null>(null);
  // A command's parameters, or another line's values, being asked for: to add a line at `slot`,
  // or with `edit`, to change that line in place.
  const [asking, setAsking] = useState<{ a: Available; slot: Slot; edit?: CodeLineView; initial?: CommandParam[] } | null>(null);
  // With `part`, the test is joined on to the If being given an AND/OR.
  const [askingLine, setAskingLine] = useState<{ d: Draft; slot: Slot; edit?: CodeLineView; init?: LineInit; part?: boolean } | null>(null);
  // The If taking a new AND/OR part: the next conditional picked in Actions joins its test.
  const [joining, setJoining] = useState<{ id: number; operator: Joiner } | null>(null);
  // Why the last thing picked couldn't go where it was meant to.
  const [note, setNote] = useState<string | null>(null);
  const [clip, setClip] = useState<Clip | null>(memory.clip);
  const [shape, setShapeState] = useState<Shape>(() => (localStorage.getItem(SHAPE_KEY) === "chart" ? "chart" : "list"));
  const setShape = (v: Shape) => { setShapeState(v); localStorage.setItem(SHAPE_KEY, v); };
  useEffect(() => { Object.assign(memory, { mode, node, ev, target, clip }); }, [mode, node, ev, target, clip]);

  const open = useCallback((e: Ev, at?: number) => {
    setEv(e);
    if (at != null) setNode(at);
    // Something to pick commands from straight away: the event's own device.
    setTarget((t) => t ?? at ?? e.owner);
  }, []);
  // A different event: nothing selected in it, new lines at its end.
  const evKey = ev ? `${ev.owner}:${ev.event}` : "";
  useEffect(() => { setLine(null); setPlace({ parent: 0, before: 0 }); setNote(null); setJoining(null); }, [evKey]);

  // Clicking an event elsewhere (Design › Events) lands here with it open. Each click is a new
  // object, so the same event clicked twice is still honoured; one already applied isn't
  // re-applied when the page remounts.
  useEffect(() => {
    const f = shell.programFocus;
    if (!f || f === memory.applied || !root) return;
    memory.applied = f;
    setMode("devices");
    open({ owner: f.device, event: f.event }, nodes.get(f.device)?.id ?? f.device);
  }, [shell.programFocus, root, nodes, open]);

  const itemRes = useLoad(() => (node == null ? Promise.resolve(null) : api.item(node)), [node, shell.rev, dir]);
  const item = itemRes.data && itemRes.data.id === node ? itemRes.data : null;

  const events = useMemo(() => (item?.events ?? []).map((e) => ({ owner: e.device ?? item!.id, event: e.id, name: e.name, lines: e.programming })), [item]);
  const programmed = progRes.data?.events ?? [];

  const opened = useMemo(() => {
    if (!ev) return null;
    const mine = events.find((e) => sameEv(e, ev));
    if (mine) return { name: mine.name, lines: mine.lines };
    const p = programmed.find((x) => x.device.id === ev.owner && x.event === ev.event);
    if (p) return { name: p.event_name ?? `Event #${p.event}`, lines: p.lines };
    return item ? { name: `Event #${ev.event}`, lines: [] as CodeLineView[] } : null;
  }, [ev, events, programmed, item]);

  const ownerNode = ev ? nodes.get(ev.owner) ?? null : null;
  const ownerName = ownerNode?.name ?? programmed.find((p) => p.device.id === ev?.owner)?.device.name ?? item?.name ?? `#${ev?.owner}`;
  const lines = opened?.lines ?? [];
  const slot = slotFrom(lines, place.parent, place.before);

  const writable = shell.writable;
  const roWhy = writable ? undefined : `${shell.director?.name ?? "This Director"} is read-only: programming can be read here, not changed. Change it in Settings › Directors.`;
  const addWhy = roWhy ?? (ev ? undefined : "Open an event first: pick one under Device Events.");

  const commit = async (a: Available, params: CommandParam[], s: Slot) => {
    if (!ev || !opened) return;
    const display = displayFor(a.def, params);
    const op: Op = { op: "add_code", device: ev.owner, event: ev.event, parent: s.parent, before: s.before, target: a.target, command: a.def.name, params, display };
    await shell.propose([op], `When ${ownerName} › ${opened.name}: ${withName(display, a.targetName)}`);
  };
  /** Any other line, once its values are known: placed at `s` and proposed. */
  const commitLine = async (spec: LineSpec, s: Slot, label: string) => {
    if (!ev || !opened) return;
    const op = { ...spec, device: ev.owner, event: ev.event, parent: s.parent, before: s.before } as Op;
    const o = await shell.propose([op], `When ${ownerName} › ${opened.name}: add ${label}`);
    if (o?.status === "applied") setNote(null);
  };
  const commitEdit = async (l: CodeLineView, spec: EditedLine) => {
    if (!ev || !opened) return;
    const o = await shell.propose([{ op: "edit_code", device: ev.owner, event: ev.event, id: l.id, line: spec }], `Change “${l.text}” in ${ownerName} › ${opened.name}`);
    if (o?.status === "applied") setNote(null);
  };
  /** A test joined on to the If being given an AND/OR. */
  const commitPart = async (spec: LineSpec) => {
    if (!joining || !ev || !opened || spec.op !== "add_conditional") return;
    const l = lines.find((x) => x.id === joining.id);
    if (!l) { setJoining(null); return; }
    const op: Op = { op: "add_condition_part", device: ev.owner, event: ev.event, id: l.id, before: 0, operator: joining.operator, condition: spec.condition };
    const o = await shell.propose([op], `Add ${joining.operator.toUpperCase()} to “${l.text}” in ${ownerName} › ${opened.name}`);
    if (o?.status === "applied") { setJoining(null); setNote(null); }
  };
  /** Flip, change or take out AND/OR part `part` of the If on row `i`. */
  const onPart = async (i: number, part: CodePart, what: "flip" | "edit" | "remove") => {
    const l = lines[i];
    if (!l || !ev || !opened || !writable) return;
    const at = `in “${l.text}” in ${ownerName} › ${opened.name}`;
    if (what === "flip") {
      const to: Joiner = part.operator === "or" ? "and" : "or";
      await shell.propose([{ op: "edit_code", device: ev.owner, event: ev.event, id: part.id, line: { op: "operator", operator: to } }],
        `Make ${part.text} ${to.toUpperCase()} ${at}`);
    } else if (what === "remove") {
      await shell.propose([{ op: "remove_condition_part", device: ev.owner, event: ev.event, id: part.id }], `Take ${part.kind === 6 ? `${part.text} and its test` : `“${part.text}”`} out ${at}`);
    } else {
      // The test as a line of its own, to reuse the If dialog.
      const test: CodeLineView = { ...l, id: part.id, kind: 2, role: "if", text: part.text, target: part.target, condition: part.condition ?? null, parts: undefined, head: null };
      try {
        const e = await editDraft(test);
        if (e.kind === "line") setAskingLine({ d: e.d, slot, edit: test, init: e.init });
      } catch (err) {
        setNote(typeof err === "string" ? err : errText(err));
      }
    }
  };
  /** The dialog's answer: an edit, a test for an AND/OR, or a new line at `s`. */
  const answered = (x: { d: Draft; slot: Slot; edit?: CodeLineView; part?: boolean }, spec: LineSpec) => {
    if (x.part) void commitPart(spec);
    else if (x.edit && spec.op !== "add_else") void commitEdit(x.edit, spec as EditedLine);
    else void commitLine(spec, x.slot, draftLabel(x.d));
  };
  const edit = async (i: number) => {
    const l = lines[i];
    if (!l || !ev || !opened || !writable) return;
    const why = editProblem(l);
    if (why) { setNote(why); return; }
    try {
      const e = await editDraft(l);
      if (e.kind === "command") setAsking({ a: e.a, slot, edit: l, initial: e.params });
      else setAskingLine({ d: e.d, slot, edit: l, init: e.init });
    } catch (err) {
      setNote(typeof err === "string" ? err : errText(err));
    }
  };
  const add = (d: Draft, at: Slot = slot) => {
    if (!writable || !ev) return;
    if (joining && (d.kind === "test" || d.kind === "var-test")) {
      setNote(null);
      const spec = ready(d);
      if (spec) void commitPart(spec);
      else setAskingLine({ d, slot: at, part: true });
      return;
    }
    // Anything else is a line of its own: the AND/OR is dropped.
    setJoining(null);
    let s = at;
    if (d.kind === "else" && slotProblem(lines, s, "else")) {
      // Not where an Else can go: the selected If (or the one just above the marker) takes it.
      const sel = lines.findIndex((l) => l.id === line);
      const above = [...lines.slice(0, s.index).keys()].reverse().find((k) => elseSlot(lines, k));
      const k = sel >= 0 && elseSlot(lines, sel) ? sel : above;
      const es = k != null ? elseSlot(lines, k) : null;
      if (!es) { setNote(slotProblem(lines, s, "else")); return; }
      s = es;
    } else {
      const p = slotProblem(lines, s);
      if (p) { setNote(p); return; }
    }
    setNote(null);
    if (d.kind === "command") {
      if (d.a.def.params.length) setAsking({ a: d.a, slot: s });
      else void commit(d.a, [], s);
      return;
    }
    const spec = ready(d);
    if (spec) void commitLine(spec, s, draftLabel(d));
    else setAskingLine({ d, slot: s });
  };
  const remove = async (i: number) => {
    const l = lines[i];
    if (!l || !ev || !opened || !writable) return;
    const n = nestedUnder(lines, i);
    const withElse = roleOf(l) === "if" && n > 0 ? " (and its Else, if it has one)" : "";
    const o = await shell.propose([{ op: "remove_code", device: ev.owner, event: ev.event, id: l.id }],
      `Remove “${l.text}” from ${ownerName} › ${opened.name}${n ? `, with the ${plural(n, "line")} nested under it${withElse}` : ""}`);
    if (o?.status === "applied") setLine(null);
  };

  // Director moves a line with everything under it (and an If with its Else).
  const move = async (i: number, to: Place) => {
    const l = lines[i];
    if (!l || !ev || !opened || !writable) return;
    const where = to.before ? `above “${lines.find((x) => x.id === to.before)?.text ?? `line #${to.before}`}”`
      : to.parent ? `to the end of “${lines.find((x) => x.id === to.parent)?.text ?? `line #${to.parent}`}”` : "to the end";
    await shell.propose([{ op: "move_code", device: ev.owner, event: ev.event, id: l.id, parent: to.parent, before: to.before }],
      `Move “${l.text}” ${where} in ${ownerName} › ${opened.name}`);
  };
  const toggle = async (i: number) => {
    const l = lines[i];
    if (!l || !ev || !opened || !writable) return;
    await shell.propose([{ op: "set_code_enabled", device: ev.owner, event: ev.event, id: l.id, enabled: !l.enabled }],
      `${l.enabled ? "Disable" : "Enable"} “${l.text}” in ${ownerName} › ${opened.name}`);
  };
  /** Run line `i` now, or with null the whole script. It moves real equipment, so it asks first;
   *  that answer is the approval for the user's own click. */
  const run = async (i: number | null) => {
    if (!ev || !opened || !writable || running) return;
    const l = i == null ? null : lines[i];
    const ok = await dialog.confirm({
      title: l ? "Run this line now?" : `Run “${opened.name}” now?`,
      description: (l
        ? `“${l.text}” goes to the device right away.`
        : "Every command in this script is sent now, in order, with its delays, as if the event had just happened.")
        + " This really moves the equipment it names: lights, shades, locks, whatever the line controls.",
      confirmLabel: "Run now", danger: true,
    });
    if (!ok) return;
    setRunning(true);
    try {
      const r = await api.runProgramming(ev.owner, ev.event, l?.id);
      const sent = r.steps.filter((s) => s.status === "sent").length;
      if (r.status === "applied") toast.success(l ? "Sent" : `Ran ${plural(sent, "command")}`, { description: r.note });
      else if (r.status === "failed") toast.error(r.message, { description: `${plural(sent, "command")} sent before it stopped.` });
      else toast(r.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setRunning(false);
    }
  };
  /** Copy line `i` (with what's inside it, and an If's Else), or with no line the whole script. */
  const copy = (i: number | null) => {
    if (!ev || !opened || !lines.length) return;
    if (i == null || i < 0) {
      const tops = lines.filter((l) => l.depth === 0 && !["else", "operator"].includes(roleOf(l)));
      setClip({ from: ev, ids: tops.map((l) => l.id), label: `${plural(lines.length, "line")} of ${ownerName} › ${opened.name}` });
      setNote(null);
      return;
    }
    let k = i;
    // An Else goes with its If: copy the If (the line above it at its depth).
    if (roleOf(lines[k]) === "else") { k--; while (k > 0 && lines[k].depth > lines[i].depth) k--; }
    const n = nestedUnder(lines, k);
    setClip({ from: ev, ids: [lines[k].id], label: n ? `“${lines[k].text}” and ${plural(n, "line")} under it` : `“${lines[k].text}”` });
    setNote(null);
  };
  const paste = async () => {
    if (!clip || !ev || !opened || !writable) return;
    const p = slotProblem(lines, slot);
    if (p) { setNote(p); return; }
    await shell.propose([{ op: "copy_code", device: ev.owner, event: ev.event, parent: slot.parent, before: slot.before,
      from_device: clip.from.owner, from_event: clip.from.event, ids: clip.ids }], `Paste ${clip.label} into ${ownerName} › ${opened.name}, ${slotWhere(lines, slot)}`);
  };
  const addElse = (i: number) => {
    const s = elseSlot(lines, i);
    if (s && ev && opened && writable) void commitLine({ op: "add_else" }, s, `an Else to “${lines[i].text}”`);
  };

  if (!root && treeRes.error) return <Failure error={treeRes.error} retry={treeRes.reload} />;

  const where = ev && opened ? `${ownerName} › ${opened.name}, ${slotWhere(lines, slot)}` : "";
  const selIndex = lines.findIndex((l) => l.id === line);

  return (
    <Panes id="programming-editor">
      <SidePane id="device-events" side="left" title="Device Events" defaultSize={270}>
        <Tabs className="detail-tabs prog-tabs" value={mode} onChange={setMode}
              tabs={[{ id: "devices", label: "Devices" }, { id: "programmed", label: <>Programmed <span className="n">{programmed.length}</span></> }]} />
        {mode === "devices" ? (
          <div className="prog-fill">
            <Panes id="programming-events" orientation="vertical">
              <MainPane id="event-tree" minSize={110}>
                <div className="prog-stack">
                  {root ? <ProjectTree root={root} sel={node} onSelect={setNode} onMenu={(e) => e.preventDefault()} onControl={setNode} />
                    : <Loading what="Reading the project" />}
                </div>
              </MainPane>
              <Grip />
              <BottomPane id="event-list" defaultSize="45%" minSize={100}>
                <EventList node={node != null ? nodes.get(node) ?? null : null} name={item?.name} loading={node != null && !item && !itemRes.error}
                           error={itemRes.error} events={events} open={ev} onOpen={(e) => open(e)} />
              </BottomPane>
            </Panes>
          </div>
        ) : (
          <Programmed events={programmed} nodes={nodes} open={ev} loading={!progRes.data}
                      onOpen={(e) => open(e, nodes.get(e.owner)?.id ?? e.owner)} />
        )}
      </SidePane>
      <Grip />
      <MainPane id="script" minSize={380}>
        <div className="panel">
          <div className="crumbs prog-crumbs">
            {ev && opened ? (
              <>
                <Tip text="All programming"><button className="icon-btn" aria-label="All programming" onClick={() => setEv(null)}><ArrowLeft size={14} strokeWidth={1.8} /></button></Tip>
                <span className="prog-crumb"><DriverIcon driver={ownerNode?.driver} kind={ownerNode?.kind ?? "device"} size={14} />{ownerName}</span>
                <span className="sep">›</span>
                <b>{opened.name}</b>
                <span className="grow" />
                <span className="dim small">{plural(lines.length, "line")}</span>
                <Tip text={roWhy ?? (!lines.length ? "Nothing to run yet" : "Run this script now: each command goes to its device in turn")}>
                  <span><button className="act small" disabled={!writable || !lines.length || running} onClick={() => void run(null)}>
                    <Play size={12} strokeWidth={1.8} />Run now
                  </button></span>
                </Tip>
                <span className="seg" role="radiogroup" aria-label="Show the script as">
                  {([["list", List, "List", "The script's lines, to edit"], ["chart", Workflow, "Chart", "Where each If, Else and While leads (read-only)"]] as const).map(([v, Icon, label, tip]) => (
                    <Tip key={v} text={tip}>
                      <button className={cx("act small", shape === v && "on")} role="radio" aria-checked={shape === v} onClick={() => setShape(v)}>
                        <Icon size={12} strokeWidth={1.8} />{label}
                      </button>
                    </Tip>
                  ))}
                </span>
                <Tip text={!lines.length ? "Nothing to copy yet" : selIndex < 0 ? "Copy every line of this event (⌘C)" : "Copy the selected line, with what's inside it (⌘C)"}>
                  <span><button className="act small" disabled={!lines.length} onClick={() => copy(selIndex)}>
                    <Copy size={12} strokeWidth={1.8} />Copy
                  </button></span>
                </Tip>
                <Tip text={roWhy ?? (clip ? `Paste ${clip.label} ${slotWhere(lines, slot)} (⌘V)` : "Copy lines first, from this event or any other")}>
                  <span><button className="act small" disabled={!writable || !clip} onClick={() => void paste()}>
                    <ClipboardPaste size={12} strokeWidth={1.8} />Paste
                  </button></span>
                </Tip>
                <Tip text={roWhy ?? (selIndex < 0 ? "Select a line to remove it" : "Remove the selected line (Delete)")}>
                  <span><button className="act small danger" disabled={!writable || selIndex < 0} onClick={() => void remove(selIndex)}>
                    <Trash2 size={12} strokeWidth={1.8} />Remove
                  </button></span>
                </Tip>
              </>
            ) : (
              <>
                <b>All programming</b>
                <span className="grow" />
                <span className="dim small">{plural(programmed.length, "event")} with programming</span>
              </>
            )}
            {!writable && <ReadOnlyLock name={shell.director?.name} />}
          </div>
          {!writable && ev && <div className="prog-ro"><Lock size={12} strokeWidth={1.9} />{roWhy}</div>}
          {joining && ev && (() => {
            const l = lines.find((x) => x.id === joining.id);
            return (
              <div className="prog-ro prog-note" role="status"><GitMerge size={12} strokeWidth={1.9} />
                <span>Pick a conditional in Actions to join “{l?.text ?? `line #${joining.id}`}” with</span>
                <span className="prog-join">
                  {(["and", "or"] as Joiner[]).map((j) => (
                    <button key={j} className={cx("sl-op", joining.operator === j && "on")} aria-pressed={joining.operator === j}
                            onClick={() => setJoining({ ...joining, operator: j })}>{j.toUpperCase()}</button>
                  ))}
                </span>
                <button className="icon-btn" aria-label="Stop adding the AND/OR" onClick={() => setJoining(null)}><X size={12} strokeWidth={1.9} /></button></div>
            );
          })()}
          {note && ev && (
            <div className="prog-ro prog-note" role="status"><Info size={12} strokeWidth={1.9} />{note}
              <button className="icon-btn" aria-label="Dismiss" onClick={() => setNote(null)}><X size={12} strokeWidth={1.9} /></button></div>
          )}
          <div className="panel-body">
            {ev && opened && shape === "chart" ? (
              <Suspense fallback={<Loading what="Drawing the chart" />}>
                <ScriptChart lines={lines} eventName={opened.name} selected={line} onSelect={setLine} />
              </Suspense>
            ) : ev && opened ? (
              <Script owner={ownerNode} ownerName={ownerName} eventName={opened.name} lines={lines} nodes={nodes}
                      selected={line} onSelect={setLine} slot={slot} onSlot={(s) => { setPlace({ parent: s.parent, before: s.before }); setNote(null); }}
                      dragging={dragging ? (dragging.kind === "else" ? "else" : "line") : null} onDrop={(s) => dragging && add(dragging, s)}
                      canWrite={writable} why={roWhy} onDelete={(i) => void remove(i)} onMove={(i, to) => void move(i, to)}
                      onToggle={(i) => void toggle(i)} onRun={writable && !running ? (i) => void run(i) : undefined} onAddElse={addElse} onCopy={copy} onPaste={clip ? () => void paste() : undefined}
                      onEdit={(i) => void edit(i)}
                      joining={joining ? lines.findIndex((l) => l.id === joining.id) : null}
                      onJoin={(i) => { setJoining(i == null ? null : { id: lines[i].id, operator: joining?.operator ?? "and" }); setNote(null); }}
                      onPart={(i, part, what) => void onPart(i, part, what)} />
            ) : ev ? (
              <Loading what="Reading the event" />
            ) : (
              <Overview events={programmed} loading={!progRes.data} error={progRes.error}
                        onOpen={(e) => { setMode("programmed"); open(e, nodes.get(e.owner)?.id ?? e.owner); }} />
            )}
          </div>
        </div>
      </MainPane>
      <Grip />
      <SidePane id="actions" side="right" title="Actions" defaultSize={300}>
        <Actions root={root} target={target} onTarget={setTarget} rev={shell.rev} canAdd={writable && !!opened} why={addWhy}
                 onAdd={(a) => add(a)} onDrag={setDragging} />
      </SidePane>
      <ParamsDialog ask={asking ? { a: asking.a, driver: nodes.get(asking.a.target)?.driver ?? null, initial: asking.initial } : null}
                    where={ev && opened && asking ? `${ownerName} › ${opened.name}, ${asking.edit ? `“${asking.edit.text}”` : slotWhere(lines, asking.slot)}` : where}
                    onCancel={() => setAsking(null)}
                    onAdd={(params) => {
                      const x = asking;
                      setAsking(null);
                      if (x?.edit) void commitEdit(x.edit, { op: "add_code", target: x.a.target, command: x.a.def.name, params, display: displayFor(x.a.def, params) });
                      else if (x) void commit(x.a, params, x.slot);
                    }} />
      <LineDialog ask={askingLine?.d ?? null} initial={askingLine?.init} verb={askingLine?.edit ? "Save" : "Add"}
                  where={ev && opened && askingLine ? `${ownerName} › ${opened.name}, ${askingLine.part ? `${joining?.operator.toUpperCase() ?? "AND"} on “${lines.find((x) => x.id === joining?.id)?.text ?? ""}”` : askingLine.edit ? `“${askingLine.edit.text}”` : slotWhere(lines, askingLine.slot)}` : where}
                  onCancel={() => setAskingLine(null)}
                  onAdd={(spec) => { const x = askingLine; setAskingLine(null); if (x) answered(x, spec); }} />
    </Panes>
  );
}

/** The selected item's events, programmed ones marked with how many lines they run. */
function EventList({ node, name, loading, error, events, open, onOpen }: {
  node: TreeNode | null;
  name?: string;
  loading: boolean;
  error?: string;
  events: { owner: number; event: number; name: string; lines: CodeLineView[] }[];
  open: Ev | null;
  onOpen: (e: Ev) => void;
}) {
  // Design can open an event below the fold before the device's events have loaded.
  const reveal = useCallback((row: HTMLDivElement | null) => {
    row?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <div className="prog-stack">
      <div className="prog-sub">
        {node && <DriverIcon driver={node.driver} kind={node.kind} size={14} />}
        <span className="prog-sub-name">{node?.name ?? name ?? "Events"}</span>
        <span className="grow" />
        {events.length > 0 && <span className="dim small">{plural(events.length, "event")}</span>}
      </div>
      <div className="panel-body pev-list" role="listbox" aria-label="Events">
        {!node && !name && <p className="hint prog-hint">Pick a device, room or agent above to list its events.</p>}
        {loading && <Loading what="Reading events" />}
        {error && <p className="err small pad">{error}</p>}
        {(node || name) && !loading && !error && !events.length && <p className="hint prog-hint">{node?.name ?? name} fires no events.</p>}
        {events.map((e) => {
          const selected = sameEv(open, e);
          return (
            <div key={`${e.owner}:${e.event}`} className={cx("pev", selected && "sel", e.lines.length > 0 && "has")} role="option"
                 ref={selected ? reveal : undefined} aria-selected={selected} tabIndex={0}
                 onClick={() => onOpen(e)} onKeyDown={(k) => { if (k.key === "Enter") onOpen(e); }}>
              <Zap size={12} strokeWidth={2} className="pev-ic" />
              <span className="pev-name">{e.name}</span>
              {e.lines.length > 0 ? <span className="pev-n" title={plural(e.lines.length, "line")}>{e.lines.length}</span> : null}
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** Group events with programming by the item that fires them: devices first, then agents, by name. */
function useGroups(events: ProgrammingEvent[], filter: string) {
  return useMemo(() => {
    const q = filter.trim().toLowerCase();
    const by = new Map<number, { device: ShortItem; events: ProgrammingEvent[] }>();
    for (const e of events) {
      const hit = !q || e.device.name.toLowerCase().includes(q) || (e.event_name ?? "").toLowerCase().includes(q)
        || e.lines.some((l) => l.text.toLowerCase().includes(q));
      if (!hit) continue;
      const g = by.get(e.device.id) ?? { device: e.device, events: [] };
      g.events.push(e);
      by.set(e.device.id, g);
    }
    return [...by.values()].sort((a, b) => Number(a.device.kind === "agent") - Number(b.device.kind === "agent") || a.device.name.localeCompare(b.device.name));
  }, [events, filter]);
}

/** Every event that has programming, in the left pane: a way in that skips the tree. */
function Programmed({ events, nodes, open, loading, onOpen }: {
  events: ProgrammingEvent[];
  nodes: Map<number, TreeNode>;
  open: Ev | null;
  loading: boolean;
  onOpen: (e: Ev) => void;
}) {
  const [filter, setFilter] = useState("");
  const groups = useGroups(events, filter);
  return (
    <>
      <div className="search-box">
        <Search size={13} strokeWidth={1.8} />
        <input placeholder="Filter by device, event or line" value={filter} onChange={(e) => setFilter(e.target.value)} />
      </div>
      <div className="panel-body pev-list">
        {loading && <Loading what="Reading programming" />}
        {!loading && !groups.length && <p className="empty pad">{filter ? `Nothing matches “${filter}”.` : "No programming in this project."}</p>}
        {groups.map((g) => {
          const n = nodes.get(g.device.id);
          return (
            <div key={g.device.id}>
              <div className="pev-owner">
                {n ? <DriverIcon driver={n.driver} kind={n.kind} size={14} /> : <KindIcon kind={g.device.kind ?? "device"} driver={g.device.driver} />}
                <span>{g.device.name}</span>
              </div>
              {g.events.map((e) => {
                const ev = { owner: g.device.id, event: e.event };
                return (
                  <div key={e.event} className={cx("pev has", sameEv(open, ev) && "sel")} tabIndex={0} role="option" aria-selected={sameEv(open, ev)}
                       onClick={() => onOpen(ev)} onKeyDown={(k) => { if (k.key === "Enter") onOpen(ev); }}>
                    <Zap size={12} strokeWidth={2} className="pev-ic" />
                    <span className="pev-name">{e.event_name ?? `Event #${e.event}`}</span>
                    <span className="pev-n">{e.lines.length}</span>
                  </div>
                );
              })}
            </div>
          );
        })}
      </div>
    </>
  );
}

/** With no event open: every script in the project, read-only, each a click from being edited. */
function Overview({ events, loading, error, onOpen }: { events: ProgrammingEvent[]; loading: boolean; error?: string; onOpen: (e: Ev) => void }) {
  const groups = useGroups(events, "");
  if (loading) return error ? <Failure error={error} /> : <Loading what="Reading programming" />;
  return (
    <div className="prog">
      {!groups.length && (
        <div className="placeholder">
          <Zap size={20} strokeWidth={1.6} />
          <p>No programming in this project yet. Pick an event under Device Events to start.</p>
        </div>
      )}
      {groups.map((g) => (
        <section key={g.device.id} className="prog-group">
          <h3 className="h"><KindIcon kind={g.device.kind ?? "device"} driver={g.device.driver} />{g.device.name}
            <span className="dim small">{plural(g.events.length, "event")}</span></h3>
          {g.events.map((e) => {
            const off = e.lines.filter((l) => !l.enabled).length;
            return (
              <div key={e.event} className="event prog-card">
                <button className="event-head prog-open" onClick={() => onOpen({ owner: g.device.id, event: e.event })} title="Open this event">
                  <Zap size={12} strokeWidth={2} className="accent" />
                  <b>{e.event_name ?? `Event #${e.event}`}</b>
                  <span className="spread dim small">{plural(e.lines.length, "line")}{off ? `, ${off} disabled` : ""}</span>
                  <span className="prog-open-go small">Open</span>
                </button>
                <div className="code">{e.lines.map((l) => <CodeRow key={l.id} line={l} />)}</div>
              </div>
            );
          })}
        </section>
      ))}
    </div>
  );
}
