/** Installed Claude Code and Codex CLIs, shared across the agent surfaces. The backend checks
 *  the machine on every request, so a manual refresh or returning focus finds a CLI installed
 *  while the app is open. */

import { useCallback, useEffect, useState } from "react";
import { api, type ProviderStatus } from "../api";

type Listener = (providers: ProviderStatus[]) => void;

let cached: ProviderStatus[] | null = null;
let inflight: Promise<ProviderStatus[]> | null = null;
let focusBound = false;
const listeners = new Set<Listener>();

function publish(providers: ProviderStatus[]) {
  cached = providers;
  listeners.forEach((listener) => listener(providers));
}

function refreshProviders(): Promise<ProviderStatus[]> {
  inflight ??= api.agentProviders().then(
    (providers) => {
      inflight = null;
      publish(providers);
      return providers;
    },
    (error) => {
      inflight = null;
      throw error;
    },
  );
  return inflight;
}

export function useProviders(): { providers: ProviderStatus[] | null; loading: boolean; refresh: () => Promise<void> } {
  const [providers, setProviders] = useState<ProviderStatus[] | null>(cached);
  const [loading, setLoading] = useState(inflight != null);
  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      await refreshProviders();
    } catch {
      publish([]);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    const listener: Listener = (providers) => {
      setProviders(providers);
      setLoading(false);
    };
    listeners.add(listener);
    if (!focusBound && typeof window !== "undefined") {
      focusBound = true;
      window.addEventListener("focus", (event: FocusEvent) => {
        if (event.type === "focus") void refreshProviders().catch(() => {});
      });
    }
    if (!cached) void refresh();
    else if (inflight) setLoading(true);
    return () => { listeners.delete(listener); };
  }, [refresh]);

  return { providers, loading, refresh };
}
