import * as Dialog from "@radix-ui/react-dialog";
import { Keyboard, X } from "lucide-react";
import { COMMANDS, formatCombo, keysOf, type CommandGroup } from "../lib/keymap";
import { isMac } from "../lib/ui";

const GROUPS: CommandGroup[] = ["General", "Project", "Pages"];

/** Every shortcut, from the same list the keys and the palette use. */
export function ShortcutsTable() {
  return (
    <div className="shortcuts">
      {GROUPS.map((g) => (
        <div key={g} className="shortcuts-group">
          <div className="section">{g}</div>
          <table>
            <tbody>
              {COMMANDS.filter((c) => c.group === g && keysOf(c, isMac).length).map((c) => (
                <tr key={c.id}>
                  <td>{c.title}</td>
                  <td className="shortcuts-keys">
                    {keysOf(c, isMac).map((k, i) => (
                      <span key={k}>{i > 0 && <span className="dim"> or </span>}<kbd className="kbd">{formatCombo(k, isMac)}</kbd></span>
                    ))}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ))}
      <p className="hint flush">Undo and Redo take back changes made on the controller, each through an approval like any other change.
        In a text field they edit the text instead. In the agent bar, start with &gt; to run any command here; in the palette,
        the last row asks the agent what you typed.</p>
    </div>
  );
}

/** F1. */
export function ShortcutsSheet({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg shortcuts-sheet" aria-describedby={undefined}>
          <div className="bug-head">
            <Dialog.Title className="dlg-title"><Keyboard size={15} strokeWidth={1.8} />Keyboard shortcuts</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={14} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <ShortcutsTable />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
