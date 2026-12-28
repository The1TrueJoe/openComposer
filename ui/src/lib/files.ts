/** Choosing files on disk. The backend reads them itself, so only paths cross over. */

import { isMock, onServer } from "../api";

export interface PickOpts {
  title: string;
  extensions: string[];
  multiple?: boolean;
  /** The file name we expect, if there is one (a driver's own file name). */
  expect?: string;
}

/** Without the app there is no file dialog. Against openComposer's server the files are the
 *  server's, so the person types a path there; null if they cancelled. */
function askPath(title: string, suggestion = ""): string | null {
  return window.prompt(`${title}: a path on the server`, suggestion)?.trim() || null;
}

/** Paths the user picked, or an empty list if they cancelled. In the browser mock a plausible
 *  path stands in. */
export async function pickFiles(o: PickOpts): Promise<string[]> {
  if (onServer) return [askPath(o.title)].filter((p): p is string => !!p);
  if (isMock) return [`/Users/you/Downloads/${o.expect ?? (o.extensions.length ? `composer.${o.extensions[0]}` : "Living Room rack.pdf")}`];
  const { open } = await import("@tauri-apps/plugin-dialog");
  // No extensions: any file (attachments).
  const filters = o.extensions.length ? [{ name: o.extensions.join(", "), extensions: o.extensions }] : undefined;
  const r = await open({ title: o.title, multiple: !!o.multiple, directory: false, filters });
  if (r == null) return [];
  return Array.isArray(r) ? r : [r];
}

/** A single directory the user picked, or null if they cancelled. */
export async function pickDir(title: string): Promise<string | null> {
  if (onServer) return askPath(title);
  if (isMock) return "/Users/you/Desktop/Control4/Control4 Gary";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ title, directory: true, multiple: false });
  return typeof r === "string" ? r : null;
}

/** Where to save a new file, or null if they cancelled. */
export async function pickSavePath(title: string, defaultName: string, extensions: string[]): Promise<string | null> {
  if (onServer) return askPath(title, defaultName);
  if (isMock) return `/Users/you/Downloads/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  // No extensions: any file name (a controller file).
  const r = await save({ title, defaultPath: defaultName, filters: extensions.length ? [{ name: extensions.join(", "), extensions }] : undefined });
  return typeof r === "string" ? r : null;
}

export const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
