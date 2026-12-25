/** The System page's live readings: load, memory and processes asked for every few seconds
 *  while the page is on screen, with a short history for the charts. */

import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, type ProcPoll } from "../../api";

export const LIVE_EVERY_MS = 5000;
/** About five minutes of samples. */
const KEEP = 60;

export interface Sample {
  at: number;
  load: number;
  /** Percent of memory programs hold. */
  memory: number;
  swap: number;
  /** Summed CPU share of every process, percent of one core. */
  cpu: number;
}

export interface Live {
  now: ProcPoll | null;
  history: Sample[];
  error: string | null;
  paused: boolean;
  setPaused: (p: boolean) => void;
  refresh: () => void;
}

export function useLive(key: unknown): Live {
  const [now, setNow] = useState<ProcPoll | null>(null);
  const [history, setHistory] = useState<Sample[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  const busy = useRef(false);

  const refresh = useCallback(() => {
    if (busy.current) return;
    busy.current = true;
    api.systemLive().then((p) => {
      setNow(p);
      setError(null);
      const m = p.memory;
      const sample: Sample = {
        at: Date.now(),
        load: p.load?.one ?? 0,
        memory: m.total_kb ? (m.used_kb / m.total_kb) * 100 : 0,
        swap: m.swap_total_kb ? ((m.swap_total_kb - m.swap_free_kb) / m.swap_total_kb) * 100 : 0,
        cpu: p.processes.reduce((s, x) => s + x.cpu, 0),
      };
      setHistory((h) => [...h.slice(-(KEEP - 1)), sample]);
    }, (e) => setError(errText(e))).finally(() => { busy.current = false; });
  }, []);

  // A different controller starts a fresh history.
  useEffect(() => { setHistory([]); setNow(null); }, [key]);

  useEffect(() => {
    if (paused) return;
    refresh();
    const t = setInterval(() => { if (document.visibilityState === "visible") refresh(); }, LIVE_EVERY_MS);
    return () => clearInterval(t);
  }, [paused, refresh, key]);

  return { now, history, error, paused, setPaused, refresh };
}
