/** Following a Doctor check's fix: a web page, the approvals drawer, or a place in the app
 *  (an old place goes where it moved, `lib/nav`). */

import { api, type DoctorCheck } from "../api";
import { resolvePlace } from "./nav";
import type { Shell } from "./shell";

export function followFix(shell: Shell, fix: DoctorCheck["fix"]) {
  if (!fix) return;
  if (fix.url) return void api.openUrl(fix.url).catch(() => {});
  if (fix.view === "approvals") return shell.openApprovals();
  const p = fix.view ? resolvePlace(fix.view, fix.tab) : null;
  if (p) shell.go(p.view, p.tab);
}
