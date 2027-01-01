import { Check, MapPin, Search, Sun, Sunset } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type LocationField, type PostcodePlace, type ProjectSettings as Settings } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Select, Spinner } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { LightingDefaultsPanel } from "./LightingDefaults";
import "../../styles/project.css";

/** The form, as text. */
interface Draft {
  postcode: string;
  country: string;
  latitude: string;
  longitude: string;
  time_zone: string;
  town: string;
  name: string;
  phone: string;
  email: string;
  address: string;
  notes: string;
}

function draftOf(s: Settings): Draft {
  const l = s.location, k = s.kept;
  return {
    postcode: l.postcode, country: l.country_code, latitude: l.latitude, longitude: l.longitude, time_zone: l.time_zone,
    town: k.town, name: k.owner.name, phone: k.owner.phone, email: k.owner.email, address: k.owner.address, notes: k.notes,
  };
}

const ZONES: string[] = (() => {
  try { return (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone") ?? []; } catch { return []; }
})();

function problems(d: Draft): Partial<Record<keyof Draft, string>> {
  const p: Partial<Record<keyof Draft, string>> = {};
  const deg = (v: string, max: number) => v.trim() !== "" && Number.isFinite(Number(v)) && Math.abs(Number(v)) <= max;
  if (!deg(d.latitude, 90)) p.latitude = "Degrees north, from −90 to 90";
  if (!deg(d.longitude, 180)) p.longitude = "Degrees east, from −180 to 180 (the Americas are negative)";
  if (!/^[A-Za-z_]+(\/[A-Za-z0-9_+-]+)*$/.test(d.time_zone.trim())) p.time_zone = "A zone name like America/New_York";
  if (d.postcode.length > 12 || /[^A-Za-z0-9 -]/.test(d.postcode)) p.postcode = "Letters, digits, spaces and hyphens";
  if (d.email.trim() && !/^[^\s@]+@[^\s@]+$/.test(d.email.trim())) p.email = "An email address";
  return p;
}

/** The project's settings, on the project's own Properties tab: where the house is (Director's,
 *  through an approval) and who owns it, with notes (kept by openComposer on this computer). */
export function ProjectSettings({ shell }: { shell: Shell }) {
  const s = useLoad(() => api.projectSettings(), [shell.rev]);
  if (!s.data) return s.error ? <Failure error={s.error} retry={s.reload} /> : <Loading what="Reading the project's settings" />;
  return (
    <>
      <Form key={JSON.stringify(s.data)} s={s.data} shell={shell} reload={s.reload} />
      <div className="proj proj-more"><LightingDefaultsPanel shell={shell} /></div>
    </>
  );
}

function Form({ s, shell, reload }: { s: Settings; shell: Shell; reload: () => void }) {
  const start = useMemo(() => draftOf(s), [s]);
  const [d, setD] = useState<Draft>(start);
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<{ places: PostcodePlace[]; note: string } | null>(null);
  const [looking, setLooking] = useState(false);
  const set = <K extends keyof Draft>(k: K, v: Draft[K]) => setD((x) => ({ ...x, [k]: v }));
  const why = shell.writable ? null : `${shell.director?.name ?? "This Director"} is read-only in openComposer: the location can't change, the owner and notes can`;
  const director: [LocationField, keyof Draft][] = [["country", "country"], ["postcode", "postcode"], ["latitude", "latitude"], ["longitude", "longitude"], ["time_zone", "time_zone"]];
  const dirChanged = director.filter(([, k]) => d[k].trim() !== start[k].trim());
  // Only what changes is checked: a project Director never had coordinates for still saves notes.
  const bad = Object.fromEntries(Object.entries(problems(d)).filter(([k]) => !director.some(([, dk]) => dk === k) || dirChanged.some(([, dk]) => dk === k))) as Partial<Record<keyof Draft, string>>;
  const ownerChanged = (["name", "phone", "email", "address"] as const).some((k) => d[k] !== start[k]);
  const keptChanged = ownerChanged || d.notes !== start.notes || d.town !== start.town;
  const dirty = dirChanged.length > 0 || keptChanged;
  const blocked = Object.keys(bad).length > 0 || (dirChanged.length > 0 && !!why);

  const lookUp = async () => {
    if (!d.postcode.trim()) return;
    setLooking(true);
    try {
      const country = s.postcode_countries.includes(d.country) ? d.country : undefined;
      const r = await api.findPostcode(d.postcode, country);
      setFound(r);
      if (r.places.length === 1) use(r.places[0]);
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setLooking(false);
    }
  };
  const use = (p: PostcodePlace) => {
    setD((x) => ({ ...x, country: p.country, latitude: p.latitude.toFixed(2), longitude: p.longitude.toFixed(2), time_zone: p.time_zone, town: p.region ? `${p.place}, ${p.region}` : p.place }));
    setFound(null);
  };

  const save = async () => {
    if (!dirty || blocked) return;
    setBusy(true);
    const args: Parameters<typeof api.setProjectSettings>[0] = {};
    for (const [f, k] of dirChanged) args[f] = d[k].trim();
    if (d.town !== start.town) args.town = d.town;
    if (d.notes !== start.notes) args.notes = d.notes;
    if (ownerChanged) args.owner = { name: d.name, phone: d.phone, email: d.email, address: d.address };
    try {
      const r = await api.setProjectSettings(args);
      if (r.status === "unchanged") toast.success(r.message);
      else await shell.settle(Promise.resolve(r));
      reload();
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const input = (k: keyof Draft, label: string, o: { mono?: boolean; width?: number; locked?: boolean; list?: string; placeholder?: string } = {}) => (
    <dd className={cx("proj-edit", bad[k] && "bad")}>
      <input className={cx(o.mono && "mono")} aria-label={label} value={d[k]} disabled={busy || (o.locked && !!why)} list={o.list}
        style={o.width ? { width: o.width } : undefined} placeholder={o.placeholder} spellCheck={false} autoComplete="off"
        onChange={(e) => set(k, e.target.value)} />
      {bad[k] && <span className="proj-err">{bad[k]}</span>}
    </dd>
  );
  // A select can't hold an empty value: a country Director never had shows as "none".
  const countries = s.countries.some((c) => c.code === d.country) ? s.countries : [{ code: d.country || "none", name: d.country || "Not set" }, ...s.countries];

  return (
    <div className="proj">
      <div className="proj-bar">
        <span className="proj-title">Project settings</span>
        <span className="grow" />
        {dirty && <button className="act small" disabled={busy} onClick={() => { setD(start); setFound(null); }}>Discard</button>}
        <Tip text={dirChanged.length ? "Location changes go on an approval card; the owner and notes save on this computer" : "The owner, town and notes save on this computer"}>
          <span>
            <button className="act small primary" disabled={busy || !dirty || blocked} onClick={() => void save()}>
              {busy ? <Spinner /> : <Check size={13} strokeWidth={1.8} />}Save
            </button>
          </span>
        </Tip>
      </div>

      <div className="proj-group">
        <div className="proj-gh"><MapPin size={12} strokeWidth={2} />Location</div>
        <p className="hint flush">Director keeps these. The Scheduler's sunrise and sunset times follow the coordinates and time zone.{why && ` ${why}.`}</p>
        <dl>
          <dt>Postcode or ZIP</dt>
          <dd className={cx("proj-edit", bad.postcode && "bad")}>
            <input className="mono" aria-label="Postcode or ZIP" value={d.postcode} disabled={busy || !!why} style={{ width: 120 }} spellCheck={false} autoComplete="off"
              onChange={(e) => set("postcode", e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void lookUp(); }} />
            <Tip text="Fill in the town, coordinates and time zone from openComposer's built-in postcode table (US, Canada, UK, Australia, New Zealand). Nothing is asked of any outside service.">
              <span><button className="act small" disabled={busy || looking || !d.postcode.trim()} onClick={() => void lookUp()}>
                {looking ? <Spinner /> : <Search size={13} strokeWidth={1.8} />}Look up
              </button></span>
            </Tip>
            {bad.postcode && <span className="proj-err">{bad.postcode}</span>}
          </dd>
          {found && (
            <>
              <dt />
              <dd className="proj-found">
                {found.places.length > 1 && (
                  <ul>{found.places.map((p) => (
                    <li key={`${p.country}:${p.postcode}:${p.place}`}>
                      <button className="sys-link" onClick={() => use(p)}>{p.place}, {p.region} <span className="dim">{p.country_name} · {p.time_zone}</span></button>
                    </li>
                  ))}</ul>
                )}
                <span className="dim small">{found.note}</span>
              </dd>
            </>
          )}
          <dt>Country</dt>
          <dd className="proj-edit">
            <Select label="Country" value={d.country || "none"} disabled={busy || !!why} onValueChange={(v) => set("country", v === "none" ? "" : v)}
              options={countries.map((c) => ({ value: c.code, label: c.name }))} />
          </dd>
          <dt>Latitude</dt>
          {input("latitude", "Latitude", { mono: true, width: 120, locked: true })}
          <dt>Longitude</dt>
          {input("longitude", "Longitude", { mono: true, width: 120, locked: true })}
          <dt>Time zone</dt>
          {input("time_zone", "Time zone", { mono: true, width: 220, locked: true, list: ZONES.length ? "proj-zones" : undefined })}
          <dt>Town</dt>
          {input("town", "Town", { placeholder: s.location.city_name || "From the postcode" })}
          {s.location.city_name && s.location.city_name !== d.town && <>
            <dt />
            <dd className="dim small">Director names the town “{s.location.city_name}”. openComposer keeps its own: Director has no call that changes it.</dd>
          </>}
          <dt>Today</dt>
          <dd className="proj-sun">
            {s.sun?.sunrise ? <>
              <span><Sun size={13} strokeWidth={1.8} />Sunrise {s.sun.sunrise}</span>
              <span><Sunset size={13} strokeWidth={1.8} />Sunset {s.sun.sunset}</span>
              <span className="dim small">at the saved location, {s.location.time_zone} time</span>
            </> : s.sun ? <span className="dim">No sunrise or sunset there today</span> : <span className="dim">Set the coordinates and time zone to see sunrise and sunset</span>}
          </dd>
        </dl>
        {ZONES.length > 0 && <datalist id="proj-zones">{ZONES.map((z) => <option key={z} value={z} />)}</datalist>}
      </div>

      <div className="proj-group">
        <div className="proj-gh">Owner and contact</div>
        <p className="hint flush">openComposer keeps these on this computer, for this project only. Nothing is sent to the controller.</p>
        <dl>
          <dt>Name</dt>
          {input("name", "Owner's name")}
          <dt>Phone</dt>
          {input("phone", "Phone", { width: 200 })}
          <dt>Email</dt>
          {input("email", "Email")}
          <dt>Address</dt>
          <dd className="proj-edit">
            <textarea aria-label="Address" rows={3} value={d.address} disabled={busy} onChange={(e) => set("address", e.target.value)} />
          </dd>
        </dl>
      </div>

      <div className="proj-group">
        <div className="proj-gh">Notes</div>
        <textarea className="proj-notes" aria-label="Project notes" rows={6} value={d.notes} disabled={busy}
          placeholder="Anything the next person to work on this house should know: where the rack is, how the owners like things, what was left to do."
          onChange={(e) => set("notes", e.target.value)} />
      </div>
    </div>
  );
}
