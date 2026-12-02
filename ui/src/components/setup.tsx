/** The two things openComposer needs before it can talk to anything — a client certificate and
 *  a Director — shared by the connect wizard and Settings. */

import { FileKey2, KeyRound, Plug, Radar, Plus, ShieldCheck } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type AccessMode, type Announcement, type FoundCert, type IdentityStatus } from "../api";
import { useDropFiles } from "../lib/drop";
import { baseName, pickFiles } from "../lib/files";
import { cx } from "../lib/ui";
import { Select, Spinner } from "./controls";

export const MODES: { value: AccessMode; label: string }[] = [
  { value: "approve", label: "Approve each write" },
  { value: "auto", label: "Apply automatically (trusted controller)" },
  { value: "read_only", label: "Read only" },
];

/** Certificate files by drag-and-drop or picking: a .pem + its .key (a lone
 *  .pem brings the .key beside it), or a .p12, which then asks for its password. */
export function CertificateForm({ identity, onChanged, onTakeover }: { identity: IdentityStatus; onChanged: () => void; onTakeover?: () => void }) {
  const [needsPassword, setNeedsPassword] = useState<string[] | null>(null);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Set when the picked file is Composer's own stock export, which is locked with a
  // password Composer keeps in Windows (DPAPI) — it can't be opened here, so we steer to
  // the SSH takeover instead of leaving the owner stuck at a password prompt.
  const [locked, setLocked] = useState(false);
  // Certificates Composer already has on this computer — offered so the owner reuses their
  // dealer identity rather than exporting it. A .p12 still asks for its password below.
  const [found, setFound] = useState<FoundCert[]>([]);
  const [autoTried, setAutoTried] = useState(false);

  const importPaths = async (paths: string[], pw: string | null = null, opts: { auto?: boolean } = {}) => {
    if (!paths.length) return;
    setBusy(true);
    setError(null);
    setLocked(false);
    try {
      await api.importFiles(paths, pw);
      toast.success(opts.auto ? "Using the certificate Composer already has on this computer" : "Certificate imported");
      setNeedsPassword(null);
      setPassword("");
      onChanged();
    } catch (e) {
      const msg = errText(e);
      // Composer's own export lives under AppData\Control4\Composer and is sealed with a
      // Windows-stored password, so it fails to open ("MAC tag mismatch") whatever is typed.
      const stock = paths.some((p) => /\.(p12|pfx)$/i.test(p) && /appdata|control4[\\/]+composer/i.test(p));
      const macMismatch = /mac tag mismatch/i.test(msg);
      if (msg.startsWith("NEEDS_PASSWORD")) setNeedsPassword(paths);
      else if (macMismatch && stock) { setLocked(true); setNeedsPassword(null); setPassword(""); }
      // A non-stock .p12 that won't open is most likely a wrong password — let them retry.
      else if (macMismatch) setError("That password didn't open the file. Double-check it and try again.");
      // On an automatic attempt, fall back to the manual options quietly rather than
      // flashing an error — the owner can still pick a certificate by hand.
      else if (!opts.auto) setError(msg);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    let cancelled = false;
    // Ready-to-use certificates (a .pem with its .key — no password) first.
    const order = (certs: FoundCert[]) => [...certs].sort((a, b) => Number(a.needs_password) - Number(b.needs_password));
    api.discoverCerts().then((certs) => {
      if (cancelled) return;
      setFound(order(certs));
      // If Composer already left a certificate that needs no password, adopt it on first
      // setup — no clicks, no prompt. An encrypted .p12 still waits for the owner to pick
      // it and type its password below.
      if (!identity.loaded && !autoTried) {
        const ready = certs.find((c) => !c.needs_password);
        if (ready) {
          setAutoTried(true);
          void importPaths([ready.path], null, { auto: true });
        }
      }
    }, () => { if (!cancelled) setFound([]); });
    return () => { cancelled = true; };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [identity.loaded]);
  const drop = useDropFiles((paths) => void importPaths(paths), isCertFile);
  const choose = async () => {
    const files = await pickFiles({
      title: "Choose the certificate and its key (or a .p12)",
      extensions: ["pem", "key", "crt", "cer", "p12", "pfx"],
      multiple: true,
    });
    await importPaths(files);
  };

  return (
    <div className="cert">
      {identity.loaded && (
        <div className="cert-state">
          <ShieldCheck size={16} strokeWidth={1.8} className="ok" />
          <div><b>{identity.label}</b>{identity.fingerprint && <div className="mono dim">{identity.fingerprint}</div>}</div>
        </div>
      )}
      {identity.error && <p className="err">{identity.error}</p>}
      {found.length > 0 && (
        <div className="cert-found">
          <span className="dim small">Found on this computer</span>
          {found.map((f) => (
            <button key={f.path} className="cert-found-row" disabled={busy} title={f.path}
                    onClick={() => void importPaths([f.path])}>
              <FileKey2 size={14} strokeWidth={1.8} />
              <span className="cert-found-name"><b>{f.label}</b><span className="dim small">{f.source}{f.needs_password ? " · needs its password" : " · ready to use"}</span></span>
              <span className="act small">Use</span>
            </button>
          ))}
        </div>
      )}
      <div ref={drop.ref} {...drop.handlers} className={cx("cert-drop", drop.over && "over")}>
        {busy ? <Spinner /> : <FileKey2 size={22} strokeWidth={1.5} />}
        <b>{identity.loaded ? "Drop a different certificate here" : "Drop the certificate and its key here"}</b>
        <span className="dim">or a <code>.p12</code> export — kept encrypted on this computer, with the key in the OS keychain</span>
        <button className="act" disabled={busy} onClick={choose}><FileKey2 size={14} strokeWidth={1.8} />Choose files…</button>
      </div>
      {error && <p className="err">{error}</p>}
      {locked && (
        <div className="cert-locked">
          <b>That's Composer's own export — it can't be opened here.</b>
          <span className="dim small">
            Its password is stored inside Windows, not one you can type. Set up access over SSH instead:
            openComposer installs its own certificate, so no export is needed. Make sure SSH is enabled on
            the controller first.
          </span>
          {onTakeover && (
            <button className="act primary" onClick={onTakeover}>
              <Plug size={14} strokeWidth={1.8} />Set up access
            </button>
          )}
        </div>
      )}
      {needsPassword && (
        <form className="row p12" onSubmit={(e) => { e.preventDefault(); void importPaths(needsPassword, password); }}>
          <KeyRound size={14} strokeWidth={1.8} className="dim" />
          <code>{needsPassword.map(baseName).join(", ")}</code>
          <input type="password" placeholder="Password" value={password} autoFocus onChange={(e) => setPassword(e.target.value)} />
          <button className="act primary" disabled={busy}>Import</button>
          <button type="button" className="act quiet" onClick={() => setNeedsPassword(null)}>Cancel</button>
        </form>
      )}
    </div>
  );
}

const isCertFile = (p: string) => /\.(pem|key|crt|cer|p12|pfx)$/i.test(p);

/** Add a Director by address, or pick one SDDP found on this network. */
export function AddDirectorForm({ onAdded }: { onAdded: (id: string) => void }) {
  const [name, setName] = useState("");
  const [host, setHost] = useState("");
  const [mode, setMode] = useState<AccessMode>("approve");
  const [found, setFound] = useState<Announcement[] | null>(null);
  const [scanning, setScanning] = useState(false);

  const discover = async () => {
    setScanning(true);
    try {
      setFound(await api.discoverControllers());
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setScanning(false);
    }
  };

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      const d = await api.addDirector(name.trim(), host.trim(), mode);
      toast.success(`Added ${d.name}`);
      setName("");
      setHost("");
      setFound(null);
      onAdded(d.id);
    } catch (err) {
      toast.error(errText(err));
    }
  };

  return (
    <div className="add-director">
      <form className="row" onSubmit={add}>
        <input placeholder="Name (optional)" value={name} onChange={(e) => setName(e.target.value)} />
        <input placeholder="Host or IP address" value={host} onChange={(e) => setHost(e.target.value)} />
        <Select value={mode} onValueChange={setMode} options={MODES} label="Access" />
        <button className="act primary" disabled={!host.trim()}><Plus size={14} strokeWidth={1.8} />Add</button>
        <button type="button" className="act" onClick={discover} disabled={scanning}>
          {scanning ? <Spinner /> : <Radar size={14} strokeWidth={1.8} />}Discover controllers
        </button>
      </form>
      {found && (
        <div className="found-list">
          {!found.length && <p className="empty">No controllers answered on this network.</p>}
          {found.map((f) => (
            <button key={f.host} className="found-row" onClick={() => { setHost(f.address); setName(name || `${f.model || "Controller"} (${f.address})`); }}>
              <b>{f.model || f.device_type}</b>
              <span className="mono">{f.address}</span>
              <span className="dim mono">{f.host}</span>
              <span className="spread dim">use</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
