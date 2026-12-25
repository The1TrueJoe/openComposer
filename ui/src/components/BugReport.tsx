import * as Dialog from "@radix-ui/react-dialog";
import { Bug, ExternalLink, FileDown, X } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type BugReport } from "../api";
import { CopyButton, Spinner, Switch } from "./controls";

const ISSUES = "https://github.com/The1TrueJoe/openComposer/issues/new";

/** The bug button in the top bar. */
export function BugButton({ onClick }: { onClick: () => void }) {
  return (
    <button className="bell" onClick={onClick} title="Report a bug" aria-label="Report a bug">
      <Bug size={14} strokeWidth={1.8} />
    </button>
  );
}

/** "Report a bug": the diagnostics openComposer would attach, with names, addresses and keys
 *  already taken out, for the person to read, save and drag into a new GitHub issue. Nothing
 *  is uploaded from here. */
export function BugReportDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const [log, setLog] = useState(true);
  const [report, setReport] = useState<BugReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let gone = false;
    setReport(null); setError(null); setSaved(null);
    api.bugReport(log).then((r) => { if (!gone) setReport(r); }, (e) => { if (!gone) setError(errText(e)); });
    return () => { gone = true; };
  }, [open, log]);

  const save = async () => {
    if (!report) return;
    try {
      const p = await api.saveBugReport(report.text);
      if (p) setSaved(p);
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const openIssue = () => {
    const q = new URLSearchParams({ template: "bug_report.yml", labels: "bug" });
    if (report) {
      q.set("version", report.version);
      q.set("os", report.os);
      if (report.controller) q.set("controller", report.controller);
    }
    void api.openUrl(`${ISSUES}?${q}`).catch((e) => toast.error(errText(e)));
  };

  const lines = report ? report.text.split("\n").length : 0;
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg bug">
          <div className="bug-head">
            <Dialog.Title className="dlg-title"><Bug size={15} strokeWidth={1.8} />Report a bug</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={14} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <Dialog.Description className="dlg-desc">
            Save the diagnostics below, then open a new issue on GitHub and drag the file into it. Controller and computer names, addresses, hardware ids,
            emails, keys and passwords are already taken out. Device and room names stay, so read it through before you share it.
          </Dialog.Description>

          <ol className="bug-steps">
            <li><button className="act primary" onClick={() => void save()} disabled={!report}><FileDown size={14} strokeWidth={1.8} />Save diagnostics…</button>
              {saved && <span className="dim small">Saved to <span className="mono">{saved}</span></span>}</li>
            <li><button className="act" onClick={openIssue}><ExternalLink size={14} strokeWidth={1.8} />Open a GitHub issue</button>
              <span className="dim small">Version and system are filled in for you.</span></li>
          </ol>

          <div className="bug-bar">
            <label className="inline-switch"><Switch checked={log} onCheckedChange={setLog} label="Include the app log" />Include the app log</label>
            <span className="grow" />
            {report && <span className="dim small">{lines} lines{report.removed.length > 0 && <> · took out {report.removed.map(([k, n]) => `${n} ${k}`).join(", ")}</>}</span>}
            {report && <CopyButton text={report.text} label="Copy" />}
          </div>
          {error ? <p className="err small">{error}</p>
            : !report ? <div className="bug-text dim"><Spinner /> Gathering…</div>
            : <pre className="bug-text mono">{report.text}</pre>}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
