import { CircleCheck, CircleHelp, Minus, Power, RefreshCw, TriangleAlert, Wrench } from "lucide-react";
import { Fragment, useCallback, useEffect, useState } from "react";
import { api, errText, type TakeoverCheck, type TakeoverHealth } from "../../api";
import { Spinner } from "../../components/controls";
import type { Shell } from "../../lib/shell";

function CheckIcon({ state }: { state: TakeoverCheck["state"] }) {
  if (state === "ok") return <CircleCheck size={14} strokeWidth={1.8} className="ok" />;
  if (state === "problem") return <TriangleAlert size={14} strokeWidth={1.8} className="err" />;
  if (state === "restart") return <TriangleAlert size={14} strokeWidth={1.8} style={{ color: "var(--warn)" }} />;
  if (state === "unknown") return <CircleHelp size={14} strokeWidth={1.8} className="dim" />;
  return <Minus size={14} strokeWidth={1.8} className="dim" />;
}

/** Settings › Takeover: checks what the takeover set up on the active controller and fixes what
 *  an older takeover left out (the MQTT broker's chain). Reads over SSH; a fix is one approval,
 *  and it applies at the next controller restart, which is offered as a second approval. */
export function TakeoverHealthCard({ shell }: { shell: Shell }) {
  const [health, setHealth] = useState<TakeoverHealth | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fixing, setFixing] = useState(false);

  const check = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setHealth(await api.takeoverHealth());
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  const directorId = shell.director?.id;
  useEffect(() => {
    setHealth(null);
    if (shell.connected) void check();
  }, [shell.connected, directorId, check]);

  const fix = async (kind: string) => {
    setFixing(true);
    try {
      const o = await shell.settle(kind === "restart_controller"
        ? api.systemAction({ action: "reboot" }, "Apply the MQTT broker's new chain")
        : api.trustBroker());
      if (o?.status === "applied" && kind !== "restart_controller") await check();
    } finally {
      setFixing(false);
    }
  };

  return (
    <section className="card" id="takeover">
      <h3>Takeover</h3>
      <p className="hint flush">
        What the takeover set up on {shell.director?.name ?? "the active controller"}, and a fix for anything a takeover from an older openComposer left out. Checking reads over SSH; a fix asks for your approval first.
      </p>
      {!shell.connected ? (
        <p className="dim">Connect to a controller to check it.</p>
      ) : (
        <div className="kv">
          {loading && !health && (
            <>
              <span className="k">Checking</span>
              <span className="row"><Spinner /><span className="dim small">logging in over SSH…</span></span>
            </>
          )}
          {error && (
            <>
              <span className="k">Problem</span>
              <span className="err">{error}</span>
            </>
          )}
          {health?.checks.map((c) => (
            <Fragment key={c.id}>
              <span className="k">MQTT</span>
              <span className="col">
                <span className="row">
                  <CheckIcon state={c.state} />
                  <span className={c.state === "problem" ? "err" : undefined}>{c.title}</span>
                </span>
                <span className="dim small">{c.detail}</span>
                {c.fix && (
                  <span className="row">
                    <button className="act small" disabled={fixing || !shell.writable} onClick={() => void fix(c.fix!)}
                            title={shell.writable ? undefined : "This controller is read-only in openComposer: switch it to approve each write in Directors"}>
                      {fixing ? <Spinner /> : c.fix === "restart_controller" ? <Power size={13} strokeWidth={1.8} /> : <Wrench size={13} strokeWidth={1.8} />}
                      {c.fix === "restart_controller" ? "Restart controller now" : fixing ? "Fixing…" : "Fix"}
                    </button>
                  </span>
                )}
              </span>
            </Fragment>
          ))}
          <span className="k" />
          <span className="row">
            <button className="act small" disabled={loading || fixing} onClick={() => void check()}>
              {loading ? <Spinner /> : <RefreshCw size={13} strokeWidth={1.8} />}Check again
            </button>
          </span>
        </div>
      )}
    </section>
  );
}
