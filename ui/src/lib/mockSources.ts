/** The fixture backend's source content (mock.ts): a streaming player with apps wired to its App
 *  inputs, a cable box with a channel list, and artwork for them, as list_source_content and
 *  source_artwork answer. The pictures are plain tiles drawn here; the app and channel names are
 *  made up. */

import type { SourceContent, SourceContentItem, SourceEntry, SourceStep } from "../api/sourceTypes";
import type { Channel } from "../api/types";
import type { MBinding, MDevice, MItem } from "./fixtures";

/** Ids the fixture adds (mock.ts): the Living Room's player and its apps, its cable box, and a
 *  second player feeding the Theater matrix. */
export const SRC = {
  player: 150, playerProxy: 151, appsService: 152, switcher: 153,
  apps: [[154, 155, "Harbor Movies"], [156, 157, "Pebble Kids"], [158, 159, "Lumen Music"], [160, 161, "Summit Sports"], [166, 167, "Atlas News"], [168, 169, "Northline TV"]] as [number, number, string][],
  cable: 164, cableProxy: 165, theaterPlayer: 162, theaterPlayerProxy: 163,
};

// ---- the pictures -----------------------------------------------------------------------------

const tile = (bg: string, inner: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120"><rect width="120" height="120" rx="22" fill="${bg}"/>${inner}</svg>`;
const word = (t: string, y: number, size: number, fill = "#fff") =>
  `<text x="60" y="${y}" font-family="Helvetica, Arial, sans-serif" font-size="${size}" font-weight="700" text-anchor="middle" fill="${fill}">${t}</text>`;

const APP_TILES: Record<string, string> = {
  "Harbor Movies": tile("#0f5c63", `<rect x="30" y="38" width="60" height="44" rx="6" fill="none" stroke="#fff" stroke-width="6"/><path d="M54 50l16 10-16 10z" fill="#fff"/>`),
  "Pebble Kids": tile("#e8873a", `<circle cx="44" cy="66" r="14" fill="#fff"/><circle cx="74" cy="56" r="18" fill="#fff" opacity=".85"/><circle cx="70" cy="84" r="8" fill="#fff" opacity=".7"/>`),
  "Lumen Music": tile("#3f3d9e", `<path d="M50 84V40l34-8v42" fill="none" stroke="#fff" stroke-width="6" stroke-linejoin="round"/><circle cx="42" cy="84" r="10" fill="#fff"/><circle cx="76" cy="76" r="10" fill="#fff"/>`),
  "Summit Sports": tile("#2f7d4a", `<path d="M22 88l26-40 14 20 10-14 26 34z" fill="#fff"/>`),
  "Atlas News": tile("#8a3b32", `<circle cx="60" cy="60" r="30" fill="none" stroke="#fff" stroke-width="6"/><path d="M30 60h60M60 30c-14 16-14 44 0 60M60 30c14 16 14 44 0 60" fill="none" stroke="#fff" stroke-width="4"/>`),
  "Northline TV": tile("#1f4e79", `<path d="M38 84V36l44 48V36" fill="none" stroke="#fff" stroke-width="9" stroke-linejoin="round"/>`),
};
const PLAYER_TILE = tile("#2b2f3a", `<rect x="22" y="34" width="76" height="46" rx="8" fill="none" stroke="#fff" stroke-width="6"/><path d="M52 47l18 10-18 10z" fill="#fff"/><path d="M44 92h32" stroke="#fff" stroke-width="6" stroke-linecap="round"/>`);
const CABLE_TILE = tile("#3a4250", `<rect x="18" y="46" width="84" height="30" rx="6" fill="none" stroke="#fff" stroke-width="6"/><circle cx="34" cy="61" r="4" fill="#7fe0a0"/><path d="M50 61h36" stroke="#fff" stroke-width="5" stroke-linecap="round"/>`);
const SAT_TILE = tile("#4a3a66", `<path d="M34 80a30 30 0 0 1 36-48" fill="none" stroke="#fff" stroke-width="7" stroke-linecap="round"/><circle cx="74" cy="44" r="8" fill="#fff"/><path d="M40 90h40" stroke="#fff" stroke-width="6" stroke-linecap="round"/>`);

/** The cable box's channels: number, name, colour. */
const CHANNELS: [string, string, string, string][] = [
  ["2", "Northline 2", "#1f4e79", "N2"], ["4", "Bay News 4", "#8a3b32", "BAY"], ["7", "Harbor Sports", "#2f7d4a", "HS"],
  ["12", "Pebble Kids", "#e8873a", "PK"], ["31", "Summit Movies", "#0f5c63", "SM"], ["48", "Lumen Music", "#3f3d9e", "LM"],
  ["62", "Atlas Weather", "#4f6d8f", "AW"], ["105", "Cedar Home", "#7a5b3a", "CH"],
];
const channelTile = (number: string, mark: string, bg: string) => tile(bg, word(mark, 66, mark.length > 2 ? 30 : 36) + word(number, 96, 18, "rgba(255,255,255,.8)"));

/** Artwork key → picture. */
const ART = new Map<string, string>();
const driverArt = (stem: string) => `driver:${stem}/icons/device/experience_300.png`;
/** Item → artwork key (a device's applies to its proxies). */
const ITEM_ART = new Map<number, string>();
{
  const put = (key: string, svg: string, ...items: number[]) => { ART.set(key, svg); items.forEach((i) => ITEM_ART.set(i, key)); };
  put(driverArt("streaming_player"), PLAYER_TILE, SRC.player, SRC.playerProxy, SRC.appsService, SRC.switcher, SRC.theaterPlayer, SRC.theaterPlayerProxy);
  put(driverArt("cable_box_ip"), CABLE_TILE, SRC.cable, SRC.cableProxy);
  put(driverArt("directv_genie"), SAT_TILE, 64, 65);
  for (const [dev, proxy, name] of SRC.apps) put(driverArt(`um_${name.toLowerCase().replace(/\W+/g, "_")}`), APP_TILES[name], dev, proxy);
  for (const [n, , bg, mark] of CHANNELS) ART.set(`url:http://192.168.1.64/logos/${n}.png`, channelTile(n, mark, bg));
}

const dataUrl = (svg: string) => `data:image/svg+xml;base64,${btoa(svg)}`;

/** source_artwork: by key, or the picture navigators show for an item. */
export function mockArtwork(art: string | undefined, item: number | undefined) {
  const key = art ?? (item != null ? ITEM_ART.get(item) : undefined) ?? null;
  const svg = key ? ART.get(key) : undefined;
  if (!key || !svg) {
    if (art) throw `“${art}” isn't an artwork reference openComposer gave out`;
    return { item: item ?? null, art: null };
  }
  const name = key.replace(/\W+/g, "_").slice(-40);
  return { item: item ?? null, art: key, path: `/Users/you/Library/Application Support/openComposer/artwork/${name}.img`, mime: "image/svg+xml", bytes: svg.length, data_url: dataUrl(svg) };
}

/** The cable box's channel records, with their logos. */
export function mockCableChannels(): Channel[] {
  return CHANNELS.map(([n, name], i): Channel => ({ id: 200 + i, device: SRC.cableProxy, kind: "video", name, channel: n, genre: "", description: "", audio_only: false,
    image: `http://192.168.1.64/logos/${n}.png` }));
}

// ---- the fixture's items ----------------------------------------------------------------------

/** What mock.ts adds for these: items, driver definitions and connections. */
export function sourceFixture(): { items: MItem[]; catalog: [number, Partial<MDevice>][]; bindings: MBinding[] } {
  const items: MItem[] = [];
  const it = (id: number, name: string, kind: "device" | "proxy", parent: number, driver: string) => items.push({ id, name, kind, parent, children: [], driver, properties: {} });
  it(SRC.player, "Living Streamer", "device", 10, "streaming_player.c4z");
  // The player proxy first: it's the one a room selects.
  it(SRC.playerProxy, "Living Streamer", "proxy", SRC.player, "media_player.c4i");
  it(SRC.appsService, "Streamer Apps", "proxy", SRC.player, "media_service.c4i");
  it(SRC.switcher, "Streamer App Switcher", "proxy", SRC.player, "avswitch.c4i");
  for (const [dev, proxy, name] of SRC.apps) {
    it(dev, `${name} (Universal)`, "device", 10, `um_${name.toLowerCase().replace(/\W+/g, "_")}.c4z`);
    it(proxy, name, "proxy", dev, "media_player.c4i");
  }
  it(SRC.cable, "Living Cable", "device", 10, "cable_box_ip.c4z");
  it(SRC.cableProxy, "Living Cable", "proxy", SRC.cable, "cable.c4i");
  it(SRC.theaterPlayer, "Theater Streamer", "device", 12, "streaming_player.c4z");
  it(SRC.theaterPlayerProxy, "Theater Streamer", "proxy", SRC.theaterPlayer, "media_player.c4i");
  const hdmiOut = [{ id: 2000, name: "HDMI OUT", consumer: false, classes: ["HDMI"] }];
  const catalog: [number, Partial<MDevice>][] = [
    [SRC.player, { manufacturer: "Example", model: "Streamer 4K", driver_name: "Streaming Player", control_method: "IP", proxies: ["media_service", "media_player", "avswitch"], connections: hdmiOut }],
    [SRC.switcher, { model: "AV Switch", driver_name: "AV Switch",
      connections: SRC.apps.map((_, i) => ({ id: 3101 + i, name: `App ${i + 1}`, consumer: true, classes: ["RF_MINI_APP"] })) }],
    ...SRC.apps.map(([dev, proxy, name]): [number, Partial<MDevice>][] => [
      [dev, { manufacturer: "Example", model: name, driver_name: `${name} (Universal)`, control_method: "IP", proxies: ["media_player"] }],
      [proxy, { model: "Media Player", driver_name: "Media Player", connections: [{ id: 3101, name: "App", consumer: false, classes: ["RF_MINI_APP"] }] }],
    ]).flat(),
    [SRC.cable, { manufacturer: "Example", model: "Cable Box", driver_name: "Cable Box IP", control_method: "IP", proxies: ["cable"], connections: hdmiOut }],
    [SRC.theaterPlayer, { manufacturer: "Example", model: "Streamer 4K", driver_name: "Streaming Player", control_method: "IP", proxies: ["media_player"], connections: hdmiOut }],
  ];
  const bindings: MBinding[] = [
    ...SRC.apps.map(([, proxy], i) => ({ provider_device: proxy, provider_binding: 3101, consumer_device: SRC.switcher, consumer_binding: 3101 + i, consumer_name: `App ${i + 1}`, classes: ["RF_MINI_APP"] })),
    { provider_device: SRC.player, provider_binding: 2000, consumer_device: 22, consumer_binding: 3001, consumer_name: "HDMI IN 2", classes: ["HDMI"] },
    { provider_device: SRC.cable, provider_binding: 2000, consumer_device: 22, consumer_binding: 3002, consumer_name: "HDMI IN 3", classes: ["HDMI"] },
    { provider_device: SRC.theaterPlayer, provider_binding: 2000, consumer_device: 63, consumer_binding: 3001, consumer_name: "HDMI IN 2 (Streamer)", classes: ["HDMI"] },
  ];
  return { items, catalog, bindings };
}

// ---- list_source_content ----------------------------------------------------------------------

export interface SourceCtx {
  items: Map<number, MItem>;
  bindings: MBinding[];
  /** The room's shown Watch and Listen entries, in order. */
  entries: (room: number) => ["watch" | "listen", number][];
  /** A tuner's channels, when the item keeps a list. */
  channels: (id: number) => Channel[] | null;
}

const deviceOf = (c: SourceCtx, id: number) => {
  const it = c.items.get(id);
  return it?.kind === "proxy" && it.parent != null && c.items.get(it.parent)?.kind === "device" ? it.parent : id;
};
const family = (c: SourceCtx, id: number) => {
  const dev = deviceOf(c, id);
  return new Set([id, dev, ...(c.items.get(dev)?.children ?? []).filter((x) => c.items.get(x)?.kind === "proxy")]);
};
const select = (room: number, menu: "watch" | "listen", device: number): SourceStep => ({
  device: room, command: menu === "watch" ? "SELECT_VIDEO_DEVICE" : "SELECT_AUDIO_DEVICE", params: [{ name: "deviceid", type: "INTEGER", value: String(device) }],
});
const artOf = (c: SourceCtx, id: number) => ITEM_ART.get(id) ?? ITEM_ART.get(deviceOf(c, id));

function source(c: SourceCtx, room: number | null, menu: "watch" | "listen", id: number): SourceEntry {
  const fam = family(c, id);
  const apps: SourceContentItem[] = c.bindings
    .filter((b) => fam.has(b.consumer_device) && b.classes.includes("RF_MINI_APP"))
    .sort((a, b) => a.consumer_binding - b.consumer_binding)
    .map((b): SourceContentItem => ({ kind: "app", key: `app:${b.provider_device}`, name: c.items.get(b.provider_device)?.name ?? `#${b.provider_device}`,
      artwork: artOf(c, b.provider_device), steps: room != null ? [select(room, menu, b.provider_device)] : [] }));
  const list = c.channels(id);
  const tuned: SourceContentItem[] = (list ?? []).map((ch): SourceContentItem => ({
    kind: ch.audio_only ? "station" : "channel", key: `channel:${ch.id}`, name: ch.name, number: ch.channel, detail: ch.genre || undefined,
    artwork: ch.image ? `url:${ch.image}` : undefined,
    steps: [...(room != null ? [select(room, menu, id)] : []), { device: id, command: "SET_CHANNEL", params: [{ name: "CHANNEL", type: "STRING", value: ch.channel }] }],
  }));
  const appOf = c.bindings.find((b) => fam.has(b.provider_device) && b.classes.includes("RF_MINI_APP"))?.consumer_device;
  const it = c.items.get(id);
  return {
    id, name: it?.name ?? `#${id}`, menu, driver: it?.driver ?? null, artwork: artOf(c, id), app_of: appOf, tuner: list != null,
    content: [...apps, ...tuned],
    browse: id === SRC.appsService ? [{ proxy: id, screen: "Apps", label: "Apps", command: "BrowseApps" }] : undefined,
  };
}

export function mockSourceContent(c: SourceCtx, room: number | null, device: number | null): SourceContent {
  const sources = device != null
    ? [source(c, room, room != null && c.entries(room).some(([m, d]) => m === "listen" && d === device) && !c.entries(room).some(([m, d]) => m === "watch" && d === device) ? "listen" : "watch", device)]
    : room != null ? c.entries(room).map(([menu, id]) => source(c, room, menu, id)) : [];
  const notes = sources.some((s) => s.browse?.length) ? ["A media service's own screens (browse) are filled by the device when a navigator opens them, so their items aren't listed here."] : [];
  return { room, sources, favorites: [], notes };
}

/** play_source_content: the steps picking `content` in `source` sends. */
export function mockPlaySteps(c: SourceCtx, room: number, sourceId: number, content: string | undefined): SourceStep[] {
  const menu = c.entries(room).find(([, d]) => d === sourceId)?.[0] ?? "watch";
  if (!content) return [select(room, menu, sourceId)];
  const found = source(c, room, menu, sourceId).content.find((x) => x.key === content);
  if (!found) throw `${c.items.get(sourceId)?.name ?? `#${sourceId}`} has nothing called “${content}”; list_source_content gives the keys`;
  return found.steps;
}
