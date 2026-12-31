/** What the app's menus may ask about a backend action, from the registry's generated
 *  `ACTION_INFO`. Pure: no React, so keymap.ts and node checks can import it. Whether the
 *  Director is read-only, or what is selected, is the caller's `enabled(ctx)`. */

import { ACTION_INFO, type ActionInfo, type ActionName } from "../api/actions.gen.ts";

export type { ActionInfo, ActionName };

export const actionInfo = (name: ActionName): ActionInfo => ACTION_INFO[name];

/** It changes something, here or on the controller. Every action says so in registry.rs
 *  (its tool's hints, or `.does(..)`), so there is no guessing here. */
export const changes = (name: ActionName): boolean => ACTION_INFO[name].effect !== "read";

/** It may take something away: worth a confirming step. */
export const destroys = (name: ActionName): boolean => ACTION_INFO[name].effect === "destructive";

/** About this computer or the whole server: a page pinned to one site may not call it. */
export const serverWide = (name: ActionName): boolean => ACTION_INFO[name].scope === "server";
