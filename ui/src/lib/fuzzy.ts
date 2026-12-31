/** Fuzzy matching for the command palette: every word typed must appear in the text, whole or
 *  as letters in order. A match at the start of the text beats one at the start of a word,
 *  which beats one inside a word, which beats letters spread out. 0 means no match. */

const isWordStart = (s: string, i: number) => i === 0 || !/[a-z0-9]/.test(s[i - 1]) || (/[a-z]/.test(s[i - 1]) && /[0-9]/.test(s[i]));

function word(q: string, t: string): number {
  if (t === q) return 4;
  const at = t.indexOf(q);
  if (at === 0) return 3;
  if (at > 0) {
    // A later word start for the same letters is the better reading ("tv" in "living tv").
    for (let i = at; i >= 0 && i < t.length; i = t.indexOf(q, i + 1)) {
      if (isWordStart(t, i)) return 2.5;
    }
    return 2;
  }
  // Letters in order: favour ones that land on word starts and run together.
  let ti = 0, starts = 0, runs = 0, last = -2, first = -1;
  for (const ch of q) {
    const i = t.indexOf(ch, ti);
    if (i < 0) return 0;
    if (first < 0) first = i;
    if (isWordStart(t, i)) starts++;
    if (i !== last + 1) runs++;
    last = i;
    ti = i + 1;
  }
  const spread = (last - first + 1) / q.length;
  return Math.max(0.1, 1 + starts / q.length - (runs - 1) * 0.15 - (spread - 1) * 0.05);
}

/** How well `query` matches `text`, 0 for not at all. */
export function score(query: string, text: string): number {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return 1;
  const t = text.toLowerCase();
  let total = 0;
  for (const w of words) {
    const s = word(w, t);
    if (!s) return 0;
    total += s;
  }
  // Shorter texts first among equals: "Kitchen" before "Kitchen Island Pendants".
  return total / words.length - Math.min(t.length, 200) * 0.001;
}

/** The best of a title and its other words; the title counts for more. */
export function scoreEntry(query: string, title: string, extra?: string): number {
  const a = score(query, title);
  const b = extra ? score(query, `${title} ${extra}`) * 0.7 : 0;
  return Math.max(a, b);
}
