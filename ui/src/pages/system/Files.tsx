import { ArrowUp, ChevronRight, Download, File, FileText, Folder, FolderPlus, Link2, Pencil, RefreshCw, Save, Search, Trash2, Upload, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type FileEdit, type FileEntry, type FileText as FileTextT } from "../../api";
import { Tip, useDialog } from "../../components/Dialogs";
import { CopyButton, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { baseName, pickFiles, pickSavePath } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { bytes, cx, useLoad } from "../../lib/ui";

const parentOf = (p: string) => (p.lastIndexOf("/") <= 0 ? "/" : p.slice(0, p.lastIndexOf("/")));
const joinPath = (d: string, n: string) => (d === "/" ? `/${n}` : `${d}/${n}`);
const isFolder = (e: FileEntry) => e.kind === "folder" || e.target_kind === "folder";
/** Where a link leads, as a full path. */
const linkTarget = (e: FileEntry) => (e.target?.startsWith("/") ? e.target : joinPath(parentOf(e.path), e.target ?? ""));

function when(secs: number): string {
  const d = new Date(secs * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** The controller's files over openComposer's own SSH key: browse, read text, download files or
 *  whole folders. Uploading, editing, renaming and deleting are approved changes; openComposer
 *  keeps a copy of whatever they replace, so undo puts it back. */
export function FilesTab({ shell }: { shell: Shell }) {
  const [cwd, setCwd] = useState("/");
  const [typed, setTyped] = useState("/");
  const [selected, setSelected] = useState<FileEntry | null>(null);
  const [q, setQ] = useState("");
  const listing = useLoad(() => api.listFiles(cwd), [cwd, shell.director?.id, shell.rev]);
  const dialog = useDialog();
  const [busy, setBusy] = useState(false);

  useEffect(() => { setTyped(cwd); setSelected(null); setQ(""); }, [cwd]);

  const go = (path: string) => setCwd(path || "/");
  const open = (e: FileEntry) => (isFolder(e) ? go(e.kind === "link" ? linkTarget(e) : e.path) : setSelected(e));

  const change = async (edit: FileEdit, done?: string) => {
    setBusy(true);
    try {
      const r = await shell.settle(api.changeFile(edit));
      if (r?.status === "applied") {
        if (done) toast.success(done);
        listing.reload();
        return true;
      }
      if (r) toast.warning(r.message);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
    return false;
  };

  const upload = async () => {
    const paths = await pickFiles({ title: `Upload to ${cwd}`, extensions: [], multiple: true });
    for (const from of paths) await change({ change: "upload", from, to: cwd }, `Uploaded ${baseName(from)} to ${cwd}`);
  };
  const newFolder = async () => {
    const name = await dialog.ask({ title: "New folder", description: `In ${cwd}`, placeholder: "Folder name", confirmLabel: "Create" });
    if (name) await change({ change: "new_folder", path: joinPath(cwd, name) }, `Created ${name}`);
  };
  const rename = async (e: FileEntry) => {
    const name = await dialog.ask({ title: `Rename ${e.name}`, description: "A name, or a full path to move it", initial: e.name, confirmLabel: "Rename" });
    if (!name || name === e.name) return;
    const to = name.startsWith("/") ? name : joinPath(parentOf(e.path), name);
    if (await change({ change: "rename", from: e.path, to }, `Renamed to ${baseName(to)}`)) setSelected(null);
  };
  const remove = async (e: FileEntry) => {
    const ok = await dialog.confirm({
      title: `Delete ${e.name}?`,
      description: `${e.path}${isFolder(e) && e.kind !== "link" ? " and everything in it" : ""} goes from the controller. openComposer keeps a copy in its backups folder, so undo can put it back.`,
      confirmLabel: "Delete", danger: true,
    });
    if (ok && (await change({ change: "delete", path: e.path }, `Deleted ${e.name}`))) setSelected(null);
  };
  const download = async (e: FileEntry) => {
    const folder = e.kind === "folder";
    const name = folder ? `${e.name}.tar.gz` : e.name;
    const to = await pickSavePath(`Save ${e.name}`, name, []);
    if (!to) return;
    try {
      const r = await api.downloadFile(e.path, to);
      toast.success(`Saved ${baseName(r.saved)} (${bytes(r.bytes)})`);
    } catch (err) {
      toast.error(errText(err));
    }
  };

  const needle = q.trim().toLowerCase();
  const entries = useMemo(() => (listing.data?.entries ?? []).filter((e) => !needle || e.name.toLowerCase().includes(needle)), [listing.data, needle]);
  const crumbs = cwd === "/" ? [] : cwd.slice(1).split("/");

  return (
    <div className="sys-files">
      <div className="sys-toolbar">
        <Tip text="Up one folder"><button className="icon-btn" aria-label="Up one folder" disabled={cwd === "/"} onClick={() => go(parentOf(cwd))}><ArrowUp size={13} strokeWidth={1.8} /></button></Tip>
        <nav className="sys-crumbs" aria-label="Folder">
          <button onClick={() => go("/")} className={cx(cwd === "/" && "on")}>/</button>
          {crumbs.map((c, i) => {
            const path = `/${crumbs.slice(0, i + 1).join("/")}`;
            return <span key={path}>{i > 0 && <ChevronRight size={11} strokeWidth={1.8} />}<button className={cx(path === cwd && "on")} onClick={() => go(path)}>{c}</button></span>;
          })}
        </nav>
        <form className="sys-path" onSubmit={(e) => { e.preventDefault(); go(typed.trim()); }}>
          <input className="mono" value={typed} onChange={(e) => setTyped(e.target.value)} aria-label="Go to a folder" spellCheck={false} />
        </form>
        <span className="grow" />
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter" aria-label="Filter this folder" />
        </span>
        <Tip text="Read the folder again"><button className="icon-btn" aria-label="Read the folder again" onClick={listing.reload}>{listing.loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}</button></Tip>
        {shell.writable && (
          <>
            <button className="act small" disabled={busy} onClick={() => void newFolder()}><FolderPlus size={13} strokeWidth={1.8} />New folder</button>
            <button className="act small" disabled={busy} onClick={() => void upload()}><Upload size={13} strokeWidth={1.8} />Upload</button>
          </>
        )}
      </div>
      <div className="sys-files-body">
        <div className="sys-files-list" role="listbox" aria-label={`Files in ${cwd}`}>
          {!listing.data ? (listing.error ? <Failure error={listing.error} retry={listing.reload} /> : <Loading what={`Listing ${cwd}`} />) : (
            <>
              <div className="sys-file-row head" aria-hidden><span>Name</span><span>Size</span><span>Changed</span><span>Mode</span><span>Owner</span></div>
              {entries.map((e) => (
                <div key={e.path} role="option" aria-selected={selected?.path === e.path} tabIndex={0}
                     className={cx("sys-file-row", selected?.path === e.path && "on")}
                     onClick={() => (isFolder(e) ? open(e) : setSelected(e))} onKeyDown={(k) => { if (k.key === "Enter") open(e); }}>
                  <span className="sys-file-name">
                    {e.kind === "link" ? <Link2 size={13} strokeWidth={1.8} /> : isFolder(e) ? <Folder size={13} strokeWidth={1.8} className="folder" /> : <File size={13} strokeWidth={1.8} />}
                    <b>{e.name}</b>{e.target && <span className="dim mono"> → {e.target}</span>}
                  </span>
                  <span className="mono">{e.kind === "file" ? bytes(e.size) : ""}</span>
                  <span>{when(e.modified)}</span>
                  <span className="mono">{e.mode}</span>
                  <span>{e.owner}</span>
                </div>
              ))}
              {!entries.length && <p className="dim sys-pad">{needle ? `Nothing here matches “${q}”.` : "This folder is empty."}</p>}
              {listing.data.truncated_from && <p className="dim small sys-pad">Showing 5000 of {listing.data.truncated_from} entries.</p>}
            </>
          )}
        </div>
        <aside className="sys-files-side">
          {selected ? (
            <Viewer key={selected.path} entry={selected} shell={shell} busy={busy} onClose={() => setSelected(null)}
                    onDownload={() => void download(selected)} onRename={() => void rename(selected)} onDelete={() => void remove(selected)}
                    onSave={(text) => change({ change: "write", path: selected.path, text }, `Saved ${selected.name}`)} />
          ) : (
            <div className="sys-files-folder">
              <Folder size={18} strokeWidth={1.6} />
              <b className="mono">{cwd}</b>
              <span className="dim small">{listing.data ? `${listing.data.entries.length} items` : ""}</span>
              <div className="sys-files-acts">
                {cwd !== "/" && <button className="act small" onClick={() => void download({ name: baseName(cwd), path: cwd, kind: "folder", size: 0, modified: 0, mode: "", owner: "", group: "" })}><Download size={13} strokeWidth={1.8} />Download folder</button>}
              </div>
              <p className="dim small">Pick a file to read it. Changes go through approvals, and openComposer keeps a copy of anything replaced or deleted.</p>
            </div>
          )}
        </aside>
      </div>
    </div>
  );
}

function Viewer({ entry, shell, busy, onClose, onDownload, onRename, onDelete, onSave }: {
  entry: FileEntry; shell: Shell; busy: boolean;
  onClose: () => void; onDownload: () => void; onRename: () => void; onDelete: () => void; onSave: (text: string) => Promise<boolean>;
}) {
  const file = useLoad<FileTextT | null>(() => (entry.kind === "file" ? api.readFile(entry.path, 1 << 20) : Promise.resolve(null)), [entry.path]);
  const [draft, setDraft] = useState<string | null>(null);
  const text = file.data?.text;
  const editable = shell.writable && text != null && !file.data?.truncated;
  // A final newline ends the last line; it doesn't start another.
  const lines = useMemo(() => (text ?? "").replace(/\n$/, "").split("\n"), [text]);

  return (
    <div className="sys-viewer">
      <div className="sys-toolbar">
        <FileText size={13} strokeWidth={1.8} />
        <b className="mono small sys-file" title={entry.path}>{entry.path}</b>
        <span className="grow" />
        {draft == null ? (
          <>
            {text != null && <CopyButton text={text} label="Copy" />}
            <Tip text="Download"><button className="icon-btn" aria-label="Download" onClick={onDownload}><Download size={13} strokeWidth={1.8} /></button></Tip>
            {shell.writable && <Tip text="Rename or move"><button className="icon-btn" aria-label="Rename" disabled={busy} onClick={onRename}><Pencil size={13} strokeWidth={1.8} /></button></Tip>}
            {shell.writable && <Tip text="Delete"><button className="icon-btn danger" aria-label="Delete" disabled={busy} onClick={onDelete}><Trash2 size={13} strokeWidth={1.8} /></button></Tip>}
            {editable && <button className="act small" onClick={() => setDraft(text ?? "")}>Edit</button>}
            <Tip text="Close"><button className="icon-btn" aria-label="Close" onClick={onClose}><X size={13} strokeWidth={1.8} /></button></Tip>
          </>
        ) : (
          <>
            <button className="act small" onClick={() => setDraft(null)}>Cancel</button>
            <button className="act small primary" disabled={busy || draft === text} onClick={() => void onSave(draft).then((ok) => { if (ok) { setDraft(null); file.reload(); } })}>
              {busy ? <Spinner /> : <Save size={13} strokeWidth={1.8} />}Save
            </button>
          </>
        )}
      </div>
      <div className="sys-file-meta dim small">{bytes(entry.size)} · {entry.mode} · {entry.owner}:{entry.group} · changed {when(entry.modified)}</div>
      {entry.kind !== "file" ? <p className="dim sys-pad">{entry.kind === "link" ? `A link to ${entry.target}.` : "Not a regular file."}</p>
        : !file.data ? (file.error ? <Failure error={file.error} retry={file.reload} /> : <Loading what="Reading the file" />)
        : file.data.binary ? <p className="dim sys-pad">A binary file ({bytes(file.data.size)}). Download it to open it on this computer.</p>
        : draft != null ? <textarea className="sys-file-edit mono" value={draft} onChange={(e) => setDraft(e.target.value)} spellCheck={false} aria-label={`Edit ${entry.name}`} autoFocus />
        : (
          <div className="sys-file-text mono">
            {lines.map((l, i) => <div key={i}><span className="ln">{i + 1}</span><span>{l || " "}</span></div>)}
            {file.data.truncated && <p className="dim small">Only the first 1 MB is shown. Download the file for the rest.</p>}
          </div>
        )}
    </div>
  );
}
