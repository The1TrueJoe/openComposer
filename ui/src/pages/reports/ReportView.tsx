/** One report laid out as a document: the same markup on screen (as a sheet of paper) and in
 *  print. Pure rendering from the backend's report data; exporting is the page's job. */

import { FileDown } from "lucide-react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import type { Report, ReportBlock, ReportFact, ReportScript, ReportTable } from "../../api";
import { cx } from "../../lib/ui";
// With what draws a report, not the first load: the pages that print import this.
import "../../styles/reports.css";

export interface ReportViewProps {
  report: Report;
  /** A section of the UI's own before the backend's (the connection diagram). */
  lead?: { title?: string; intro?: string; node: ReactNode };
  /** A CSV button beside each table title; absent in print. */
  onCsv?: (table: ReportTable) => void;
  /** Start each room (each group of a grouped table, each room section) on a new page. */
  roomPages?: boolean;
}

export function ReportView({ report, lead, onCsv, roomPages }: ReportViewProps) {
  const b = report.branding;
  const when = new Date(report.generated.replace(" ", "T"));
  const date = isNaN(when.getTime()) ? report.generated : when.toLocaleString([], { dateStyle: "long", timeStyle: "short" });
  return (
    <article className={cx("report", roomPages && "room-pages")}>
      <header className="r-head">
        {(b.logo || b.dealer) && (
          <div className="r-dealer">
            {b.logo && <img src={b.logo} alt="" />}
            <div>
              {b.dealer && <div className="r-dealer-name">{b.dealer}</div>}
              {b.contact && <div className="r-dealer-contact">{b.contact}</div>}
            </div>
          </div>
        )}
        <h1>{report.title}</h1>
        <p className="r-sub">{report.subject} <span aria-hidden>·</span> {date}</p>
      </header>
      {report.facts.length > 0 && <Facts facts={report.facts} />}
      {lead && (
        <section className="r-section first">
          {lead.title && <h2>{lead.title}</h2>}
          {lead.intro && <p className="r-intro">{lead.intro}</p>}
          {lead.node}
        </section>
      )}
      {report.sections.map((s, i) => (
        <section key={`${i}-${s.title}`} className={cx("r-section", !lead && i === 0 && "first", s.room && "room")}>
          <h2>{s.title}</h2>
          {s.intro && <p className="r-intro">{s.intro}</p>}
          {s.blocks.map((blk, j) => <Block key={j} block={blk} onCsv={onCsv} />)}
        </section>
      ))}
      {report.notes.length > 0 && (
        <section className="r-section r-notes">
          <h2>Notes</h2>
          <ul>{report.notes.map((n, i) => <li key={i}>{n}</li>)}</ul>
        </section>
      )}
      <Watermark />
    </article>
  );
}

function Block({ block, onCsv }: { block: ReportBlock; onCsv?: (t: ReportTable) => void }) {
  if (block.type === "facts") return <Facts facts={block.facts} />;
  if (block.type === "script") return <Script script={block} />;
  return <Table table={block} onCsv={onCsv} />;
}

function Facts({ facts }: { facts: ReportFact[] }) {
  return (
    <dl className="r-facts">
      {facts.map((f) => (
        <div key={f.label}><dt>{f.label}</dt><dd>{f.value}</dd></div>
      ))}
    </dl>
  );
}

function Script({ script }: { script: ReportScript }) {
  return (
    <div className="r-script">
      <h3>{script.title}{script.subtitle && <span className="r-script-of">{script.subtitle}</span>}</h3>
      <ol>
        {script.lines.map((l, i) => (
          <li key={i} className={cx(!l.enabled && "off")} style={{ paddingLeft: `${l.depth * 1.4}em` }}>
            <span>{l.text}</span>{!l.enabled && <span className="r-off"> (disabled)</span>}
          </li>
        ))}
      </ol>
    </div>
  );
}

function Swatch({ hex }: { hex: string }) {
  if (!/^[0-9a-f]{6}$/i.test(hex)) return <>{hex}</>;
  return <span className="r-color"><span className="r-swatch" style={{ background: `#${hex}` }} />#{hex}</span>;
}

/** Rows split where the grouping column changes (rows come sorted that way). */
function groups(t: ReportTable): [string | null, string[][]][] {
  if (t.group_by == null) return [[null, t.rows]];
  const out: [string, string[][]][] = [];
  for (const r of t.rows) {
    const g = r[t.group_by];
    if (!out.length || out[out.length - 1][0] !== g) out.push([g, []]);
    out[out.length - 1][1].push(r);
  }
  return out;
}

function Table({ table, onCsv }: { table: ReportTable; onCsv?: (t: ReportTable) => void }) {
  const cols = table.columns.map((c, i) => ({ ...c, i })).filter((c) => c.i !== table.group_by);
  const csv = onCsv && table.rows.length > 0 && (
    <button className="act small r-csv" onClick={() => onCsv(table)}><FileDown size={13} strokeWidth={1.8} />Export CSV</button>
  );
  if (!table.rows.length) return <p className="r-empty">{table.empty}</p>;
  // Fixed shares when the table gives them, so a long name widens nothing and breaks no word.
  const total = cols.reduce((n, c) => n + (c.width ?? 0), 0);
  const fixed = total > 0;
  const colgroup = fixed && (
    <colgroup>{cols.map((c) => <col key={c.i} style={{ width: `${((c.width ?? 10) / total) * 100}%` }} />)}</colgroup>
  );
  const head = (
    <thead><tr>{cols.map((c) => <th key={c.i}>{c.name}</th>)}</tr></thead>
  );
  const body = (rows: string[][]) => (
    <tbody>
      {rows.map((r, n) => (
        <tr key={n}>{cols.map((c) => <td key={c.i}>{c.color ? <Swatch hex={r[c.i]} /> : r[c.i]}</td>)}</tr>
      ))}
    </tbody>
  );
  return (
    <div className="r-table">
      {csv && <div className="r-table-tools">{csv}</div>}
      {groups(table).map(([g, rows], k) => (
        <div key={k} className={cx("r-group", g != null && "grouped")}>
          {g != null && <h3>{g}</h3>}
          <table className={cx(fixed && "fixed")}>{colgroup}{head}{body(rows)}</table>
        </div>
      ))}
    </div>
  );
}

/** The app's mark in a corner of every page: fixed, so print repeats it on each sheet. */
export function Watermark() {
  return (
    <div className="r-watermark" aria-hidden>
      <svg width="12" height="12" viewBox="0 0 24 24">
        <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="2.2" />
        <path d="M8 12h8M12 8v8" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
      </svg>
      <span>open<b>Composer</b></span>
    </div>
  );
}

/** What the print dialog sees: a copy at the top of the document, outside the app's scrolling
 *  panes (which would cut it to one page), hidden on screen. See styles/reports.css. */
export function PrintCopy({ children }: { children: ReactNode }) {
  // Chromium puts the corner mark in the page margin (styles/reports.css @page); others use the fixed one.
  const marks = /Chrome\//.test(navigator.userAgent);
  return createPortal(<div className={cx("report-print paper-tones", marks && "page-marks")}>{children}</div>, document.body);
}
