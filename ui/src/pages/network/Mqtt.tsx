import { Eraser, Pause, Play, Search, Send } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { api, errText, type Events, type MqttSnapshot, type MqttTopic } from "../../api";
import { Tip } from "../../components/Dialogs";
import { CopyButton, Spinner, Switch } from "../../components/controls";
import type { Shell } from "../../lib/shell";
import { cx, plural, useFollow } from "../../lib/ui";

/** A topic path split on "/", for the tree. */
interface Branch {
  name: string;
  path: string;
  topic?: MqttTopic;
  children: Branch[];
  count: number;
}

function tree(topics: MqttTopic[]): Branch {
  const root: Branch = { name: "", path: "", children: [], count: 0 };
  for (const t of topics) {
    let node = root;
    const parts = t.topic.split("/");
    parts.forEach((part, i) => {
      const path = parts.slice(0, i + 1).join("/");
      let next = node.children.find((c) => c.path === path);
      if (!next) {
        next = { name: part || "(empty)", path, children: [], count: 0 };
        node.children.push(next);
      }
      next.count += t.count;
      node = next;
    });
    node.topic = t;
  }
  const sort = (b: Branch) => { b.children.sort((x, y) => x.name.localeCompare(y.name)); b.children.forEach(sort); };
  sort(root);
  return root;
}

const ago = (ms: number) => {
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  return s < 60 ? `${s} s ago` : s < 3600 ? `${Math.round(s / 60)} min ago` : new Date(ms).toLocaleTimeString();
};

/** The controller's MQTT broker, live: every topic it carries with the last message, how many
 *  and when. Watching only subscribes; publishing is one approved change. */
export function Mqtt({ shell }: { shell: Shell }) {
  const [filter, setFilter] = useState("#");
  const [applied, setApplied] = useState("#");
  const [q, setQ] = useState("");
  const [paused, setPaused] = useState(false);
  const [snap, setSnap] = useState<MqttSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sel, setSel] = useState<string | null>(null);

  // Start the watch for this filter; stop it when the page goes.
  useEffect(() => {
    let live = true;
    setError(null);
    api.mqttWatch(applied).catch((e) => live && setError(errText(e)));
    return () => { live = false; };
  }, [applied, shell.director?.id]);
  useEffect(() => () => { void api.mqttStop().catch(() => {}); }, [shell.director?.id]);

  // Read when the backend says the watch has something new (`mqtt`), not on a timer.
  const site = shell.director?.id;
  const asked = useRef(0);
  const read = () => {
    if (paused) return;
    const n = ++asked.current;
    api.mqttSnapshot({ history: 10, payload_cap: 20000 }).then((s) => {
      if (n !== asked.current) return;
      setSnap(s);
      if (s.state?.phase === "failed") setError(s.state.error);
    }, (e) => n === asked.current && setError(errText(e)));
  };
  useFollow(read, paused ? "" : `${site}:${applied}`, [["mqtt", (e: Events["mqtt"]) => !paused && e.director === site]]);

  const topics = useMemo(() => {
    const all = snap?.snapshot.topics ?? [];
    const needle = q.trim().toLowerCase();
    return needle ? all.filter((t) => t.topic.toLowerCase().includes(needle)) : all;
  }, [snap, q]);
  const root = useMemo(() => tree(topics), [topics]);
  const picked = topics.find((t) => t.topic === sel) ?? null;
  const state = snap?.state;

  return (
    <div className="mq">
      <div className="filters flush">
        <form className="mq-sub" onSubmit={(e) => { e.preventDefault(); setApplied(filter.trim() || "#"); }}>
          <label className="tool-label" htmlFor="mq-filter">Subscribe to</label>
          <input id="mq-filter" className="mono" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="#" />
          <button className="act small" type="submit" disabled={(filter.trim() || "#") === applied}>Apply</button>
        </form>
        <span className="search-box inline"><Search size={12} strokeWidth={1.8} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter topics" aria-label="Filter topics" />
        </span>
        <span className="grow" />
        <span className={cx("sys-live", (paused || state?.phase !== "subscribed") && "paused", (error || state?.phase === "failed") && "bad")}>
          <i />{error || state?.phase === "failed" ? "Not connected" : paused ? "Paused" : state?.phase === "subscribed" ? "Live" : "Connecting"}
        </span>
        <Tip text={paused ? "Resume" : "Pause the view (the watch keeps collecting)"}>
          <button className={cx("icon-btn", paused && "on")} aria-label={paused ? "Resume" : "Pause"} onClick={() => setPaused(!paused)}>
            {paused ? <Play size={13} strokeWidth={1.8} /> : <Pause size={13} strokeWidth={1.8} />}
          </button>
        </Tip>
        <Tip text="Forget what was seen so far">
          <button className="icon-btn" aria-label="Clear" onClick={() => { void api.mqttWatch(applied, true); setSel(null); }}><Eraser size={13} strokeWidth={1.8} /></button>
        </Tip>
      </div>
      {state && (
        <p className="hint flush">
          {state.broker} · {state.login}. {plural(snap?.snapshot.topics_seen ?? 0, "topic")}, {plural(snap?.snapshot.messages_seen ?? 0, "message")} since {new Date(state.started_ms).toLocaleTimeString()}.
          {" "}The newest 20 messages per topic are kept.
        </p>
      )}
      {error && <p className="err mq-error">{error}</p>}
      <div className="mq-split">
        <div className="mq-tree" role="tree" aria-label="Topics">
          {!topics.length && <p className="empty">{snap ? (q ? "No topic matches." : "No messages yet. A quiet broker shows nothing until something publishes.") : <Spinner />}</p>}
          {root.children.map((b) => <TopicNode key={b.path} b={b} depth={0} sel={sel} onSel={setSel} />)}
        </div>
        <div className="mq-detail">
          {picked ? <TopicDetail t={picked} /> : <p className="empty">Pick a topic to see its messages.</p>}
          <Publish shell={shell} initial={picked?.topic ?? ""} />
        </div>
      </div>
    </div>
  );
}

