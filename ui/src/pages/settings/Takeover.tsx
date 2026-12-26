import { CircleCheck, Copy, FolderOpen, Minus, RotateCcw, ShieldCheck, TriangleAlert } from "lucide-react";
import { Fragment, useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type TakeoverReport, type TakeoverStage, type TakeoverStepStatus } from "../../api";
import { useDialog } from "../../components/Dialogs";
import { Spinner, Switch } from "../../components/controls";
import { pickDir } from "../../lib/files";
import { useBackendEvent, useLoad } from "../../lib/ui";

/** The live stages a run reports, in order, with the labels shown in the checklist. */
const STAGE_ORDER: TakeoverStage[] = ["connect", "trust", "mqtt", "reboot", "identity"];
const STAGE_LABELS: Record<TakeoverStage, string> = {
  connect: "Get access",
  trust: "Install trust",
  mqtt: "Message bus",
  reboot: "Reboot",
  identity: "Finish",
};

function StepIcon({ status }: { status: TakeoverStepStatus }) {
  if (status === "running") return <Spinner />;
  if (status === "ok") return <CircleCheck size={14} strokeWidth={1.8} className="ok" />;
  if (status === "error") return <TriangleAlert size={14} strokeWidth={1.8} className="err" />;
  return <Minus size={14} strokeWidth={1.8} className="dim" />;
}

/** Taking over a controller you own: install openComposer's CA so its certificate is
 *  trusted. Writes to the controller and reboots it, so every run is confirmed first. */
