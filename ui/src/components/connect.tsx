/** The wizard the app opens on, like Composer Pro's "Connect to Director":
 *
 *  1. Controller — ones found on the network first (the primary, which runs the Director,
 *     ahead of secondaries), then saved ones that didn't answer, or add one by address.
 *  2. Certificate — only when the connection needs it (none imported yet, or the
 *     controller refused the one we have); drop the files or pick them, then it retries.
 *  3. Connecting — and the project opens.
 *
 *  On a first launch (`firstRun`) it is the setup: a welcome that also offers the demo house,
 *  the certificate Composer keeps on this computer picked up by itself, and a first backup
 *  once connected. Skipping it, or finishing it, marks the setup done (Settings runs it again). */

import { createColumnHelper } from "@tanstack/react-table";
import { ArrowLeft, Archive, Cable, KeyRound, ArrowRight, Check, House, Plug, Plus, Radar, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { useDialog } from "./Dialogs";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, errText, type Announcement, type AppStatus, type BackupResult, type DirectorInfo, type SavedDirector, type SidecarDetection, type SidecarSession } from "../api";
import { cx } from "../lib/ui";
import { Spinner } from "./controls";
import { DataTable } from "./DataTable";
import { Tip } from "./Dialogs";
import { AddDirectorForm, CertificateForm } from "./setup";
import { Takeover } from "../pages/settings/Takeover";
import { ReadOnlyLock } from "./shell";

/** Errors that mean "this controller wants a (different) client certificate". A Director
 *  that closes the connection right after the TLS handshake is rejecting the client cert. */
const NEEDS_CERT = /certificate|access denied|handshake|tls|closed/i;

type Target = { id: string; name: string };
/** How to reach the controller, chosen in step 1; step 2 shows what that method finds. */
type Method = "network" | "sidecar" | "address";
type Step =
  | { kind: "method" }
  | { kind: "controller"; method: Method }
  | { kind: "blocked"; target: Target; why: string | null }
  | { kind: "certificate"; target: Target; why: string | null }
  | { kind: "takeover"; target: Target }
  | { kind: "connecting"; target: Target }
  | { kind: "backup"; target: Target };

const STEPS = ["Connection", "Controller", "Certificate", "Open project"] as const;
const SETUP_STEPS = ["Start", "Controller", "Certificate", "First backup"] as const;

