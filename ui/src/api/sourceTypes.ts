/** What a room's sources offer and their artwork (`list_source_content`, `source_artwork`). */

import type { CommandParam } from "./types";

/** One command a pick sends, in order (the room's select, then a tuner's SET_CHANNEL). */
export interface SourceStep {
  device: number;
  command: string;
  params: CommandParam[];
}

/** An app, channel, station or favorite to pick inside a source. */
export interface SourceContentItem {
  kind: "app" | "channel" | "station" | "favorite";
  /** `app:<proxy>`, `channel:<idmedia>`, `favorite:<item>`: what play_source_content takes. */
  key: string;
  name: string;
  /** A channel or station number. */
  number?: string;
  detail?: string;
  /** An artwork key for `source_artwork`. */
  artwork?: string;
  steps: SourceStep[];
}

/** A media service's own screen (an app grid the device fills); listed only. */
export interface SourceBrowse {
  proxy: number;
  screen: string;
  label?: string;
  command: string;
}

export interface SourceEntry {
  id: number;
  name: string;
  menu: "watch" | "listen";
  driver: string | null;
  artwork?: string;
  /** For an app's minidriver: the source it opens on. */
  app_of?: number;
  tuner: boolean;
  content: SourceContentItem[];
  browse?: SourceBrowse[];
}

export interface SourceContent {
  room: number | null;
  sources: SourceEntry[];
  favorites: SourceContentItem[];
  notes: string[];
}

export interface SourceArtwork {
  item?: number | null;
  /** The artwork key; null when the item has none. */
  art: string | null;
  /** Where openComposer saved it. */
  path?: string;
  mime?: string;
  bytes?: number;
  data_url?: string;
}
