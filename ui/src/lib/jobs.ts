/** Work that runs in the background of the window (a backup, a project read, driver downloads),
 *  for the status bar to name while it runs. Start one and call what comes back when it ends. */

import { useSyncExternalStore } from "react";

export interface Job { id: number; label: string; detail?: string }

let jobs: Job[] = [];
let next = 1;
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

/** A job is on the status bar until the returned function is called. */
export function startJob(label: string): () => void {
  const id = next++;
  jobs = [...jobs, { id, label }];
  emit();
  return () => { jobs = jobs.filter((j) => j.id !== id); emit(); };
}

/** Keep a job running for as long as the promise does. */
export function trackJob<T>(label: string, p: Promise<T>): Promise<T> {
  const done = startJob(label);
  return p.finally(done);
}

export function useJobs(): Job[] {
  return useSyncExternalStore((f) => { subs.add(f); return () => subs.delete(f); }, () => jobs);
}
