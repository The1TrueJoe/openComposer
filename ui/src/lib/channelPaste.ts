/** Channels pasted as lines of "number name" (from a provider's lineup, a spreadsheet, another
 *  tuner), read into channels and checked against what the tuner already has. No UI here:
 *  pages/design/Channels.tsx shows the result and proposes it. */

import type { Channel, ChannelSpec } from "../api/types.ts";

export type PasteRow =
  | { line: number; status: "new"; spec: ChannelSpec }
  /** The tuner has it already (same number and name): left out. */
  | { line: number; status: "have"; spec: ChannelSpec; id: number }
  /** Said twice in the paste: the first one counts. */
  | { line: number; status: "again"; spec: ChannelSpec }
  | { line: number; status: "unread"; text: string };

// A number (5, 101.1, 7-1, 1080) then a separator: a tab, comma, semicolon, " - ", or spaces.
const LINE = /^\s*(\d[\d.\-]*)\s*(?:[\t,;|]|\s-\s|\s)\s*(.+?)\s*$/;

const key = (s: ChannelSpec) => `${s.channel.trim().toLowerCase()}\u0000${s.name.trim().toLowerCase()}`;

export function readPaste(text: string, have: Pick<Channel, "id" | "name" | "channel">[]): PasteRow[] {
  const known = new Map(have.map((c) => [key(c), c.id]));
  const seen = new Set<string>();
  const out: PasteRow[] = [];
  text.split(/\r?\n/).forEach((raw, i) => {
    if (!raw.trim()) return;
    const m = LINE.exec(raw);
    // A trailing separator (a spreadsheet's empty genre column) stays out of the name.
    const name = m?.[2].replace(/[\t,;|]+$/, "").trim();
    if (!m || !name) return void out.push({ line: i + 1, status: "unread", text: raw.trim() });
    const spec: ChannelSpec = { channel: m[1].replace(/[.\-]+$/, ""), name };
    const k = key(spec);
    const id = known.get(k);
    if (id != null) out.push({ line: i + 1, status: "have", spec, id });
    else if (seen.has(k)) out.push({ line: i + 1, status: "again", spec });
    else out.push({ line: i + 1, status: "new", spec });
    seen.add(k);
  });
  return out;
}

/** The channels of `from` that `to` doesn't have yet (same number and name), in `from`'s order. */
export function missing(from: Channel[], to: Pick<Channel, "name" | "channel">[]): Channel[] {
  const have = new Set(to.map(key));
  const seen = new Set<string>();
  return from.filter((c) => {
    const k = key(c);
    if (have.has(k) || seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}
