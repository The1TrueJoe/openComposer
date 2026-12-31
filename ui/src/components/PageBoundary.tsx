import { Component, type ErrorInfo, type ReactNode } from "react";
import { api, type CrashRecord } from "../api";
import { CrashDialog, recordUiError } from "./CrashReport";

/** Keeps one broken page (a render error, a chunk that failed to load) from blanking the
 *  whole window: the shell, approvals drawer and other tabs stay usable. Keyed by view
 *  in App so switching tabs gives the page a fresh try. The error is recorded like a crash,
 *  so it can be reported now or at the next launch. */
export class PageBoundary extends Component<{ children: ReactNode }, { error: Error | null; crash: CrashRecord | null; open: boolean }> {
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
    void api.crashDismiss([crash.id]).catch(() => {});
    this.setState({ open: true });
  };

  render() {
    const { error, crash, open } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="page-error">
        <h3>This page hit an error</h3>
        <p>{error.message}</p>
        <div className="row" style={{ gap: 8, justifyContent: "center" }}>
          <button className="act" onClick={() => this.setState({ error: null, crash: null })}>Try again</button>
          {crash && <button className="act" onClick={this.report}>Report it…</button>}
        </div>
        {crash && <CrashDialog crash={crash} open={open} onClose={() => this.setState({ open: false })} />}
      </div>
    );
  }
}
