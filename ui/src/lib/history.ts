/** Undo and redo from the keyboard, over the approvals list: undo proposes the reverse of the
 *  newest change not yet undone, redo undoes the newest undo, as long as nothing new was
 *  changed after it. Each still goes through an approval card like any other change. */

import type { Approval } from "../api";

type Kind = "change" | "undo" | "redo";

function kindOf(a: Approval, byId: Map<string, Approval>): Kind {
  if (!a.undo_of) return "change";
  return byId.get(a.undo_of)?.undo_of ? "redo" : "undo";
}

/** Applied changes to one Director, newest first. */
function applied(approvals: Approval[], director: string): Approval[] {
  const when = (a: Approval) => a.decided ?? a.created;
  return approvals
    .filter((a) => a.director_id === director && a.status === "applied")
    .sort((a, b) => (when(a) < when(b) ? 1 : when(a) > when(b) ? -1 : 0));
}

const canUndo = (a: Approval) => !!a.undo && a.undo.changes > 0 && !a.undo.undone_by;

/** The change Undo takes back: the newest change or redo that can still be undone. */
export function undoTarget(approvals: Approval[], director: string | null): Approval | null {
  if (!director) return null;
  const byId = new Map(approvals.map((a) => [a.id, a]));
  for (const a of applied(approvals, director)) {
    if (kindOf(a, byId) === "undo" || a.undo?.undone_by) continue;
    return canUndo(a) ? a : null;
  }
  return null;
}

/** The undo Redo takes back: the newest one still standing, if no new change came after it. */
export function redoTarget(approvals: Approval[], director: string | null): Approval | null {
  if (!director) return null;
  const byId = new Map(approvals.map((a) => [a.id, a]));
  for (const a of applied(approvals, director)) {
    const k = kindOf(a, byId);
    if (k === "change") return null;
    if (k === "undo" && canUndo(a)) return a;
  }
  return null;
}
