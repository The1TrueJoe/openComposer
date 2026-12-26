/** What a room's sources offer (apps, channels, stations) and their artwork, asked once per run
 *  and shared by every screen that shows them. Artwork comes from openComposer as data URLs:
 *  the web view never loads a picture from the network itself. */

import { useEffect, useState } from "react";
import { api, on, type ConnectionDef, type ShortItem, type SourceContent, type SourceContentItem, type SourceEntry } from "../api";

const arts = new Map<string, Promise<string | null>>();
const contents = new Map<number, Promise<SourceContent | null>>();
const listeners = new Set<() => void>();

// Item ids and channel lists belong to the project: asked again when it changes.
void on("project-changed", () => {
  contents.clear();
  for (const k of [...arts.keys()]) if (k.startsWith("item:")) arts.delete(k);
  listeners.forEach((f) => f());
});

function artOf(art: string | null | undefined, item: number | null | undefined): [string, Promise<string | null>] | null {
  const key = art ? `art:${art}` : item != null ? `item:${item}` : null;
  if (!key) return null;
  let p = arts.get(key);
  if (!p) {
    p = api.sourceArtwork(art ? { art } : { item: item! }).then((r) => r.data_url ?? null, () => null);
    arts.set(key, p);
  }
  return [key, p];
}

/** A picture as a data URL: by artwork key, else the one navigators show for `item`. Null when
 *  there is none, undefined while asking. */
export function useArt(art: string | null | undefined, item?: number | null): string | null | undefined {
  const [got, setGot] = useState<{ key: string; url: string | null } | null>(null);
  const key = art ? `art:${art}` : item != null ? `item:${item}` : null;
  useEffect(() => {
    const a = artOf(art, item);
    if (!a) return;
    let gone = false;
    void a[1].then((url) => { if (!gone) setGot({ key: a[0], url }); });
    return () => { gone = true; };
  }, [key]);
  if (!key) return null;
  return got?.key === key ? got.url : undefined;
}

/** A room's sources with their apps, channels and stations; null when it can't be asked,
 *  undefined while asking. */
export function useSourceContent(room: number | null | undefined): SourceContent | null | undefined {
  const [got, setGot] = useState<{ room: number; c: SourceContent | null } | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const f = () => setTick((t) => t + 1);
    listeners.add(f);
    return () => { listeners.delete(f); };
  }, []);
  useEffect(() => {
    if (room == null) return;
    let gone = false;
    let p = contents.get(room);
    if (!p) {
      p = api.sourceContent({ room }).catch(() => null);
      contents.set(room, p);
    }
    void p.then((c) => { if (!gone) setGot({ room, c }); });
    return () => { gone = true; };
  }, [room, tick]);
  if (room == null) return null;
  return got?.room === room ? got.c : undefined;
}

/** A source by id, from a room's content. */
export const sourceIn = (c: SourceContent | null | undefined, id: number): SourceEntry | undefined => c?.sources.find((s) => s.id === id);

/** What a source lists to pick: its apps, channels and stations, in that order. */
export function pickable(s: SourceEntry | undefined): SourceContentItem[] {
  if (!s) return [];
  const rank = { app: 0, channel: 1, station: 2, favorite: 3 } as const;
  return [...s.content].sort((a, b) => rank[a.kind] - rank[b.kind]);
}

/** The device wired to a matrix port (matrixPorts' key is a connection id, or the driver's own
 *  option, matched to a connection by name). */
export function wiredTo(connections: ConnectionDef[], role: "input" | "output", port: { key: string; label: string }): ShortItem | null {
  const mine = connections.filter((c) => c.role === role);
  const c = mine.find((x) => String(x.id) === port.key) ?? mine.find((x) => x.name.toLowerCase() === port.label.toLowerCase());
  return c?.connected_to[0]?.device ?? null;
}
