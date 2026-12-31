/** What the app's menus may ask about a backend action, from the registry's generated
 *  `ACTION_INFO`. Pure: no React, so keymap.ts and node checks can import it. Whether the
 *  Director is read-only, or what is selected, is the caller's `enabled(ctx)`. */

import { ACTION_INFO, type ActionInfo, type ActionName } from "../api/actions.gen.ts";

export type { ActionInfo, ActionName };

export const actionInfo = (name: ActionName): ActionInfo => ACTION_INFO[name];

/** It changes something: an MCP tool that isn't read-only or, for an action only the app
 *  offers, one that goes in the activity log. For those it is only as good as their
 *  `.logged()` in registry.rs: a few app-only ones (a camera login, the relay's setup) write
 *  without being logged. */
export function changes(name: ActionName): boolean {
  const a = ACTION_INFO[name];
  return a.tool === null ? a.logged : a.tool !== "read";
}

/** It may take something away (MCP clients are told so): worth a confirming step. */
export const destroys = (name: ActionName): boolean => ACTION_INFO[name].tool === "destructive";

/** About this computer or the whole server: a page pinned to one site may not call it. */
export const serverWide = (name: ActionName): boolean => ACTION_INFO[name].scope === "server";