export function Takeover({ onChanged, initialHost, onDone }: { onChanged: () => void; initialHost?: string; onDone?: () => void }) {
  const ca = useLoad(() => api.takeoverStatus(), []);
  const { confirm } = useDialog();

  const [host, setHost] = useState(initialHost ?? "");
  useEffect(() => { if (initialHost) setHost(initialHost); }, [initialHost]);
  const [osVersion, setOsVersion] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [dealer, setDealer] = useState("");
  const [mac, setMac] = useState("");
  // Offer the MAC-derived root password without the owner reading the MAC off a label:
  // resolve it from the ARP cache once the host is a bare IPv4 and the field is still empty.
  useEffect(() => {
    const ip = host.trim();
    if (mac.trim() || !/^\d{1,3}(\.\d{1,3}){3}$/.test(ip)) return;
    let live = true;
    api.macForHost(ip).then((m) => { if (live && m && !mac.trim()) setMac(m); }, () => {});
    return () => { live = false; };
  }, [host, mac]);
  const [reboot, setReboot] = useState(true);
  const [mqtt, setMqtt] = useState(false);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<TakeoverReport | null>(null);
  const [reverting, setReverting] = useState(false);
  const [steps, setSteps] = useState<Partial<Record<TakeoverStage, { status: TakeoverStepStatus; detail: string }>>>({});
  const [failed, setFailed] = useState<string | null>(null);

  // Live per-stage progress from the backend (crates/opencomposer-core/src/takeover.rs). One run at a time.
  useBackendEvent("takeover-progress", (p) => {
    setSteps((s) => ({ ...s, [p.stage]: { status: p.status, detail: p.detail } }));
  });

  const copyLogs = async () => {
    let text: string;
    try {
      text = await api.getLogs();
    } catch (e) {
      toast.error("Couldn't read the logs", { description: errText(e) });
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      toast.success("Logs copied — paste them to whoever's helping");
    } catch {
      await api.openLogsDir().catch(() => {});
      toast.message("Opened the logs folder", { description: "Couldn't copy automatically — attach the newest file." });
    }
  };

  // OS 4.2+ needs the account sign-in to re-enable SSH; show that need as the person types.
  const modern = /^(4\.[2-9]|[5-9])/.test(osVersion.trim());
  const canRun = host.trim() !== "" && osVersion.trim() !== "" && (!modern || (email.trim() && password));

  const adopt = async () => {
    const folder = await pickDir("Choose a folder with a CA certificate and its key (e.g. a Control4 “Certs” folder)");
    if (!folder) return;
    try {
      const r = await api.adoptGaryCa(folder);
      toast.success(`Adopted CA “${r.ca_cn}” and created a client certificate — ready to connect`);
      ca.reload();
      onChanged();
      onDone?.();
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const run = async () => {
    const ok = await confirm({
      title: `Take over ${host.trim()}?`,
      description: `openComposer installs its certificate authority on ${host.trim()}${reboot ? " and reboots it" : " (reboot it later to apply)"}. Originals are backed up. Only do this on a controller you own.`,
      confirmLabel: "Take over",
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    setReport(null);
    setFailed(null);
    setSteps({});
    try {
      const r = await api.takeOver({
        host: host.trim(),
        os_version: osVersion.trim(),
        account_email: email.trim() || null,
        account_password: password || null,
        dealer_password: dealer || null,
        mac: mac.trim() || null,
        reboot,
        mqtt: modern && mqtt,
      });
      setReport(r);
      setPassword("");
      toast.success(`Set up access to ${host.trim()}`);
      onChanged();
      onDone?.();
    } catch (e) {
      const msg = errText(e);
      setFailed(msg);
      toast.error("Takeover didn't finish", { description: msg });
    } finally {
      setBusy(false);
    }
  };

  const revert = async () => {
    const ok = await confirm({
      title: `Undo the takeover on ${host.trim()}?`,
      description: `openComposer takes its certificate authority back out${modern ? " and turns password SSH back off" : ""}${reboot ? " and reboots the controller" : ""}. The client certificate it imported stays — remove it above if you don't want it.`,
      confirmLabel: "Undo takeover",
      danger: true,
    });
    if (!ok) return;
    setReverting(true);
    setReport(null);
    setFailed(null);
    setSteps({});
    try {
      const r = await api.revert({
        host: host.trim(),
        os_version: osVersion.trim(),
        account_email: email.trim() || null,
        account_password: password || null,
        dealer_password: dealer || null,
        mac: mac.trim() || null,
        reboot,
      });
      setReport(r);
      setPassword("");
      toast.success(`Reverted the takeover on ${host.trim()}`);
    } catch (e) {
      const msg = errText(e);
      setFailed(msg);
      toast.error("Undo didn't finish", { description: msg });
    } finally {
      setReverting(false);
    }
  };

  return (
    <section className="card" id="takeover">
      <h3>Take over a controller</h3>
      <p className="hint flush">
        Installs openComposer's certificate authority on a controller you own, so its certificate is trusted — no dealer account needed. Changes the controller and reboots it.
      </p>

      <div className="kv">
        <span className="k">Authority</span>
        <span className="row">
          {ca.loading && !ca.data && <Spinner />}
          {ca.data?.has_ca
            ? <><CircleCheck size={14} strokeWidth={1.8} className="ok" /><span>{ca.data.ca_cn ?? "CA ready"}</span><span className="dim small">{ca.data.ca_label}</span></>
            : <span className="dim">None yet — one is generated on the first takeover, or adopt an existing one.</span>}
        </span>
        <span className="k" />
        <span className="row">
          <button className="act small" onClick={adopt}><FolderOpen size={13} strokeWidth={1.8} />Adopt a CA folder</button>
          <span className="dim small">a folder with a CA certificate and its key; issues a client cert and connects to controllers that already trust it</span>
        </span>
      </div>

      <div className="section flush">Controller</div>
      <div className="kv">
        <span className="k">Address</span>
        <input className="mono" value={host} placeholder="192.168.1.50" aria-label="Controller address"
               onChange={(e) => setHost(e.target.value)} />
        <span className="k">OS version</span>
        <span className="row">
          <input className="mono narrow" value={osVersion} placeholder="4.2.1" aria-label="OS version"
                 onChange={(e) => setOsVersion(e.target.value)} />
          <span className="dim small">{osVersion.trim() === "" ? "from the controller (Discover)" : modern ? "OS 4.2+ — needs your Control4 account below" : "older firmware — password/SSH takeover"}</span>
        </span>
      </div>

      {modern && (
        <>
          <div className="section flush">Your Control4 account <span className="dim small">(OS 4.2+ only — used once to re-enable SSH, never stored)</span></div>
          <div className="kv">
            <span className="k">Email</span>
            <input value={email} placeholder="you@example.com" aria-label="Control4 account email"
                   autoComplete="off" onChange={(e) => setEmail(e.target.value)} />
            <span className="k">Password</span>
            <input type="password" value={password} aria-label="Control4 account password"
                   autoComplete="off" onChange={(e) => setPassword(e.target.value)} />
          </div>
        </>
      )}

      <details className="advanced">
        <summary>Advanced: a known root password or MAC (older firmware)</summary>
        <div className="kv">
          <span className="k">Root password</span>
          <input type="password" value={dealer} placeholder="if a dealer set one" aria-label="Root password"
                 autoComplete="off" onChange={(e) => setDealer(e.target.value)} />
          <span className="k">MAC</span>
          <input className="mono" value={mac} placeholder="00:0F:FF:…  (for the derived default)" aria-label="MAC address"
                 onChange={(e) => setMac(e.target.value)} />
        </div>
      </details>

      <div className="kv">
        <span className="k">Reboot</span>
        <label className="inline-switch">
          <Switch checked={reboot} onCheckedChange={setReboot} label="Reboot the controller if a trust file changed" />
          {reboot ? "Reboot when done (needed to apply)" : "Don't reboot — you'll do it yourself"}
        </label>
      </div>

      {modern && (
        <div className="kv">
          <span className="k">MQTT bus</span>
          <label className="inline-switch">
            <Switch checked={mqtt} onCheckedChange={setMqtt} label="Also set up the OS 4.2 message bus" />
            {mqtt ? "Also set up the OS 4.2 message bus (no reboot)" : "Leave the message bus alone — the certificate is enough"}
          </label>
        </div>
      )}

      <div className="row" style={{ marginTop: "0.75rem" }}>
        <button className="act danger" disabled={!canRun || busy || reverting} onClick={run}>
          {busy ? <Spinner /> : <ShieldCheck size={14} strokeWidth={1.8} />}
          {busy ? "Taking over…" : "Take over"}
        </button>
        <button className="act" disabled={!canRun || busy || reverting} onClick={revert}
                title="Undo a previous takeover on this controller">
          {reverting ? <Spinner /> : <RotateCcw size={14} strokeWidth={1.8} />}
          {reverting ? "Undoing…" : "Undo takeover"}
        </button>
        {!canRun && !busy && !reverting && <span className="dim small"><TriangleAlert size={12} strokeWidth={1.8} /> address and OS version{modern ? ", and your Control4 account" : ""} needed</span>}
      </div>

      {(busy || reverting || report || failed || STAGE_ORDER.some((st) => steps[st])) && (
        <div className="kv" style={{ marginTop: "0.5rem" }}>
          {STAGE_ORDER.filter((st) => steps[st]).map((st) => {
            const s = steps[st]!;
            return (
              <Fragment key={st}>
                <span className="k">{STAGE_LABELS[st]}</span>
                <span className="row">
                  <StepIcon status={s.status} />
                  <span className={s.status === "error" ? "err" : s.status === "ok" ? "small" : "dim small"}>
                    {s.detail || (s.status === "running" ? "working…" : s.status === "skip" ? "skipped" : s.status === "ok" ? "done" : "failed")}
                  </span>
                </span>
              </Fragment>
            );
          })}
          {failed && (
            <>
              <span className="k">Problem</span>
              <span className="col">
                <span className="err">{failed}</span>
                <span className="row">
                  <button className="act small" onClick={() => void copyLogs()}><Copy size={13} strokeWidth={1.8} />Copy logs</button>
                  <span className="dim small">paste them to whoever's helping</span>
                </span>
              </span>
            </>
          )}
          {report && !failed && (
            <>
              <span className="k">Done</span>
              <span className="row">
                <CircleCheck size={14} strokeWidth={1.8} className="ok" />
                {report.issued_cn ? "Access set up — certificate ready" : "Takeover undone"}{report.rebooted ? " · rebooting, back in a few minutes" : report.restart_needed ? " · restart needed: it takes effect when the controller next restarts (Settings › Takeover offers Restart controller now)" : ""}
              </span>
            </>
          )}
        </div>
      )}
    </section>
  );
}