export function ConnectScreen({ status, info, onChanged, onEnter, firstRun = false }: {
  status: AppStatus; info: Map<string, DirectorInfo>; onChanged: () => void; onEnter: () => void;
  /** The first launch: the wizard is the setup (see the header). */
  firstRun?: boolean;
}) {
  const { confirm } = useDialog();
  const removeDirector = async (id: string, name: string) => {
    if (await confirm({ title: `Remove ${name}?`, description: "Only openComposer's settings for it are removed; nothing on the controller changes.", confirmLabel: "Remove", danger: true })) {
      try { await api.removeDirector(id); onChanged(); }
      catch (e) { toast.error(errText(e)); }
    }
  };
  const { directors, active_director } = status.config;
  const [step, setStep] = useState<Step>({ kind: "method" });
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [found, setFound] = useState<Announcement[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [sidecar, setSidecar] = useState<SidecarDetection | null>(null);
  // Remembered so the certificate step (reached mid-connect) returns to the same method.
  const [lastMethod, setLastMethod] = useState<Method>("network");
  // The certificate Composer keeps on this computer, adopted on a first launch.
  const [pickedCert, setPickedCert] = useState<string | null>(null);
  const [backup, setBackup] = useState<BackupResult | null>(null);

  /** The setup is over (finished or skipped): it won't open again by itself. */
  const finish = async () => {
    if (firstRun) await api.finishSetup(true).catch(() => {});
    onChanged();
    onEnter();
  };

  const openDemo = async () => {
    setBusy("demo");
    try {
      await api.openDemo();
      toast.success("Opened the demo house");
      await finish();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  const backUp = async () => {
    setBusy("backup");
    try {
      setBackup(await api.backupNow());
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(null);
    }
  };

  // First launch with no certificate yet: use the one Composer already has here, if any.
  useEffect(() => {
    if (!firstRun || status.identity.loaded || !status.identity.unlocked) return;
    let alive = true;
    api.discoverCerts().then(async (certs) => {
      const c = certs[0];
      if (!alive || !c) return;
      try {
        await api.importFiles([c.path]);
        if (alive) setPickedCert(c.label);
        onChanged();
      } catch {
        // A .p12 that needs a password: the certificate step offers it with the others.
      }
    }, () => {});
    return () => { alive = false; };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [firstRun, status.identity.loaded, status.identity.unlocked]);

  const scan = useCallback(async () => {
    setScanning(true);
    try {
      setFound(await api.discoverControllers());
    } catch {
      setFound([]);
    } finally {
      setScanning(false);
    }
  }, []);
  useEffect(() => { void scan(); }, [scan]);

  // Is Composer running a remote-support session on this computer? If so, offer to connect
  // through it. Read-only: this only looks at local interfaces and probes the Director port.
  useEffect(() => {
    let alive = true;
    api.detectSidecar().then((d) => { if (alive) setSidecar(d); }).catch(() => {});
    return () => { alive = false; };
  }, []);

  /** `haveCert` skips the up-front check right after an import, before status refreshes. */
  const connect = async (t: Target, haveCert = status.identity.loaded) => {
    if (!haveCert) {
      setStep({ kind: "blocked", target: t, why: null });
      return;
    }
    setStep({ kind: "connecting", target: t });
    setErrors((e) => ({ ...e, [t.id]: "" }));
    try {
      // Only a Director that answered becomes the active one.
      await api.connect(t.id);
      await api.setActiveDirector(t.id);
      onChanged();
      if (firstRun) setStep({ kind: "backup", target: t });
      else onEnter();
    } catch (e) {
      const msg = errText(e);
      toast.error(msg);
      if (NEEDS_CERT.test(msg)) {
        setStep({ kind: "blocked", target: t, why: msg });
      } else {
        setErrors((x) => ({ ...x, [t.id]: msg }));
        setStep({ kind: "controller", method: lastMethod });
      }
    }
  };

  const savedFor = (f: Announcement): SavedDirector | undefined =>
    directors.find((d) => [f.address, f.host].some((x) => x && x.toLowerCase() === d.host.toLowerCase()));

  /** A controller from the scan: save it (if it isn't yet), then connect. */
  const connectFound = async (f: Announcement) => {
    const existing = savedFor(f);
    if (existing) return connect({ id: existing.id, name: existing.name });
    const key = `found:${f.address}`;
    setBusy(key);
    try {
      const d = await api.addDirector(f.host || `${f.model || "Controller"} (${f.address})`, f.address, "approve");
      onChanged();
      await connect({ id: d.id, name: d.name });
    } catch (e) {
      const msg = errText(e);
      toast.error(msg);
      setErrors((x) => ({ ...x, [key]: msg }));
    } finally {
      setBusy(null);
    }
  };

  /** A detected Composer remote session: save it as a Director (if it isn't yet), then connect. */
  const connectSidecar = async (s: SidecarSession) => {
    const existing = directors.find((d) => d.host.toLowerCase() === s.director_addr.toLowerCase());
    if (existing) return connect({ id: existing.id, name: existing.name });
    const key = `sidecar:${s.director_addr}`;
    setBusy(key);
    try {
      const d = await api.addDirector(`Composer session (${s.adapter_ip})`, s.director_addr, "approve");
      onChanged();
      await connect({ id: d.id, name: d.name });
    } catch (e) {
      const msg = errText(e);
      toast.error(msg);
      setErrors((x) => ({ ...x, [key]: msg }));
    } finally {
      setBusy(null);
    }
  };

  const seen = new Set((found ?? []).map((f) => savedFor(f)?.id).filter(Boolean));
  // Saved Directors that didn't answer the scan: last used first, then by name — fixed when
  // the wizard opens, so rows don't move under the pointer.
  const [first] = useState(active_director);
  const others = directors
    .filter((d) => !seen.has(d.id))
    .sort((a, b) => (a.id === first ? -1 : b.id === first ? 1 : a.name.localeCompare(b.name)));

  const at = step.kind === "method" ? 0 : step.kind === "controller" ? 1 : step.kind === "certificate" || step.kind === "takeover" || step.kind === "blocked" ? 2 : 3;
  const sidecarReady = !!sidecar && sidecar.sessions.length > 0;
  /** Jump to step 2 for a chosen method. */
  const choose = (method: Method) => { setLastMethod(method); setStep({ kind: "controller", method }); };

  // The Director first, then secondaries (dimmed, nothing to open).
  const foundRows: ControllerRow[] = (found ?? [])
    .map((f): ControllerRow => {
      const sd = savedFor(f);
      const key = sd?.id ?? `found:${f.address}`;
      return {
        key, name: sd?.name ?? (f.host || f.model), address: f.address, model: f.model || f.device_type,
        os: sd ? info.get(sd.id)?.version ?? null : null, readOnly: sd?.mode === "read_only", secondary: f.director === "disabled",
        open: !!sd && status.connected.includes(sd.id), error: errors[key] || null, last: false, go: () => connectFound(f),
      };
    })
    .sort((a, b) => Number(a.secondary) - Number(b.secondary));
  const savedRows: ControllerRow[] = others.map((d) => ({
    key: d.id, name: d.name, address: d.host, model: null, os: info.get(d.id)?.version ?? null, readOnly: d.mode === "read_only",
    secondary: false, open: status.connected.includes(d.id), error: errors[d.id] || null, last: d.id === first, go: () => connect(d), remove: () => void removeDirector(d.id, d.name),
  }));

  return (
    <div className="connect">
      <div className="connect-card">
        <ol className="wizard-steps">
          {(firstRun ? SETUP_STEPS : STEPS).map((label, i) => (
            <li key={label} className={cx(i === at && "on", i < at && "done")}>
              <span className="wizard-n">{i < at ? <Check size={12} strokeWidth={2.2} /> : i + 1}</span>{label}
            </li>
          ))}
        </ol>

        {step.kind === "method" && <>
          <h1>{firstRun ? "Welcome to openComposer" : "Connect to a Director"}</h1>
          {!status.identity.unlocked && (
            <p className="hint"><KeyRound size={13} strokeWidth={1.8} /> Unlocking your certificate. If macOS asks to use the keychain, choose Allow (or Always Allow).</p>
          )}
          <p className="lede">
            {firstRun
              ? "Find your controller and take a first backup, or look around the demo house first. Nothing changes on a controller until you approve it."
              : "How do you want to reach the controller?"}
          </p>
          {pickedCert && (
            <p className="hint"><ShieldCheck size={13} strokeWidth={1.8} className="ok" /> Using the certificate Composer keeps on this computer: {pickedCert}.</p>
          )}

          <div className="method-grid">
            <button className="method-tile" onClick={() => choose("network")}>
              <Radar size={18} strokeWidth={1.8} />
              <b>On your network</b>
              <span className="dim small">
                Find controllers on this network.
                {found !== null && (found.length ? ` ${found.length} found.` : " None answered yet.")}
              </span>
            </button>

            <button className="method-tile" disabled={!sidecarReady} onClick={() => choose("sidecar")}>
              <Cable size={18} strokeWidth={1.8} />
              <b>Composer remote session</b>
              <span className="dim small">
                {sidecarReady
                  ? `A Composer remote session is open here, with ${sidecar!.sessions.length} controller${sidecar!.sessions.length > 1 ? "s" : ""} reachable through it.`
                  : "Attach through an open Composer Pro remote-support session (none detected on this computer)."}
              </span>
            </button>

            <button className="method-tile" onClick={() => choose("address")}>
              <Plus size={18} strokeWidth={1.8} />
              <b>Enter an address</b>
              <span className="dim small">Type a host or IP, or a forwarded <span className="mono">127.0.0.1:port</span>.</span>
            </button>

            <button className="method-tile demo-tile" disabled={!!busy} onClick={() => void openDemo()}>
              {busy === "demo" ? <Spinner /> : <House size={18} strokeWidth={1.8} />}
              <b>Try the demo house</b>
              <span className="dim small">
                A sample house with rooms, lights, keypads, AV, a touch screen and programming, running inside
                openComposer. Edit anything and ask the agent; nothing reaches a controller.
              </span>
            </button>
          </div>

          <div className="connect-foot">
            <button className="link" onClick={() => void finish()}>{firstRun ? "Skip for now" : "Continue without connecting"}</button>
            <span className="hint">{firstRun ? "Settings › Setup runs this again." : "Backups, settings and the agent work offline."}</span>
          </div>
        </>}

        {step.kind === "controller" && step.method === "network" && <>
          <h1>Controllers on your network</h1>
          <p className="lede">Pick the controller whose project you want to open.</p>

          <section className="connect-sec">
            <div className="connect-head">
              On your network
              <button className="act small quiet" onClick={scan} disabled={scanning}>
                {scanning ? <Spinner /> : <RefreshCw size={12} strokeWidth={1.8} />}Scan again
              </button>
            </div>
            {found === null || (scanning && !found.length)
              ? <p className="hint"><Radar size={13} strokeWidth={1.8} /> Looking for controllers…</p>
              : !found.length
                ? <p className="empty">No controllers answered. If you're on the right network, macOS may be asking to allow local network access. Otherwise, go back and enter an address.</p>
                : <ControllerTable rows={foundRows} busy={busy} label="Controllers on your network" />}
          </section>

          {!!others.length && (
            <section className="connect-sec">
              <div className="connect-head">Saved</div>
              <ControllerTable rows={savedRows} busy={busy} label="Saved Directors" />
            </section>
          )}

          <BackFoot onBack={() => setStep({ kind: "method" })} />
        </>}

        {step.kind === "controller" && step.method === "sidecar" && <>
          <h1><span className="row nowrap"><Cable size={18} strokeWidth={1.8} />Composer remote session</span></h1>
          <p className="lede">
            openComposer attaches to Composer Pro's remote-support session as an additional standard client.
            It doesn't replace Composer and doesn't change how the controller authenticates.
          </p>

          {sidecarReady
            ? <div className="connect-list">
                {sidecar!.sessions.map((s) => {
                  const key = `sidecar:${s.director_addr}`;
                  return (
                    <div key={s.director_addr} className="connect-row">
                      <span className="connect-text">
                        <b>Composer remote session detected</b>
                        <span className="dim small">
                          connect to <span className="mono">{s.director_addr}</span> (adapter {s.interface})
                          {!s.reachable && ", no Director has answered yet"}
                        </span>
                        {errors[key] && <span className="err small">{errors[key]}</span>}
                      </span>
                      <button className="act small primary spread" disabled={!!busy} onClick={() => connectSidecar(s)}>
                        {busy === key ? <Spinner /> : <Plug size={13} strokeWidth={1.8} />}Connect
                      </button>
                    </div>
                  );
                })}
              </div>
            : <p className="empty">No Composer remote session is open on this computer. Start one in Composer Pro, or forward the PC's <span className="mono">10.123.x.y:5021</span> here and go back to enter an address.</p>}

          <BackFoot onBack={() => setStep({ kind: "method" })} />
        </>}

        {step.kind === "controller" && step.method === "address" && <>
          <h1>Enter an address</h1>
          <p className="lede">A host name or IP, or a forwarded local address like <span className="mono">127.0.0.1:15021</span>.</p>
          <AddDirectorForm onAdded={(id) => {
            onChanged();
            void connect({ id, name: "the new Director" });
          }} />
          <BackFoot onBack={() => setStep({ kind: "method" })} />
        </>}

        {step.kind === "blocked" && <>
          <h1>Set up access to {step.target.name}</h1>
          <p className="lede">
            openComposer needs permission to talk to this controller. Set it up once and it
            connects on its own from then on. Only do this on a controller you own.
          </p>
          <button className="act primary" style={{ marginTop: 4 }} onClick={() => setStep({ kind: "takeover", target: step.target })}>
            <Plug size={15} strokeWidth={1.8} />Set up access
          </button>
          <details className="advanced" style={{ marginTop: 20 }}>
            <summary className="dim small">Advanced: I already have certificate files</summary>
            <p className="dim small" style={{ marginTop: 10 }}>
              If you have a controller “Certs” folder (from a Control4 jailbreak: a
              <code>composer.pem</code>/<code>composer.key</code> pair, or a certificate authority
              it was set up with), point openComposer at it and it will connect with no further setup.
            </p>
            <button className="act small" onClick={() => setStep({ kind: "certificate", target: step.target, why: step.why })}>
              <KeyRound size={13} strokeWidth={1.8} />Use certificate files
            </button>
          </details>
          <BackFoot onBack={() => setStep({ kind: "controller", method: lastMethod })} />
        </>}

        {step.kind === "certificate" && <>
          <h1>Certificate for {step.target.name}</h1>
          <p className="lede">
            {step.why
              ? <>The controller refused the connection ({step.why}). Use a client certificate it trusts.</>
              : <>Controllers only talk to a client holding a certificate they trust: a <code>.pem</code> with its <code>.key</code>, or a <code>.p12</code>. openComposer doesn't include one.</>}
          </p>
          <CertificateForm identity={status.identity} onChanged={() => { onChanged(); void connect(step.target, true); }} onTakeover={() => setStep({ kind: "takeover", target: step.target })} />
          <p className="dim small" style={{ marginTop: 12 }}>
            No certificate the controller trusts? If you own this controller, you can{" "}
            <button className="link" onClick={() => setStep({ kind: "takeover", target: step.target })}>take it over</button>{" "}
            to install openComposer's own. That needs SSH access to the controller, not a certificate.
          </p>
          <BackFoot onBack={() => setStep({ kind: "controller", method: lastMethod })} />
        </>}

        {step.kind === "takeover" && <>
          <h1>Set up access to {step.target.name}</h1>
          <p className="lede">
            openComposer sets up its own access on this controller so it's trusted, with no dealer
            certificate needed. Only do this on a controller you own.
          </p>
          <Takeover
            onChanged={onChanged}
            initialHost={directors.find((d) => d.id === step.target.id)?.host}
            onDone={() => { onChanged(); void connect(step.target, true); }}
          />
          <BackFoot onBack={() => setStep({ kind: "blocked", target: step.target, why: null })} />
        </>}

        {step.kind === "backup" && <>
          <h1>Take a first backup of {step.target.name}</h1>
          <p className="lede">
            A copy of the project and its driver files (and, where openComposer can reach them, the
            controller's media and identity databases), kept on this computer. Backups › Load puts it back.
          </p>
          {backup
            ? <div className="cert-state">
                <ShieldCheck size={16} strokeWidth={1.8} className="ok" />
                <div>
                  <b>Backed up {backup.project}</b>
                  <div className="mono dim small">{backup.path}</div>
                  {[backup.note, ...backup.extras_notes].filter((n): n is string => !!n).map((n) => <div key={n} className="dim small">{n}</div>)}
                </div>
              </div>
            : <button className="act primary" style={{ alignSelf: "flex-start" }} disabled={!!busy} onClick={() => void backUp()}>
                {busy === "backup" ? <Spinner /> : <Archive size={15} strokeWidth={1.8} />}Back up now
              </button>}
          <div className="connect-foot">
            <button className={cx("act", backup && "primary")} disabled={busy === "backup"} onClick={() => void finish()}>
              {backup ? <>Open the project<ArrowRight size={14} strokeWidth={1.8} /></> : "Skip and open the project"}
            </button>
          </div>
        </>}

        {step.kind === "connecting" && (
          <div className="connecting">
            <Spinner />
            <h1>Connecting to {step.target.name}…</h1>
            <p className="lede">Reading the project from the Director.</p>
          </div>
        )}
      </div>
    </div>
  );
}

/** The step-2 footer: a Back to the connection-method choice. */
function BackFoot({ onBack }: { onBack: () => void }) {
  return (
    <div className="connect-foot">
      <button className="act quiet" onClick={onBack}><ArrowLeft size={14} strokeWidth={1.8} />Back</button>
    </div>
  );
}

interface ControllerRow {
  key: string;
  name: string;
  address: string;
  model: string | null;
  os: string | null;
  readOnly: boolean;
  /** A controller without a Director of its own: listed so nothing looks missing. */
  secondary: boolean;
  /** Already connected: the action opens it. */
  open: boolean;
  error: string | null;
  /** The one used last time. */
  last: boolean;
  go: () => void;
  /** Saved Directors only: forget openComposer's settings for this one. */
  remove?: () => void;
}

const col = createColumnHelper<ControllerRow>();

function ControllerTable({ rows, busy, label }: { rows: ControllerRow[]; busy: string | null; label: string }) {
  const [sel, setSel] = useState<string | null>(rows.find((r) => r.last)?.key ?? rows.find((r) => !r.secondary)?.key ?? null);
  const columns = useMemo(() => [
    col.accessor("name", {
      header: "Name", meta: { width: "31%" },
      cell: (c) => (
        <span className="ct-name">
          <span className="row nowrap">
            <b>{c.getValue()}</b>
            {c.row.original.readOnly && <ReadOnlyLock name={c.getValue()} />}
            {c.row.original.last && <span className="dim small">last used</span>}
          </span>
          {c.row.original.secondary && <span className="dim small">Secondary controller: the project lives on the Director.</span>}
        </span>
      ),
    }),
    col.accessor("address", { header: "Address", meta: { width: "22%", className: "mono nowrap-cell" }, cell: (c) => <span className="ellip" title={c.getValue()}>{c.getValue()}</span> }),
    col.accessor("model", { header: "Model", meta: { className: "nowrap-cell" }, cell: (c) => c.getValue() ?? <span className="dim">—</span> }),
    col.accessor("os", { header: "OS", meta: { width: 104, className: "mono nowrap-cell" }, cell: (c) => c.getValue() ?? <span className="dim">—</span> }),
    col.display({
      id: "go", meta: { width: 150, align: "right" },
      cell: (c) => {
        const r = c.row.original;
        if (r.secondary) return <Tip text="Only the main controller runs a Director"><span className="tag">secondary</span></Tip>;
        return (
          <span className="row nowrap" style={{ gap: 6, justifyContent: "flex-end" }}>
            <button className="act small primary" disabled={!!busy} onClick={r.go}>
              {busy === r.key ? <Spinner /> : r.open ? <ArrowRight size={13} strokeWidth={1.8} /> : <Plug size={13} strokeWidth={1.8} />}
              {r.open ? "Open" : "Connect"}
            </button>
            {r.remove && !r.open && (
              <Tip text="Remove this saved controller">
                <button className="act small quiet" aria-label={`Remove ${r.name}`} disabled={!!busy} onClick={r.remove}>
                  <Trash2 size={13} strokeWidth={1.8} />
                </button>
              </Tip>
            )}
          </span>
        );
      },
    }),
  ], [busy]);
  return (
    <DataTable data={rows} columns={columns} rowId={(r) => r.key} label={label} scroll={false} className="connect-table"
               selected={sel} onSelect={(r) => setSel(r.key)} onActivate={(r) => { if (!r.secondary && !busy) r.go(); }}
               rowClass={(r) => cx(r.secondary && "dimmed", r.last && "last")} />
  );
}
