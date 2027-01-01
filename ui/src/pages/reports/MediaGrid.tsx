/** The media grid: every room against every Watch or Listen source, each cell saying whether the
 *  room plays it and, on hover or click, why or why not. Read-only; copies as text or CSV what
 *  the filters show. */

import { RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { api, type MediaCell, type MediaMenu } from "../../api";
import { CopyButton, Spinner, Switch } from "../../components/controls";
import { Failure, Loading } from "../../components/shell";
import type { Shell } from "../../lib/shell";
import { isGap, toCsv, toText, view } from "../../lib/mediaGrid";
import { cx, plural, useLoad } from "../../lib/ui";
// With the page, not the first load.
import "../../styles/reports.css";

const MENUS: { id: MediaMenu; label: string }[] = [{ id: "watch", label: "Watch" }, { id: "listen", label: "Listen" }];

const WORD: Record<MediaCell["status"], string> = {
  plays: "Plays", hidden: "Hidden here", no_path: "Can't play here", controller_missing: "The controller doesn't offer it", none: "No path",
};

function Mark({ c }: { c: MediaCell | undefined }) {
  if (!c || c.status === "none") return null;
  return <i className={cx("mg-mark", c.status === "plays" ? (c.silent ? "silent" : "plays") : c.status === "hidden" ? "hidden" : "gap")} aria-hidden />;
}

export function MediaGrid({ shell }: { shell: Shell }) {
  const g = useLoad(() => api.mediaGrid(), [shell.rev]);
  const [menu, setMenu] = useState<MediaMenu>("watch");
  const [room, setRoom] = useState("");
  const [source, setSource] = useState("");
  const [gapsOnly, setGapsOnly] = useState(false);
  // Hovered, or clicked to keep: [room index, source index] in the shown view.
  const [hover, setHover] = useState<[number, number] | null>(null);
  const [pinned, setPinned] = useState<[number, number] | null>(null);

  const m = g.data?.[menu];
  const v = useMemo(() => (m ? view(m, { room, source, gapsOnly }) : null), [m, room, source, gapsOnly]);
  const at = (e: React.MouseEvent): [number, number] | null => {
    const td = (e.target as HTMLElement).closest<HTMLElement>("[data-r]");
    return td ? [Number(td.dataset.r), Number(td.dataset.s)] : null;
  };
  const shown = pinned ?? hover;
  const detail = v && shown ? { r: v.rooms[shown[0]], s: v.sources[shown[1]], c: v.rooms[shown[0]]?.cells[shown[1]] } : null;

  return (
    <div className="panel">
      <div className="filters mg-tools">
        <span className="seg" role="group" aria-label="Menu">
          {MENUS.map((x) => (
            <button key={x.id} className={cx("act small", menu === x.id && "on")} aria-pressed={menu === x.id}
              onClick={() => { setMenu(x.id); setPinned(null); setHover(null); }}>
              {x.label}{g.data && <span className="dim"> {g.data[x.id].counts.gaps ? `· ${plural(g.data[x.id].counts.gaps, "gap")}` : ""}</span>}
            </button>
          ))}
        </span>
        <input type="search" placeholder="Rooms" aria-label="Filter rooms" value={room} onChange={(e) => setRoom(e.target.value)} />
        <input type="search" placeholder="Sources" aria-label="Filter sources" value={source} onChange={(e) => setSource(e.target.value)} />
        <label className="inline-switch"><Switch checked={gapsOnly} onCheckedChange={setGapsOnly} label="Gaps only" />Gaps only</label>
        <span className="grow" />
        <button className="act" disabled={g.loading} onClick={g.reload}>{g.loading ? <Spinner /> : <RefreshCw size={14} strokeWidth={1.8} />}Refresh</button>
        {v && g.data && <CopyButton label="Copy as text" text={toText(v, menu, g.data.project)} />}
        {v && <CopyButton label="Copy CSV" text={toCsv(v)} />}
      </div>
      <div className="panel-body mg-body">
        {g.error && !g.data && <div className="pad"><Failure error={g.error} retry={g.reload} /></div>}
        {!g.data && !g.error && <Loading what="Working out what every room can play" />}
        {g.data && m && v && <>
          <p className="hint mg-sum">
            {plural(m.counts.plays, "room and source pair", "room and source pairs")} play, {m.counts.hidden} hidden, {plural(m.counts.gaps, "gap")}.
            {" "}{g.data.from === "project" ? "From the project's connections; the controller's menus couldn't be read." : "From the project's connections, checked against the controller's own menus."}
            <span className="mg-legend">
              <span><i className="mg-mark plays" />plays</span><span><i className="mg-mark silent" />no sound path</span>
              <span><i className="mg-mark hidden" />hidden by the room</span><span><i className="mg-mark gap" />gap</span>
            </span>
          </p>
          {!v.rooms.length || !v.sources.length
            ? <p className="hint">{gapsOnly ? "No gaps among these rooms and sources." : "No rooms or sources match."}</p>
            : (
              <div className="mg-wrap">
                <table className="mg" onMouseOver={(e) => setHover(at(e))} onMouseLeave={() => setHover(null)}
                  onClick={(e) => { const p = at(e); setPinned((was) => (p && was && was[0] === p[0] && was[1] === p[1] ? null : p)); }}>
                  <thead>
                    <tr>
                      <th className="mg-corner">{plural(v.rooms.length, "room")} · {plural(v.sources.length, "source")}</th>
                      {v.sources.map((s, i) => (
                        <th key={s.id} className={cx("mg-src", !s.connected && "loose", shown?.[1] === i && "on")}
                          title={`${s.name}${s.room ? ` (${s.room})` : ""}: ${s.connected ? `plays in ${plural(s.rooms, "room")}` : "its outputs aren't connected to anything"}`}>
                          <span>{s.name}{s.room && <small>{s.room}</small>}</span>
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {v.rooms.map(({ room: r, cells }, ri) => (
                      <tr key={r.id} className={cx(shown?.[0] === ri && "on")}>
                        <th className={cx("mg-room", r.hidden && "dim")} title={r.endpoints.length ? `On ${r.endpoints.map((e) => e.name).join(", ")}` : r.note ?? ""}>
                          <span>{r.name}{r.floor && <small>{r.floor}</small>}</span>
                          {r.note && <em className={cx(!r.endpoints.length ? "warn" : "dim")}>{r.note}</em>}
                        </th>
                        {cells.map((c, si) => (
                          <td key={v.sources[si].id} data-r={ri} data-s={si} title={c?.reason}
                            aria-label={`${r.name}, ${v.sources[si].name}: ${c ? WORD[c.status] : "No path"}`}
                            className={cx(c && isGap(c) && "gap", pinned?.[0] === ri && pinned?.[1] === si && "sel")}>
                            <Mark c={c} />
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          <div className="mg-detail" aria-live="polite">
            {detail?.c
              ? <><b>{detail.r.room.name} · {detail.s.name}</b><span className={cx(isGap(detail.c) && "warn")}>{WORD[detail.c.status]}{detail.c.silent ? ", no sound path" : ""}.</span> {detail.c.reason}</>
              : <span className="dim">Point at a cell to see why a room can or can't play a source; click to keep it here.</span>}
          </div>
        </>}
      </div>
    </div>
  );
}
