/** The demo house (crates/opencomposer-core/src/demo.rs): a site the backend opens on its own
 *  pretend Director. Only its id lives here; the backend decides everything else. */

import type { Config } from "../api";

/** The demo site's id, as the backend saves it in memory (never in the config file). */
export const DEMO_ID = "demo";

/** The demo house is the site being worked on. */
export const inDemo = (config: Config) => config.active_director === DEMO_ID;
