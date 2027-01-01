/** The System page's live readings: load, memory and processes, with a short history for the
 *  charts. The backend reads the controller (its system manager has no push) once for every
 *  window and sends each reading as `system-live`; the page watches while it is on screen. */

import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, on, type ProcPoll } from "../../api";

/** How often the backend reads; for the button's tip. */
export const LIVE_EVERY_MS = 5000;
/** A watch keeps the backend reading for a minute; renewed as readings arrive. */
const RENEW_MS = 30_000;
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

export function useLive(key: string | undefined): Live {
  const [now, setNow] = useState<ProcPoll | null>(null);
  const [history, setHistory] = useState<Sample[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  const busy = useRef(false);
  const renewed = useRef(0);

  const take = useCallback((p: ProcPoll) => {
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
  }, []);

  /** Read now and keep the backend's reader going. */
  const refresh = useCallback(() => {
    if (busy.current) return;
    busy.current = true;
    renewed.current = Date.now();
    api.systemLiveWatch().then(take, (e) => setError(errText(e))).finally(() => { busy.current = false; });
  }, [take]);

  // A different controller starts a fresh history.
  useEffect(() => { setHistory([]); setNow(null); }, [key]);

  useEffect(() => {
    if (paused || !key) return;
    const shown = () => document.visibilityState === "visible";
    if (shown()) refresh();
    const offs = [
      on("system-live", (e) => {
        if (e.director !== key || !shown()) return;
        if (e.poll) take(e.poll);
        else if (e.error) setError(e.error);
        // Renewed from the readings themselves: a page that has gone lets the reader stop.
        if (Date.now() - renewed.current > RENEW_MS) refresh();
      }),
      on("resync", () => { if (shown()) refresh(); }),
    ];
    const back = () => { if (shown()) refresh(); };
    document.addEventListener("visibilitychange", back);
    return () => {
      document.removeEventListener("visibilitychange", back);
      offs.forEach((p) => void p.then((off) => off()));
    };
  }, [paused, refresh, take, key]);

  return { now, history, error, paused, setPaused, refresh };
}
