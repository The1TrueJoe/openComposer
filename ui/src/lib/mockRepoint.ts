/** Re-pointing programming for the fixture backend (mock.ts), shaped like
 *  crates/c4-ops/src/repoint.rs: lines on one device move to the item of another device that
 *  runs the same driver or proxy file. Top-level lines only; the fixture's tests carry no target. */

import type { CodeLineView, EditedLine, Op, RepointCandidate, RepointLine, RepointPlan } from "../api/types";
import type { MProject } from "./fixtures";

const family = (p: MProject, id: number): [number, string][] => {
  const it = p.items.get(id);
  if (!it) return [];
  const out: [number, string][] = [[id, it.driver ?? ""]];
  if (it.kind === "device") for (const c of it.children) { const ch = p.items.get(c); if (ch?.kind === "proxy") out.push([c, ch.driver ?? ""]); }
  return out;
};

const pairUp = (from: [number, string][], to: [number, string][]) => {
  const used = new Set<number>(), out = new Map<number, [number, string]>();
  for (const [a, d] of from) {
    const hit = d ? to.find(([b, e]) => e.toLowerCase() === d.toLowerCase() && !used.has(b)) : undefined;
    if (hit) { used.add(hit[0]); out.set(a, [hit[0], d]); }
  }
  return out;
};

const roomOf = (p: MProject, id: number): string | null => {
  for (let it = p.items.get(id); it; it = it.parent != null ? p.items.get(it.parent) : undefined) if (it.kind === "room") return it.name;
  return null;
};

export function repointCandidates(p: MProject, from: number): RepointCandidate[] {
  const fa = family(p, from), mine = new Set(fa.map(([x]) => x));
  const out: RepointCandidate[] = [];
  for (const it of p.items.values()) {
    if (it.kind !== "device" && it.kind !== "proxy") continue;
    // A device's only proxy is offered as the device.
    const parent = it.parent != null ? p.items.get(it.parent) : undefined;
    if (it.kind === "proxy" && parent?.kind === "device" && parent.children.filter((c) => p.items.get(c)?.kind === "proxy").length === 1) continue;
    const theirs = family(p, it.id);
    if (theirs.some(([x]) => mine.has(x))) continue;
    const first = [...pairUp(fa, theirs).values()][0];
    if (!first) continue;
    const same = !!fa[0][1] && (it.driver ?? "").toLowerCase() === fa[0][1].toLowerCase();
    out.push({ id: it.id, name: it.name, room: roomOf(p, it.id), driver: same ? fa[0][1] : first[1], same_driver: same });
  }
  return out.sort((a, b) => Number(b.same_driver) - Number(a.same_driver) || (a.room ?? "").localeCompare(b.room ?? "") || a.name.localeCompare(b.name));
}

type Planned = RepointPlan & { edits: { device: number; event: number; id: number; line: EditedLine }[] };

export function repointPlan(p: MProject, from: number, to: number): Planned {
  const name = (id: number) => p.items.get(id)?.name ?? `#${id}`;
  if (from === to) throw "pick two different devices: the lines already use this one";
  const fa = family(p, from), fb = family(p, to), pairs = pairUp(fa, fb);
  if (!pairs.size) throw `“${name(from)}” and “${name(to)}” aren't the same type of device, so its commands and tests wouldn't fit. Pick a device that runs the same driver or proxy, or swap the driver instead.`;
  const inA = new Set(fa.map(([x]) => x));
  const lines: RepointLine[] = [], edits: Planned["edits"] = [];
  let own = 0;
  for (const [key, code] of p.programming) {
    const [d, e] = key.split(":").map(Number);
    if (inA.has(d) && code.length) own++;
    const owner = name(d), event_name = p.catalog.get(d)?.events[e] ?? `event ${e}`;
    for (const l of code as CodeLineView[]) {
      if (l.target == null || !inA.has(l.target)) continue;
      const pair = pairs.get(l.target);
      const commands = pair ? p.catalog.get(pair[0])?.commands ?? [] : [];
      const skipped = !pair ? `“${name(to)}” doesn't run ${fa.find(([x]) => x === l.target)?.[1] || "its driver"}, which this line needs`
        : l.command && commands.length && !commands.some((c) => c.name === l.command) ? `“${name(pair[0])}” has no command ${l.command}` : null;
      const display = l.display ?? l.text;
      const after = skipped || !pair ? null : display.replace(/\bNAME\b/g, name(pair[0]));
      lines.push({ device: d, event: e, owner, event_name, id: l.id, part: false, role: l.role ?? "command", before: l.text, after, skipped });
      if (pair && !skipped && l.command) edits.push({ device: d, event: e, id: l.id, line: { op: "add_code", target: pair[0], command: l.command, params: l.params ?? [], display } });
    }
  }
  const notes: string[] = [];
  if (own) notes.push(`“${name(from)}” has programming under ${own === 1 ? "one event" : `${own} events`} of its own; ${own === 1 ? "it stays" : "they stay"} on “${name(from)}”. Copy it to “${name(to)}” separately if that should do the same.`);
  if (!lines.length) notes.push(`No programming acts on “${name(from)}”: there is nothing to re-point.`);
  const moved = lines.filter((l) => !l.skipped).length;
  return {
    from, to, from_name: name(from), to_name: name(to), pairs: [...pairs].map(([a, [b, driver]]) => ({ from: a, to: b, driver })),
    lines, moved, skipped: lines.length - moved, notes, edits,
  };
}

/** The ops the approval carries. */
export const repointOps = (plan: Planned): Op[] => plan.edits.map((x): Op => ({ op: "edit_code", ...x }));
