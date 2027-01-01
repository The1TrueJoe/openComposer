// Keeping your place: each page's scroll positions while the window is open, so going back to a
// page finds it where it was, and the Design selection per controller across launches. The
// start view is the shell's to choose; this restores no page.

import { useEffect, useRef } from "react";

// ---- scroll -----------------------------------------------------------------------------

/** By page, each scroller's position, keyed by its place under the workspace. */
const kept = new Map<string, Map<string, number>>();

/** A selector for `el` from `root`, by child position: the same scroller on the page's next visit. */
function placeOf(el: Element, root: Element): string {
  const parts: string[] = [];
  for (let n: Element | null = el; n && n !== root; n = n.parentElement) {
    const p = n.parentElement;
    if (!p) break;
    parts.unshift(`:nth-child(${Array.prototype.indexOf.call(p.children, n) + 1})`);
  }
  return `:scope > ${parts.join(" > ")}`;
}

/** Remember where each scroller on `page` was, and put them back when the page shows again,
 *  once their content is tall enough (it may still be arriving). Touching the page stops it. */
export function useKeepScroll(page: string) {
  useEffect(() => {
    const work = document.querySelector(".work");
    if (!work || !page) return;
    const mine = kept.get(page) ?? new Map<string, number>();
    kept.set(page, mine);

    const pending = new Map(mine);
    let frame = 0;
    let frames = 0;
    const put = () => {
      for (const [at, top] of pending) {
        const el = work.querySelector<HTMLElement>(at);
        if (el && el.scrollHeight - el.clientHeight >= top) {
          el.scrollTop = top;
          pending.delete(at);
        }
      }
      // About a second and a half of frames for the content to arrive, then give up.
      if (pending.size && ++frames < 90) frame = requestAnimationFrame(put);
    };
    if (pending.size) frame = requestAnimationFrame(put);
    const stop = () => { pending.clear(); cancelAnimationFrame(frame); };

    const onScroll = (e: Event) => {
      if (e.target instanceof HTMLElement && e.target !== work) mine.set(placeOf(e.target, work), e.target.scrollTop);
    };
    work.addEventListener("scroll", onScroll, { capture: true, passive: true });
    work.addEventListener("wheel", stop, { capture: true, passive: true });
    work.addEventListener("pointerdown", stop, { capture: true });
    work.addEventListener("keydown", stop, { capture: true });
    return () => {
      stop();
      work.removeEventListener("scroll", onScroll, { capture: true });
      work.removeEventListener("wheel", stop, { capture: true });
      work.removeEventListener("pointerdown", stop, { capture: true });
      work.removeEventListener("keydown", stop, { capture: true });
    };
  }, [page]);
}

// ---- the Design selection -----------------------------------------------------------------

const key = (site: string) => `oc.last.${site}`;

/** The item selected in Design on `site`, kept in this browser: an item id, nothing else. */
export function useRememberSelection(site: string | null, entered: boolean, selected: number | null, select: (id: number) => void) {
  const restored = useRef<string | null>(null);
  useEffect(() => {
    if (!entered || !site || restored.current === site) return;
    restored.current = site;
    try {
      const v = JSON.parse(localStorage.getItem(key(site)) ?? "null") as { selected?: unknown } | null;
      if (typeof v?.selected === "number" && selected == null) select(v.selected);
    } catch { /* not remembered */ }
    // Only on entering a site: a later selection is the person's own.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [entered, site]);
  useEffect(() => {
    if (!entered || !site || restored.current !== site || selected == null) return;
    try { localStorage.setItem(key(site), JSON.stringify({ selected })); } catch { /* not remembered */ }
  }, [entered, site, selected]);
}
