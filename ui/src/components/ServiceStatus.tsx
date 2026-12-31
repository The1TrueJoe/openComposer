/** Snap One service status: what Snap One's status page reports about the cloud services a
 *  screen leans on, shown beside it, and the Settings card that turns it off. Nothing shows when
 *  all is clear or the page can't be read. The backend caches it for five minutes. */

import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type ServiceArea, type ServiceStatus } from "../api";
import type { Shell } from "../lib/shell";
import { ago } from "../lib/ui";
import { Switch } from "./controls";

const open = (url: string) => void api.openUrl(url).catch((e) => toast.error(errText(e)));

/** One line per thing Snap One reports about `area`. `again` changes when the screen retries
 *  (after a failure, say), so the note is looked up again with it. */
export function ServiceNote({ area, again }: { area: ServiceArea; again?: unknown }) {
  const [s, setS] = useState<ServiceStatus | null>(null);
  useEffect(() => {
    let live = true;
    api.serviceStatus(area).then((r) => { if (live) setS(r); }, () => { if (live) setS(null); });
    return () => { live = false; };
  }, [area, again]);
  const notes = s?.notes ?? [];
  if (!notes.length || !s) return null;
  return (
    <div className="service-note" role="status">
      {notes.map((n) => <p key={n} className="warn">{n}.</p>)}
      <button className="link dim small" onClick={() => open(s.page)}>Snap One service status</button>
    </div>
  );
}

export function ServiceStatusCard({ shell }: { shell: Shell }) {
  const on = shell.status.config.service_status ?? true;
  const [s, setS] = useState<ServiceStatus | null>(null);
  useEffect(() => {
    if (!on) { setS(null); return; }
    let live = true;
    api.serviceStatus().then((r) => { if (live) setS(r); }, () => { if (live) setS(null); });
    return () => { live = false; };
  }, [on]);
  const set = (v: boolean) => void api.setServiceStatus(v).catch((e) => toast.error(errText(e)));
  const sum = s?.available ? s.summary : undefined;
  const clear = sum && !sum.components.length && !sum.incidents.length;
  return (
    <section className="card" id="service-status">
      <h3>Snap One service status</h3>
      <p className="hint flush">Read Snap One's public status page and say beside driver searches, driver downloads and system updates when a service they use is having trouble. Read only, at most every five minutes.</p>
      <div className="row" style={{ gap: 10 }}>
        <label className="inline-switch"><Switch checked={on} onCheckedChange={set} label="Show Snap One service status" />Show Snap One service status</label>
        <button className="link dim small" onClick={() => open(s?.page ?? "https://status.snapone.com")}>Open the status page</button>
      </div>
      {on && sum && (
        <div className="service-summary">
          <p className={clear ? "dim" : "warn"}>{clear ? "All clear" : sum.description}{sum.updated_at && <span className="dim">, updated {ago(sum.updated_at)}</span>}</p>
          {sum.components.map((c) => <p key={c.name} className="warn small">{c.group ? `${c.group}: ` : ""}{c.name}: {c.status_text}</p>)}
          {sum.incidents.map((i) => <p key={i.url || i.name} className="small">Incident: <button className="link" onClick={() => open(i.url || sum.url)}>{i.name}</button> <span className="dim">({i.status.replace(/_/g, " ")})</span></p>)}
          {sum.maintenances.map((m) => <p key={m.url || m.name} className="small dim">Maintenance{m.status === "in_progress" ? " under way" : ` from ${new Date(m.since).toLocaleString()}`}: {m.name}</p>)}
        </div>
      )}
    </section>
  );
}
