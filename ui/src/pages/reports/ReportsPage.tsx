/** Reports (Composer Pro's Reports): connections, programming, lighting with the keycap
 *  engraving list, the system, and a home guide for the people who live there, each laid out to
 *  print or save as PDF, with CSV for every table; and the media grid, every room against every
 *  source. Reads only; the header's dealer name and logo are kept in openComposer's settings. */

import { Cable, Code2, FileDown, FileText, Grid3x3, House, Lightbulb, Printer, RefreshCw, Server } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api, errText, type Report, type ReportKind, type ReportTable } from "../../api";
import { Tip } from "../../components/Dialogs";
import { Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import { baseName, pickFiles, pickSavePath } from "../../lib/files";
import type { Shell } from "../../lib/shell";
import { cx, useLoad } from "../../lib/ui";
import { FlowSheets } from "../../components/FlowSvg";
import { SHOWN, build, owners, paginate, places } from "../../lib/flow";
import { MediaGrid } from "./MediaGrid";
import { PrintCopy, ReportView } from "./ReportView";

const KINDS: { id: ReportKind; label: string; about: string; icon: typeof Cable }[] = [
  { id: "connections", label: "Connections", about: "Every device's inputs and outputs and what each is wired to, by room, with network addresses.", icon: Cable },
  { id: "programming", label: "Programming", about: "Every programmed event with its script.", icon: Code2 },
  { id: "lighting", label: "Lighting", about: "Loads, keypads with button names and LED colours, the keycap engraving list and scenes.", icon: Lightbulb },
  { id: "system", label: "System", about: "Controllers, OS version, devices and drivers with versions, Zigbee and agents.", icon: Server },
  { id: "homeowner", label: "Home guide", about: "For the homeowner, in plain words: each room, what its keypad buttons do, scenes and schedules.", icon: House },
];
/** Not a printed report: a grid to explore, copied as text or CSV. */
const MEDIA = { id: "media", label: "Media grid", about: "Every room against every source it can watch or listen to, with why the others can't play.", icon: Grid3x3 } as const;

const fileSafe = (s: string) => s.replace(/[\\/:*?"<>|]+/g, "_").trim();

export function ReportsPage({ shell }: { shell: Shell }) {
  const [kind, setKind] = useState<ReportKind | "media">("connections");
  const [roomPages, setRoomPages] = useState(false);
  const r = useLoad<Report | null>(() => (kind === "media" ? Promise.resolve(null) : api.report(kind)), [kind, shell.rev]);
  // The header follows the settings as they are edited, without building the report again.
  const b = shell.status.config.reports;
  const report = r.data?.kind === kind
    ? { ...r.data, branding: { dealer: b?.dealer || null, contact: b?.contact || null, logo: b?.logo ?? null } }
    : null;
  // The whole-house flowchart, from the same connection list and tree the Connections graph uses.
  const chart = useLoad(async () => {
    if (kind !== "connections") return null;
    const [rows, tree] = await Promise.all([api.connections(), api.tree()]);
    const g = build(rows.connections, owners(tree.tree), [], true, SHOWN);
    return { ...g, sheets: await paginate(g.boxes, g.wires, places(tree.tree)) };
  }, [kind, shell.rev]);
  const sheets = chart.data?.sheets ?? [];
  const lead = kind === "connections" && chart.data ? {
    title: sheets.length > 1 ? "Connection diagrams" : "Connection diagram",
    intro: "Every device wired by video, audio or control, in its room, sources on the left."
      + (sheets.length > 1 ? ` The first shows the whole house; the ones after it draw it in parts large enough to read: ${sheets.slice(1).map((s) => s.title).join(", ")}.` : ""),
    node: chart.data.boxes.length
      ? <FlowSheets sheets={sheets} label="Connection diagram" />
      : <p className="r-empty">Nothing is wired by video, audio or control.</p>,
  } : undefined;

  const saveCsv = async (t: ReportTable) => {
    if (!report || kind === "media") return;
    const path = await pickSavePath(`Save ${t.title.toLowerCase()} as CSV`, `${fileSafe(`${report.subject} ${t.title}`)}.csv`, ["csv"]);
    if (!path) return;
    try {
      const o = await api.saveReportCsv(kind, t.id, path);
      toast.success(`Saved ${o.rows} rows`, { description: path });
    } catch (e) {
      toast.error(errText(e));
    }
  };
  const saveMarkdown = async () => {
    if (!report || kind === "media") return;
    const path = await pickSavePath("Save report as Markdown", `${fileSafe(`${report.subject} ${report.title}`)}.md`, ["md"]);
    if (!path) return;
    try {
      await api.saveReportMarkdown(kind, path);
      toast.success("Saved the report", { description: path });
    } catch (e) {
      toast.error(errText(e));
    }
  };
  const print = async () => {
    // The print copy is already in the page (below); the dialog prints only it.
    document.title = report ? `${report.subject} ${report.title}` : "openComposer";
    try {
      await api.printWindow();
    } catch (e) {
      toast.error(errText(e));
    }
  };
  useEffect(() => () => { document.title = "openComposer"; }, []);

  const engraving = report?.kind === "lighting" ? report.sections.flatMap((s) => s.blocks).find((b) => b.type === "table" && b.id === "engraving") : undefined;

  return (
    <Panes id="reports">
      <SidePane id="report-list" side="left" title="Reports" defaultSize={300} minSize={240} maxSize={460}>
        <div className="panel-body">
          <div className="report-kinds" role="listbox" aria-label="Reports">
            {KINDS.map((k) => (
              <button key={k.id} role="option" aria-selected={kind === k.id} className={cx("report-kind", kind === k.id && "sel")} onClick={() => setKind(k.id)}>
                <k.icon size={15} strokeWidth={1.8} />
                <span><b>{k.label}</b><small>{k.about}</small></span>
              </button>
            ))}
            <button role="option" aria-selected={kind === MEDIA.id} className={cx("report-kind", kind === MEDIA.id && "sel")} onClick={() => setKind(MEDIA.id)}>
              <MEDIA.icon size={15} strokeWidth={1.8} />
              <span><b>{MEDIA.label}</b><small>{MEDIA.about}</small></span>
            </button>
          </div>
          <BrandingForm shell={shell} />
        </div>
      </SidePane>
      <Grip />
      <MainPane id="report">
        {kind === "media" ? <MediaGrid shell={shell} /> : <div className="panel">
          <div className="filters report-tools">
            <button className="act" disabled={r.loading} onClick={r.reload}>{r.loading ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Refresh</button>
            <label className="inline-switch"><Switch checked={roomPages} onCheckedChange={setRoomPages} label="Each room on a new page" />Each room on a new page</label>
            <span className="grow" />
            {engraving?.type === "table" && (
              <button className="act" disabled={!engraving.rows.length} onClick={() => saveCsv(engraving)}><FileDown size={14} strokeWidth={1.8} />Engraving CSV…</button>
            )}
            <button className="act" disabled={!report} onClick={saveMarkdown}><FileText size={14} strokeWidth={1.8} />Markdown…</button>
            <Tip text="Opens the print dialog: choose a printer, or Save as PDF">
              <button className="act primary" disabled={!report} onClick={print}><Printer size={14} strokeWidth={1.8} />Print or save as PDF…</button>
            </Tip>
          </div>
          <div className="panel-body report-desk">
            {r.error && !report && <div className="pad"><Failure error={r.error} retry={r.reload} /></div>}
            {!report && !r.error && <Loading what="Building the report" />}
            {report && (
              <div className="report-sheet paper-tones">
                <ReportView report={report} lead={lead} onCsv={saveCsv} roomPages={roomPages} />
              </div>
            )}
          </div>
        </div>}
      </MainPane>
      {report && <PrintCopy><ReportView report={report} lead={lead} roomPages={roomPages} /></PrintCopy>}
    </Panes>
  );
}

/** The report header: who prepared it. */
function BrandingForm({ shell }: { shell: Shell }) {
  const saved = shell.status.config.reports ?? { dealer: "", contact: "", logo: null };
  const [dealer, setDealer] = useState(saved.dealer);
  const [contact, setContact] = useState(saved.contact);
  const [busy, setBusy] = useState(false);
  useEffect(() => { setDealer(saved.dealer); setContact(saved.contact); }, [saved.dealer, saved.contact]);
  const dirty = dealer.trim() !== saved.dealer || contact.trim() !== saved.contact;

  const save = async (logoPath: string | null = null, clearLogo = false): Promise<boolean> => {
    setBusy(true);
    try {
      await api.setReportBranding(dealer, contact, logoPath, clearLogo);
      shell.refreshStatus();
      return true;
    } catch (e) {
      toast.error(errText(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const chooseLogo = async () => {
    const [path] = await pickFiles({ title: "Choose a logo", extensions: ["png", "jpg", "jpeg", "svg", "webp", "gif"] });
    if (path && await save(path)) toast.success(`Logo set from ${baseName(path)}`);
  };

  return (
    <div className="report-brand">
      <h3>Header</h3>
      <p className="hint flush">Your name and logo at the top of every report.</p>
      <label>Company or dealer<input value={dealer} placeholder="Optional" onChange={(e) => setDealer(e.target.value)} /></label>
      <label>Contact line<input value={contact} placeholder="Phone, email or website" onChange={(e) => setContact(e.target.value)} /></label>
      <div className="report-logo">
        {saved.logo ? <img src={saved.logo} alt="Logo" /> : <span className="dim">No logo</span>}
        <span className="grow" />
        <button className="act small" disabled={busy} onClick={chooseLogo}>{saved.logo ? "Replace…" : "Choose…"}</button>
        {saved.logo && <button className="act small quiet" disabled={busy} onClick={() => save(null, true)}>Remove</button>}
      </div>
      <button className="act small primary" disabled={!dirty || busy} onClick={() => save()}>{busy ? <Spinner /> : null}Save header</button>
    </div>
  );
}
