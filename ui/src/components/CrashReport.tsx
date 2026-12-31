import * as Dialog from "@radix-ui/react-dialog";
import { ExternalLink, FileDown, TriangleAlert, X } from "lucide-react";
import { Component, useEffect, useState, type ErrorInfo, type ReactNode } from "react";
import { api, errText, type CrashRecord } from "../api";
import { CopyButton } from "./controls";

const ISSUES = "https://github.com/The1TrueJoe/openComposer/issues/new";

/** The new-issue form on the bug template, with a title and a short note filled in. The record
 *  itself is attached by the person: it's too long for a link, and they should read it first. */
function issueUrl(c: CrashRecord): string {
  const short = c.message.split("\n")[0].slice(0, 90);
  const what = [
    c.source === "backend" ? "openComposer stopped on an error (a panic)." : "openComposer's window hit an error.",
    `Message: ${short}`,
    c.location ? `Where: ${c.location}` : null,
    c.count > 1 ? `It happened ${c.count} times.` : null,
    "",
    "The crash report is attached.",
  ].filter((l) => l !== null).join("\n");
  const q = new URLSearchParams({
    template: "bug_report.yml", labels: "bug", title: `Crash: ${short}`, what, version: c.version, os: c.os,
  });
  return `${ISSUES}?${q}`;
}

/** One crash, cleaned, for the person to read, save and file. Nothing is sent from here. */
export function CrashDialog({ crash, more = 0, open, onClose, onNever }: {
  crash: CrashRecord; more?: number; open: boolean; onClose: () => void; onNever?: () => void;
}) {
  const [saved, setSaved] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => { setSaved(null); setError(null); }, [crash.id]);

  const save = async () => {
    try {
      const p = await api.saveBugReport(crash.text);
      if (p) setSaved(p);
    } catch (e) {
      setError(errText(e));
    }
  };
  const file = () => void api.openUrl(issueUrl(crash)).catch((e) => setError(errText(e)));

  const when = new Date(crash.at).toLocaleString();
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg bug">
          <div className="bug-head">
            <Dialog.Title className="dlg-title"><TriangleAlert size={15} strokeWidth={1.8} />
              {crash.source === "backend" ? "openComposer stopped unexpectedly" : "The window hit an error"}
            </Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={14} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <Dialog.Description className="dlg-desc">
            {when}{crash.count > 1 && `, ${crash.count} times`}. If you'd like it fixed, save the report below and attach it to a new
            issue on GitHub. Names, addresses, keys and passwords are already taken out; read it through before you share it.
            Nothing is sent unless you send it.
          </Dialog.Description>

          <ol className="bug-steps">
            <li><button className="act primary" onClick={() => void save()}><FileDown size={14} strokeWidth={1.8} />Save the report…</button>
              {saved && <span className="dim small">Saved to <span className="mono">{saved}</span></span>}</li>
            <li><button className="act" onClick={file}><ExternalLink size={14} strokeWidth={1.8} />Open a GitHub issue</button>
              <span className="dim small">Title, version and system are filled in for you.</span></li>
          </ol>

          <div className="bug-bar">
            <span className="mono small crash-msg">{crash.message}</span>
            <span className="grow" />
            {more > 0 && <span className="dim small">{more} more from earlier</span>}
            <CopyButton text={crash.text} label="Copy" />
          </div>
          {error && <p className="err small">{error}</p>}
          <pre className="bug-text mono">{crash.text}</pre>
          <div className="dlg-row">
            {onNever && <button className="act" onClick={onNever}>Don't ask again</button>}
            <button className="act" onClick={onClose}>Not now</button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** At launch: put the newest crash from an earlier run to the person, once. Every pending one is
 *  marked as offered as soon as it's shown, so a crash while the dialog is open isn't asked twice. */
export function CrashOffer() {
  const [list, setList] = useState<CrashRecord[]>([]);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let gone = false;
    api.crashReports().then((l) => {
      if (gone || !l.length) return;
      setList(l);
      setOpen(true);
      void api.crashDismiss(l.map((c) => c.id)).catch(() => {});
    }, () => {});
    return () => { gone = true; };
  }, []);
  if (!list.length) return null;
  return (
    <CrashDialog crash={list[0]} more={list.length - 1} open={open} onClose={() => setOpen(false)}
      onNever={() => { setOpen(false); void api.crashDismiss([], true).catch(() => {}); }} />
  );
}

/** Record a window error like a panic: cleaned by the backend, offered at the next launch. */
export async function recordUiError(error: unknown, info?: ErrorInfo): Promise<CrashRecord | null> {
  const e = error instanceof Error ? error : new Error(String(error));
  try {
    return await api.recordUiCrash(`${e.name}: ${e.message}`, e.stack ?? null, info?.componentStack ?? null);
  } catch {
    return null;
  }
}

/** The last line of defence around the whole window: when the shell itself can't draw, say so,
 *  keep the record and offer the report right away instead of a blank window. */
export class AppBoundary extends Component<{ children: ReactNode }, { error: Error | null; crash: CrashRecord | null; open: boolean }> {
  state = { error: null as Error | null, crash: null as CrashRecord | null, open: false };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    void recordUiError(error, info).then((crash) => this.setState({ crash }));
  }

  private report = () => {
    const { crash } = this.state;
    if (!crash) return;
    // Offered here, so the next launch doesn't ask about it again.
    void api.crashDismiss([crash.id]).catch(() => {});
    this.setState({ open: true });
  };

  render() {
    const { error, crash, open } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="boot">
        <div className="page-error">
          <h3>openComposer's window hit an error</h3>
          <p>{error.message}</p>
          <p className="dim small">Nothing was changed on your controller. Reloading the window usually gets you going again.</p>
          <div className="row" style={{ gap: 8, justifyContent: "center" }}>
            <button className="act primary" onClick={() => window.location.reload()}>Reload the window</button>
            <button className="act" onClick={this.report} disabled={!crash}>Report it…</button>
          </div>
        </div>
        {crash && <CrashDialog crash={crash} open={open} onClose={() => this.setState({ open: false })} />}
      </div>
    );
  }
}