function TopicNode({ b, depth, sel, onSel }: { b: Branch; depth: number; sel: string | null; onSel: (t: string) => void }) {
  const [open, setOpen] = useState(depth < 2);
  const last = b.topic?.messages[0];
  return (
    <>
      <div role="treeitem" aria-selected={sel === b.path} aria-expanded={b.children.length ? open : undefined}
           className={cx("mq-node", sel === b.path && "sel")} style={{ paddingLeft: 8 + depth * 14 }}
           onClick={() => { if (b.topic) onSel(b.path); if (b.children.length) setOpen(!open); }}>
        <span className="mq-caret">{b.children.length ? (open ? "▾" : "▸") : ""}</span>
        <span className="mono">{b.name}</span>
        {b.topic && last && <span className="mq-preview mono dim">{(last.text ?? last.hex ?? "").slice(0, 60)}</span>}
        <span className="grow" />
        <span className="dim small">{b.count}</span>
      </div>
      {open && b.children.map((c) => <TopicNode key={c.path} b={c} depth={depth + 1} sel={sel} onSel={onSel} />)}
    </>
  );
}

function TopicDetail({ t }: { t: MqttTopic }) {
  const m = t.messages[0];
  const body = m ? (m.json ?? m.text ?? m.hex ?? "") : "";
  return (
    <div className="mq-topic">
      <div className="mq-topic-head">
        <b className="mono">{t.topic}</b>
        <span className="grow" />
        <CopyButton text={t.topic} label="Copy topic" />
        {m && <CopyButton text={m.text ?? m.hex ?? ""} label="Copy payload" />}
      </div>
      <p className="hint flush">{plural(t.count, "message")} · last {ago(t.last_at_ms)}{m?.retained ? " · retained" : ""}{m ? ` · QoS ${m.qos} · ${m.size} bytes` : ""}{m?.truncated ? " · cut short" : ""}</p>
      {m && <pre className="mq-payload">{body}</pre>}
      {t.messages.length > 1 && (
        <>
          <h3 className="h">Earlier</h3>
          <table className="grid-table">
            <thead><tr><th>When</th><th>Payload</th></tr></thead>
            <tbody>
              {t.messages.slice(1).map((x, i) => (
                <tr key={i}><td className="nowrap dim">{new Date(x.at_ms).toLocaleTimeString()}</td><td className="mono small">{(x.text ?? x.hex ?? "").slice(0, 160)}</td></tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </div>
  );
}

function Publish({ shell, initial }: { shell: Shell; initial: string }) {
  const [topic, setTopic] = useState(initial);
  const [payload, setPayload] = useState("");
  const [retain, setRetain] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (initial) setTopic(initial); }, [initial]);
  const bad = !topic.trim() || /[+#]/.test(topic);
  const send = async () => {
    setBusy(true);
    try {
      const o = await shell.settle(api.mqttPublish(topic.trim(), payload, retain));
      if (o?.status === "applied") toast.success("Published", { description: topic });
    } catch (e) {
      toast.error(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="mq-pub">
      <h3 className="h">Publish</h3>
      <p className="hint flush">Sent once you approve it. A sent message can't be taken back; a retained one stays on the broker for every later subscriber until replaced.</p>
      <input className="mono" value={topic} onChange={(e) => setTopic(e.target.value)} placeholder="Topic" aria-label="Topic" />
      <textarea className="mono" rows={4} value={payload} onChange={(e) => setPayload(e.target.value)} placeholder="Message" aria-label="Message" />
      <div className="mq-pub-row">
        <label className="inline-switch"><Switch checked={retain} onCheckedChange={setRetain} label="Retain" />Retain</label>
        <span className="grow" />
        <Tip text={shell.writable ? "Propose it as a change to approve" : "This Director is read-only"}>
          <span><button className="act primary" disabled={!shell.writable || bad || busy} onClick={send}>{busy ? <Spinner /> : <Send size={13} strokeWidth={1.8} />}Publish…</button></span>
        </Tip>
      </div>
    </section>
  );
}
