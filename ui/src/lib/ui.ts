/** Small helpers every pane would otherwise write for itself. No components here. */

import { useCallback, useEffect, useRef, useState } from "react";
import { errText, on, type Events } from "../api";
import { background } from "./perf";
import { ask, peek, questionKey } from "./query";

/** Class names, skipping the ones that are off: `cx("tw-row", sel && "sel")`. */
export const cx = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(" ");

/** A set with one member added or removed. New set, because React state is not mutated. */
export function toggleIn<T>(set: Set<T>, value: T): Set<T> {
  const next = new Set(set);
  if (next.has(value)) next.delete(value);
  else next.add(value);
  return next;
}

/** Listen to a backend event for as long as the component is mounted.
 *
 *  The handler is read through a ref so callers can pass an inline closure without
 *  re-subscribing on every render (and missing events in the gap). */
export function useBackendEvent<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void) {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void on(event, (p) => ref.current(p)).then((u) => {
      if (gone) u();
      else off = u;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, [event]);
}

/** Load something, keep showing the last answer while reloading (a project refresh after
 *  every approved change should not blank the pane), and drop answers that arrive out of order.
 *  A question asked before (same loader, same deps, same controller) starts from its last
 *  answer and is asked again behind it (lib/query); `reload` always asks afresh. */
export function useLoad<T>(load: () => Promise<T>, deps: readonly unknown[]) {
  const key = questionKey(load, deps);
  const [state, setState] = useState<{ data?: T; error?: string; loading: boolean }>(() => ({ data: peek<T>(key), loading: true }));
  const seq = useRef(0);
  // The caller's `deps` decide when `load` is a different question, not `load`'s identity.
  const run = useCallback((fresh: boolean) => {
    const n = ++seq.current;
    const last = peek<T>(key);
    setState((s) => ({ ...s, data: last ?? s.data, loading: true }));
    const go = () => ask(key, load, fresh);
    // With an answer on screen, asking again is background work nobody waits for.
    (last !== undefined ? background(go) : go()).then(
      (data) => { if (n === seq.current) setState({ data, loading: false }); },
      (e) => { if (n === seq.current) setState((s) => ({ data: s.data, error: errText(e), loading: false })); },
    );
  }, deps);
  useEffect(() => run(false), [run]);
  const reload = useCallback(() => run(true), [run]);
  return { ...state, reload };
}

export function time(iso: string): string {
  return new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function dateTime(iso: string): string {
  const d = new Date(iso);
  return `${d.toLocaleDateString()} ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
}

/** "3 min ago", for things that happened recently enough that the clock time is noise. */
export function ago(iso: string, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (s < 45) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(iso).toLocaleDateString();
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export async function copy(text: string): Promise<void> {
  await navigator.clipboard.writeText(text);
}

/** Whether a key event should be left to the text field it happened in. */
export function typing(e: KeyboardEvent | React.KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  return !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable);
}

export const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
export const modKey = isMac ? "⌘" : "Ctrl";

/** A setting shown with its new value at once while the save is on the way, back to
 *  the old one if the save fails. `actual` is the saved value, from config or a load;
 *  when it changes the asked value gives way to it. */
export function useAsked<T>(actual: T): [T, (v: T, save: () => Promise<unknown>) => Promise<unknown>] {
  const [asked, setAsked] = useState<{ v: T } | null>(null);
  useEffect(() => { setAsked(null); }, [actual]);
  const put = useCallback((v: T, save: () => Promise<unknown>) => {
    setAsked({ v });
    return save().catch((e) => { setAsked(null); throw e; });
  }, []);
  return [asked ? asked.v : actual, put];
}
