/** A new driver project from Finite Labs' template, made by the user's own copier. Shows the
 *  exact command and the licence before anything runs. */

import * as Dialog from "@radix-ui/react-dialog";
import { ExternalLink, FolderOpen, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { devApi, errText, type DevTools, type NewDriverAnswers, type NewDriverResult } from "../../api";
import { Select, Snippet, Spinner } from "../../components/controls";
import { pickDir } from "../../lib/files";

const slug = (s: string) => s.toLowerCase().replace(/^control4[-_ ]*/, "").replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "");

export function NewDriverDialog({ tools, onClose, onMade }: { tools?: DevTools; onClose: () => void; onMade: (path: string) => void }) {
  const [folder, setFolder] = useState("");
  const [a, setA] = useState<NewDriverAnswers>({ project_name: "", github_org: "", driver_slug: "", description: "", visibility: "private" });
  const [slugTouched, setSlugTouched] = useState(false);
  const [preview, setPreview] = useState<NewDriverResult | null>(null);
  const [busy, setBusy] = useState(false);
  const t = tools?.template;
  const copier = tools?.copier;
  const set = (k: keyof NewDriverAnswers) => (e: React.ChangeEvent<HTMLInputElement>) => {
    const v = e.target.value;
    setPreview(null);
    setA((x) => ({ ...x, [k]: v, ...(k === "project_name" && !slugTouched ? { driver_slug: slug(v) } : {}) }));
  };
  const ready = folder && a.project_name.trim() && a.github_org.trim() && a.driver_slug.trim();

  const go = async (run: boolean) => {
    setBusy(true);
    try {
      const r = await devApi.newProject(folder, a, run);
      setPreview(r);
      if (r.status === "made" && r.project) {
        toast.success(`Made ${a.project_name}`, { description: "Build it with make init, then make package (Build does both)." });
        onMade(r.project);
      } else if (r.status === "failed") {
        toast.error("copier didn't finish", { description: "Its output is in the dialog." });
      }
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dlg-overlay" />
        <Dialog.Content className="dlg dd-new" aria-describedby={undefined}>
          <div className="dd-new-head">
            <Dialog.Title className="dlg-title">New driver</Dialog.Title>
            <Dialog.Close className="icon-btn" aria-label="Close"><X size={15} strokeWidth={1.8} /></Dialog.Close>
          </div>
          <p className="dlg-desc">
            Made from the <a href={t?.url}>{t?.name ?? "Control4 driver template"}</a> by <a href={t?.author_url}>Finite Labs</a>, with your own copier.
            The template is licensed {t?.license ?? "AGPL-3.0"}, and a driver made from it is {t?.license ?? "AGPL-3.0"} too: if you share it, you share its source under the same licence.{" "}
            <a href={t?.license_url}>Read the licence <ExternalLink size={11} strokeWidth={1.8} /></a>
          </p>

          <div className="dd-form">
            <label>Folder
              <span className="dd-pick">
                <input value={folder} placeholder="Where the project folder goes" onChange={(e) => { setFolder(e.target.value); setPreview(null); }} />
                <button type="button" className="act" onClick={async () => { const d = await pickDir("Where should the project go?"); if (d) { setFolder(d); setPreview(null); } }}>
                  <FolderOpen size={14} strokeWidth={1.8} />Choose…
                </button>
              </span>
            </label>
            <label>Project name<input value={a.project_name} placeholder="control4-acme-shades" onChange={set("project_name")} /></label>
            <label>GitHub owner<input value={a.github_org} placeholder="Your GitHub user or organisation" onChange={set("github_org")} /></label>
            <label>Driver short name<input value={a.driver_slug} placeholder="acme_shades" onChange={(e) => { setSlugTouched(true); set("driver_slug")(e); }} /></label>
            <label>Description<input value={a.description ?? ""} placeholder="Optional" onChange={set("description")} /></label>
            <label>Repository
              <Select value={a.visibility} onValueChange={(v) => { setPreview(null); setA((x) => ({ ...x, visibility: v })); }} label="Repository"
                options={[{ value: "private", label: "Private" }, { value: "public", label: "Public" }]} />
            </label>
          </div>

          {!copier ? (
            <div className="dd-tools">
              <p><b>copier isn't on this computer.</b> openComposer runs your own copy and installs nothing. Either of these works:</p>
              <ul>
                <li><a href={tools?.tools.uvx.install_url ?? "https://docs.astral.sh/uv/getting-started/installation/"}>Install uv</a>: openComposer then runs <code>uvx copier</code>.</li>
                <li><a href={tools?.tools.pipx.install_url ?? "https://pipx.pypa.io/stable/installation/"}>Install pipx</a>, then <code>pipx install copier</code>.</li>
              </ul>
              {!tools?.tools.make.path && <p className="dim small">Building a template project also needs make. {tools?.tools.make.install_hint}</p>}
            </div>
          ) : (
            <p className="dim small">Using {copier.via === "uvx" ? "uvx copier" : "copier"} at <code>{copier.path}</code>.
              {!tools?.tools.make.path && <> make isn't here yet; building the project needs it. {tools?.tools.make.install_hint}</>}</p>
          )}

          {preview?.command && <Snippet title="Runs" text={preview.command} />}
          {preview?.log && <pre className="dd-log mono small">{preview.log}</pre>}

          <div className="dlg-row">
            <button className="act" onClick={onClose}>Cancel</button>
            {preview?.status === "ready"
              ? <button className="act primary" disabled={busy} onClick={() => go(true)}>{busy && <Spinner />}Make project</button>
              : <button className="act primary" disabled={!ready || busy || !copier} onClick={() => go(false)}>{busy && <Spinner />}Next</button>}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
