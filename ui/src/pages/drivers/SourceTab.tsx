/** A pull request for an Open C4 Drivers driver: commit the changes on a branch here, then open
 *  the pull request form in the browser, where the user finishes it. Nothing is posted for them. */

import { ExternalLink, GitBranch, GitPullRequest } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { devApi, errText, type DriverProject, type PreparedPr } from "../../api";
import { Snippet, Spinner } from "../../components/controls";

export function SourceTab({ p }: { p: DriverProject }) {
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [prep, setPrep] = useState<PreparedPr | null>(null);
  const [busy, setBusy] = useState<"prepare" | "open" | null>(null);
  if (!p.registry) return null;

  const prepare = async () => {
    setBusy("prepare");
    try {
      const r = await devApi.preparePr(p.path, title.trim(), body.trim() || undefined);
      setPrep(r);
      if (r.status !== "prepared") toast.error("Couldn't commit the changes", { description: r.ran.find((x) => !x.ok)?.output });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };
  const open = async () => {
    if (!prep) return;
    setBusy("open");
    try {
      const r = await devApi.openPr(p.path, prep.branch, title.trim(), body.trim() || undefined);
      if (r.ok && r.browser) toast.success("The pull request form is open in your browser", { description: "Check it and press Create pull request there." });
      else if (r.ok && r.compare_url) toast.success("Pushed to your fork", { description: "Open the compare page to make the pull request." });
      else toast.error("Couldn't push to your fork", { description: r.ran.find((x) => !x.ok)?.output });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="dd-source">
      <p className="dd-note">
        A copy of <a href={`https://github.com/${p.registry.upstream}`}>{p.registry.upstream} <ExternalLink size={11} strokeWidth={1.8} /></a>.
        Change it, build it and test it here, then send the change back to its author as a pull request.
      </p>
      <div className="dd-form">
        <label>What the change does<input value={title} placeholder="Fix volume steps above 50" onChange={(e) => { setTitle(e.target.value); setPrep(null); }} /></label>
        <label>More about it<textarea rows={4} value={body} placeholder="Optional: what was wrong and how you tested it" onChange={(e) => setBody(e.target.value)} /></label>
      </div>
      <div className="dd-row">
        <button className="act" disabled={!title.trim() || !!busy} onClick={prepare}>{busy === "prepare" ? <Spinner /> : <GitBranch size={14} strokeWidth={1.8} />}Commit on a new branch</button>
        <button className="act primary" disabled={prep?.status !== "prepared" || !prep.forked || !!busy} onClick={open}>
          {busy === "open" ? <Spinner /> : <GitPullRequest size={14} strokeWidth={1.8} />}Open a pull request
        </button>
      </div>
      {prep && (
        <div className="dd-prep">
          <p className="dim small">{prep.note}</p>
          <Snippet title="Push to your fork" text={prep.push_command} />
          <Snippet title="Open the pull request form" text={prep.pr_command} />
          {prep.compare_url && <p className="small"><a href={prep.compare_url}>Compare page on GitHub <ExternalLink size={11} strokeWidth={1.8} /></a></p>}
        </div>
      )}
    </div>
  );
}
