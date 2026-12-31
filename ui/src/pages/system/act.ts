import { useCallback } from "react";
import { api, type SysmanAction } from "../../api";
import { useDialog } from "../../components/Dialogs";
import type { Shell } from "../../lib/shell";

/** Run one system manager action: a confirm first for anything that interrupts the controller
 *  (the user's own changes apply as soon as they're asked for), then the usual approval path. */
export function useSysAction(shell: Shell) {
  const dialog = useDialog();
  return useCallback(async (change: SysmanAction, confirm?: { title: string; description: string; label: string }) => {
    const director = shell.director;
    if (!director) return null;
    if (confirm && !(await dialog.confirm({ title: director.name + " · " + confirm.title, description: confirm.description, confirmLabel: confirm.label, danger: true }))) return null;
    return shell.settle(api.systemAction(change, undefined, director.id));
  }, [dialog, shell]);
}
