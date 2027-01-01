/** An event's script as a flowchart: one step per line that does something, and an arrow for
 *  every way the script can go from it (an If's yes and no, a While's loop and its way out, a
 *  Stop to the end). Only the graph; lib/flow.ts lays it out, pages/programming/ScriptChart.tsx
 *  draws it. Read-only: nothing here changes the script.
 *
 *  Else lines aren't steps of their own: they're where an If's "no" arrow goes. An If's AND/OR
 *  parts are in its text. */

import type { CodeLineView, LineRole } from "../api/types.ts";

export type StepKind = "start" | "end" | "command" | "if" | "while" | "comment" | "delay" | "stop" | "break" | "variable";

export interface Step {
  /** "start", "end", or the line's id as text. */
  id: string;
  kind: StepKind;
  text: string;
  /** The line's row in the script (for selecting it), -1 for start and end. */
  index: number;
  /** Disabled, or inside something disabled: it won't run. */
  off: boolean;
}

export interface Arrow {
  from: string;
  to: string;
  /** "yes"/"no" out of an If or While, "again" back to a While from the end of its body. */
  label: "yes" | "no" | "again" | null;
}

// The same reading of a line's kind as pages/programming/code.ts `roleOf` (kept here so this file
// runs under node with no app imports).
function role(l: CodeLineView): LineRole {
  if (l.role) return l.role;
  return ({ 2: "if", 3: "while", 4: "else", 5: "comment", 6: "operator" } as Record<number, LineRole>)[l.kind ?? 1] ?? "command";
}

/** The rows of the lines directly inside the block that runs from `start` to `end` at `depth`. */
function kids(lines: CodeLineView[], start: number, end: number, depth: number): number[] {
  const out: number[] = [];
  for (let i = start; i < end; i++) if (lines[i].depth === depth) out.push(i);
  return out;
}

function blockEnd(lines: CodeLineView[], i: number): number {
  let j = i + 1;
  while (j < lines.length && lines[j].depth > lines[i].depth) j++;
  return j;
}

export function scriptFlow(lines: CodeLineView[], event = "the event"): { steps: Step[]; arrows: Arrow[] } {
  const steps: Step[] = [{ id: "start", kind: "start", text: `When ${event}`, index: -1, off: false }];
  const arrows: Arrow[] = [];
  const at = new Map<string, Step>();
  let reachesEnd = false;
  const to = (from: string, target: string, label: Arrow["label"] = null) => {
    if (target === "end") reachesEnd = true;
    arrows.push({ from, to: target, label });
  };

  /** Steps for the block's lines, the last one leading to `next`; returns the block's first step
   *  (`next` itself when it has none). `out` is where a Break goes, `off` whether the block won't run. */
  const block = (start: number, end: number, depth: number, next: string, out: string | null, off: boolean): string => {
    let cur = next;
    // An Else seen (walking up) and the step after it, for the If above it.
    let pendingElse: { entry: string; after: string } | null = null;
    const rows = kids(lines, start, end, depth);
    for (let k = rows.length - 1; k >= 0; k--) {
      const i = rows[k], l = lines[i], r = role(l), e = blockEnd(lines, i);
      const lineOff = off || !l.enabled;
      if (r === "else") {
        pendingElse = { entry: block(i + 1, e, depth + 1, cur, out, lineOff), after: cur };
        continue;
      }
      if (r === "operator") continue;
      const id = String(l.id);
      const step: Step = { id, kind: r as StepKind, text: l.text.trim(), index: i, off: lineOff };
      steps.push(step);
      at.set(id, step);
      if (r === "if") {
        const after = pendingElse?.after ?? cur;
        // A disabled If doesn't run, and neither does its Else (offRows reads it the same way).
        if (pendingElse && lineOff) for (const s of steps) if (s.index > i && s.index < blockEnd(lines, blockEnd(lines, i))) s.off = true;
        to(id, block(i + 1, e, depth + 1, after, out, lineOff), "yes");
        to(id, pendingElse?.entry ?? after, "no");
      } else if (r === "while") {
        const body = block(i + 1, e, depth + 1, id, cur, lineOff);
        to(id, body, "yes");
        to(id, cur, "no");
      } else if (r === "stop") {
        to(id, "end");
      } else if (r === "break") {
        to(id, out ?? "end");
      } else {
        to(id, cur);
      }
      pendingElse = null;
      cur = id;
    }
    return cur;
  };

  to("start", block(0, lines.length, 0, "end", null, false));
  // The arrow back to a While from the last step of its body reads "again".
  for (const a of arrows) {
    const target = at.get(a.to);
    const source = at.get(a.from);
    if (target?.kind === "while" && source && source.index > target.index && a.label == null) a.label = "again";
  }
  if (reachesEnd) steps.push({ id: "end", kind: "end", text: "Done", index: -1, off: false });
  // Project order for the reader (ELK keeps its own order of layers anyway).
  steps.sort((a, b) => (a.id === "start" ? -1 : b.id === "start" ? 1 : a.id === "end" ? 1 : b.id === "end" ? -1 : a.index - b.index));
  return { steps, arrows };
}
