/** A page's tabs, kept in the app's place (`shell.place`) rather than in the page, so the back
 *  and forward buttons, the menus, the palette and links from other pages can open a tab. */

import type { View } from "./nav";
import type { Shell } from "./shell";

/** The tab on screen (the asked-for one if the page has it, else `first`) and a way to switch. */
export function usePageTab<T extends string>(shell: Shell, view: View, ids: readonly T[], first: T): [T, (t: T) => void] {
  const asked = shell.place.view === view ? shell.place.tab : null;
  const tab = asked && (ids as readonly string[]).includes(asked) ? (asked as T) : first;
  return [tab, (t: T) => shell.go(view, t)];
}
