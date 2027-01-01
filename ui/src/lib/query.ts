// The answers `useLoad` got, kept by question, so a page or item seen before draws at once from
// its last answer while the backend is asked again (stale-while-revalidate), and panes asking the
// same question at the same time share one call. A question is the loader's code, its deps (the
// hook's own contract: the deps say when the question changes) and the open controller.
// Everything is dropped when the controller changes. Only loaders go through here, never writes.

const MAX = 300;

interface Entry {
  data: unknown;
  /** Which ask wrote it: an older ask that answers late must not replace a newer answer. */
  n: number;
}

const answers = new Map<string, Entry>();
const asking = new Map<string, Promise<unknown>>();
let asks = 0;
let scope = "";

/** The open controller. A different one drops every answer: they were about its project. */
export function setScope(id: string | null | undefined) {
  if ((id ?? "") === scope) return;
  scope = id ?? "";
  forget();
}

export function forget() {
  answers.clear();
  asking.clear();
}

// Objects and functions in deps are told apart by identity: equal-looking objects may be
// different questions, and a fresh object each render just means no reuse, never a wrong one.
const ids = new WeakMap<object, number>();
let nextId = 0;
function part(v: unknown): string {
  if (v === null || v === undefined) return String(v);
  if (typeof v === "object" || typeof v === "function") {
    let i = ids.get(v as object);
    if (i == null) ids.set(v as object, (i = ++nextId));
    return `#${i}`;
  }
  return `${typeof v}:${String(v)}`;
}

export function questionKey(load: () => unknown, deps: readonly unknown[]): string {
  return `${scope}|${load.toString()}|${deps.map(part).join(",")}`;
}

/** The last answer to a question, if there is one. */
export function peek<T>(key: string): T | undefined {
  const e = answers.get(key);
  if (!e) return undefined;
  // Most recently used last, so the oldest go first when the map is full.
  answers.delete(key);
  answers.set(key, e);
  return e.data as T;
}

/** Ask a question: joins the call already asking it unless `fresh` (after a change, an answer
 *  that set out before it is out of date). */
export function ask<T>(key: string, load: () => Promise<T>, fresh: boolean): Promise<T> {
  if (!fresh) {
    const p = asking.get(key);
    if (p) return p as Promise<T>;
  }
  const n = ++asks;
  const at = scope;
  const p: Promise<T> = load().then((data) => {
    const had = answers.get(key);
    if (at === scope && (!had || had.n < n)) {
      answers.delete(key);
      answers.set(key, { data, n });
      while (answers.size > MAX) answers.delete(answers.keys().next().value!);
    }
    return data;
  });
  asking.set(key, p);
  const done = () => { if (asking.get(key) === p) asking.delete(key); };
  p.then(done, done);
  return p;
}
