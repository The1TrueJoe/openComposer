import { Copy, FileText, FolderInput, Gamepad2, GitBranch, MousePointerClick, Pencil, Plus, RefreshCw, Repeat2, TextCursorInput, Trash2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { api, errText, type TreeNode } from "../../api";
import { ContextMenu, useContextMenu, type MenuItem } from "../../components/ContextMenu";
import { Tip, useDialog } from "../../components/Dialogs";
import { Grip, MainPane, Panes, SidePane } from "../../components/Panes";
import { Failure, Loading } from "../../components/shell";
import { chain, indexTree, ofKind, parentKindFor } from "../../lib/project";
import type { Shell } from "../../lib/shell";
import { copy, plural, useLoad } from "../../lib/ui";
import { DeviceControl } from "./DeviceControl";
import { Inspector, type ItemActions } from "./Inspector";
import { ItemsPane } from "./ItemsPane";
import { ProjectTree } from "./ProjectTree";
import { ProposalPlanDialog } from "./ProposalPlan";
import { RemoteControl, RemoteIcon } from "./RemoteControl";
import { RenameMany } from "./RenameMany";
import { CopySettings } from "./CopySettings";
import { SwapWizard } from "./SwapWizard";
import { RepointDialog } from "./RepointDialog";
import { TabletIcon, TouchScreen } from "./TouchScreen";

/** Composer's System Design: the project tree, the selected item, and adding devices — plus
 *  the ask bar, which talks to the agent about whatever is selected. Every change made here
 *  is a proposal: it shows as an approval card before it happens. */
export function DesignPage({ shell }: { shell: Shell }) {
  const tree = useLoad(() => api.tree(), [shell.rev, shell.director?.id]);
  // The app holds the selection, so an assistant can move it and it outlives this page.
  const { selected: sel, select: setSel } = shell;
  // Bumped to put the cursor in the driver search ("Add device" on a room).
  const [findDriver, setFindDriver] = useState(0);
  // The device whose control panel is open.
  const [control, setControl] = useState<number | null>(null);
  // The room whose virtual remote is open.
  const [remote, setRemote] = useState<number | null>(null);
  const [touch, setTouch] = useState<number | null>(null);
  // The device the swap wizard is replacing.
  const [swap, setSwap] = useState<number | null>(null);
  const [repoint, setRepoint] = useState<number | null>(null);
  const [renaming, setRenaming] = useState<{ room: number | null } | null>(null);
  const [copyFrom, setCopyFrom] = useState<number | null>(null);
  const [proposal, setProposal] = useState(false);
  const menu = useContextMenu<TreeNode>();
  const { ask, confirm, choose } = useDialog();
  const idx = useMemo(() => indexTree(tree.data?.tree ?? null), [tree.data]);

  const selected = sel != null ? idx.get(sel)?.node ?? null : null;
  // The room the selection is in: where "Add to room…" goes unless you pick another.
  const room = useMemo(() => {
    if (sel == null) return null;
    const r = chain(idx, sel).reverse().find((n) => n.kind === "room");
    return r ? { id: r.id, name: r.name } : null;
  }, [idx, sel]);
  const rooms = useMemo(() => ofKind(idx, "room").map((r) => ({ id: r.node.id, name: r.node.name, location: r.location })), [idx]);

  // What the selection is, for the context the app reports and the ask bar sends.
  const focus = useMemo(() => {
    if (!selected) return null;
    const path = chain(idx, selected.id).slice(1).map((n) => n.name).join(" › ");
    return { id: selected.id, name: selected.name, kind: selected.kind, path };
  }, [idx, selected]);
  const { reportFocus } = shell;
  const focusKey = focus && `${focus.id}|${focus.name}|${focus.kind}|${focus.path}`;
  // Keyed on the text, not the object: a refetched tree with the same item isn't news.
  useEffect(() => reportFocus(focus), [focusKey, reportFocus]);

  const actions: ItemActions = useMemo(() => ({
    rename: async (id, name) => {
      const to = await ask({ title: `Rename “${name}”`, initial: name, confirmLabel: "Propose rename" });
      // A device's name lives on its proxy when it has just one.
      if (to && to !== name) await shell.propose([{ op: "rename_item", id: idx.get(id)?.node.proxy ?? id, name: to }]);
    },
    remove: async (id, name, kind) => {
      const inside = countBelow(idx.get(id)?.node);
      const ok = await confirm({
        title: `Remove ${kind} “${name}”?`,
        description: kind === "agent"
          ? "Its events, and programming on them, go with it; lines elsewhere that use it stop working. You'll see the full diff before anything changes."
          : `${inside ? `${plural(inside, "item")} inside go with it, and so do its connections. ` : "Its connections go with it. "}You'll see the full diff before anything changes.`,
        confirmLabel: "Remove", danger: true,
      });
      if (ok) await shell.propose([{ op: "remove_item", id }]);
    },
    move: async (id, name, kind) => {
      const want = parentKindFor(kind);
      if (!want) return;
      const current = idx.get(id)?.parent;
      const targets = ofKind(idx, want).filter((t) => t.node.id !== current);
      const to = await choose({
        title: `Move “${name}” to…`,
        options: targets.map((t) => ({ id: String(t.node.id), label: t.node.name, detail: t.location })),
      });
      if (to) await shell.propose([{ op: "move_item", id, parent: Number(to), before: null }]);
    },
    addRoom: async (floor) => {
      const name = await ask({ title: `New room on “${idx.get(floor)?.node.name}”`, placeholder: "Room name", confirmLabel: "Propose room" });
      if (name) await shell.propose([{ op: "add_room", floor, name }]);
    },
    addDevice: (r) => {
      setSel(r);
      setFindDriver((n) => n + 1);
    },
    control: (id) => setControl(id),
    remote: (id) => setRemote(id),
    touch: (id) => setTouch(id),
    copySettings: (id) => setCopyFrom(id),
  }), [ask, confirm, choose, idx, shell, setSel]);

  // Control4's built-in agents the project doesn't have yet; one of each.
  const addAgent = async () => {
    try {
      const { agents } = await api.agentCatalog();
      const missing = agents.filter((a) => a.id == null);
      if (!missing.length) { toast.info("The project has every agent openComposer knows."); return; }
      const kind = await choose({ title: "Add an agent", description: "Control4's built-in agents this project doesn't have yet.",
        options: missing.map((a) => ({ id: a.kind, label: a.title, detail: a.driver })) });
      const pick = missing.find((a) => a.kind === kind);
      if (pick) await shell.propose([{ op: "add_agent", kind: pick.kind, name: pick.title }], `Add the ${pick.title} agent.`);
    } catch (e) {
      toast.error(errText(e));
    }
  };

  // Composer's Clear Project: on an approval card, with a restore point.
  const clearProject = async () => {
    const ok = await confirm({
      title: `Clear the whole project on ${shell.director?.name ?? "the Director"}?`,
      description: "Every room, device, connection and line of programming goes; the agents stay, empty. You'll review it on an approval card first, and a restore point is saved before anything is written.",
      confirmLabel: "Propose", danger: true,
    });
    if (!ok) return;
    try {
      const o = await api.clearProject();
      if (o.status === "applied") toast.success("Project cleared");
      else toast.message(o.message);
    } catch (e) {
      toast.error(errText(e));
    }
  };

  const menuItems = (n: TreeNode): MenuItem[] => {
    const w = shell.writable;
    const items: MenuItem[] = [];
    if (n.kind === "device" || n.kind === "proxy" || n.kind === "room") {
      items.push({ label: n.kind === "room" ? "Room controls…" : "Control…", icon: <Gamepad2 size={14} strokeWidth={1.8} />, onSelect: () => setControl(n.id) });
      if (n.kind === "room") items.push({ label: "Remote…", icon: <RemoteIcon size={14} strokeWidth={1.8} />, onSelect: () => setRemote(n.id) });
      if (n.kind === "room") items.push({ label: "Touch screen…", icon: <TabletIcon size={14} />, onSelect: () => setTouch(n.id) });
      items.push({ divider: true });
    }
    if (n.kind === "project") items.push(
      { label: "Add agent…", icon: <Plus size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => void addAgent() },
      { label: "Plan from a proposal…", icon: <FileText size={14} strokeWidth={1.8} />, onSelect: () => setProposal(true) },
      { divider: true },
    );
    if (n.kind === "floor") items.push({ label: "Add room…", icon: <Plus size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => actions.addRoom(n.id) });
    if (n.kind === "room") items.push({ label: "Add device…", icon: <Plus size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => actions.addDevice(n.id) });
    if (n.kind !== "project") {
      items.push({ label: "Rename…", icon: <Pencil size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => actions.rename(n.id, n.name) });
      if (n.kind === "room" || n.kind === "device") {
        const roomId = n.kind === "room" ? n.id : chain(idx, n.id).reverse().find((x) => x.kind === "room")?.id ?? null;
        items.push({ label: n.kind === "room" ? "Rename its devices…" : "Rename many…", icon: <TextCursorInput size={14} strokeWidth={1.8} />, disabled: !w,
          onSelect: () => setRenaming({ room: roomId }) });
      }
      if (n.kind === "device") items.push({ label: "Copy settings to…", icon: <Copy size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => setCopyFrom(n.id) });
      if (n.kind === "device") items.push({ label: "Swap driver…", icon: <Repeat2 size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => setSwap(n.id) });
      if (n.kind === "device" || n.kind === "proxy") items.push({ label: "Re-point programming…", icon: <GitBranch size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => setRepoint(n.id) });
      if (parentKindFor(n.kind)) items.push({ label: "Move to…", icon: <FolderInput size={14} strokeWidth={1.8} />, disabled: !w, onSelect: () => actions.move(n.id, n.name, n.kind) });
    }
    items.push({ divider: true }, { label: `Copy id (#${n.id})`, icon: <Copy size={14} strokeWidth={1.8} />, onSelect: () => void copy(String(n.id)) });
    if (n.kind === "project") items.push({ divider: true }, { label: "Clear project…", icon: <Trash2 size={14} strokeWidth={1.8} />, danger: true, disabled: !w, onSelect: () => void clearProject() });
    if (n.kind !== "project" && n.kind !== "proxy") {
      items.push({ divider: true }, { label: "Remove…", icon: <Trash2 size={14} strokeWidth={1.8} />, danger: true, disabled: !w, onSelect: () => actions.remove(n.id, n.name, n.kind) });
    }
    return items;
  };

  const treeBody = tree.data?.tree
    ? <ProjectTree root={tree.data.tree} sel={sel} onSelect={setSel} onMenu={menu.show} onControl={setControl} />
    : tree.error ? <Failure error={tree.error} retry={tree.reload} /> : <Loading what="Reading the project" />;

  // The path to the selection, as one bar level with the panes' heads.
  const trail = sel != null ? chain(idx, sel) : [];

  return (
    <>
      <Panes id="design">
        <SidePane id="tree" side="left" title={tree.data?.project ?? "Project"} defaultSize={280}
                  actions={<>
                    <Tip text="Plan from a proposal PDF"><button className="icon-btn" aria-label="Plan from a proposal" onClick={() => setProposal(true)}>
                      <FileText size={13} strokeWidth={1.8} /></button></Tip>
                    <Tip text="Re-read the project"><button className="icon-btn" aria-label="Refresh" onClick={tree.reload}>
                      <RefreshCw size={13} strokeWidth={1.8} className={tree.loading ? "spinning" : ""} /></button></Tip>
                  </>}>
          {treeBody}
        </SidePane>
        <Grip />
        <MainPane id="inspector">
          <div className="design-main">
            <nav className="crumbs" aria-label="Location">
              {trail.length > 1
                ? trail.slice(0, -1).map((n, i, a) => (
                    <span key={n.id} className="crumb">
                      <button className="link" onClick={() => setSel(n.id)}>{n.name}</button>
                      {i < a.length - 1 && <span className="sep">›</span>}
                    </span>))
                : <span className="dim">{tree.data?.project ?? "Project"}</span>}
            </nav>
            {selected
              ? <Inspector id={selected.id} shell={shell} onSelect={setSel} actions={actions} />
              : <div className="placeholder"><MousePointerClick size={22} strokeWidth={1.5} /><p>Select a room, device or agent to see its properties, connections and programming. Double-click a device or room to control it.</p></div>}
          </div>
        </MainPane>
        <Grip />
        <SidePane id="catalog" side="right" title="Items" defaultSize={340}>
          <ItemsPane shell={shell} idx={idx} sel={sel} room={room} rooms={rooms} focus={findDriver} onAdded={setSel} />
        </SidePane>
      </Panes>
      {menu.open && <ContextMenu x={menu.open.x} y={menu.open.y} items={menuItems(menu.open.target)} onClose={menu.close} />}
      <DeviceControl id={control} shell={shell} onClose={() => setControl(null)} />
      <RemoteControl room={remote} shell={shell} onClose={() => setRemote(null)} />
      <TouchScreen room={touch} shell={shell} onClose={() => setTouch(null)} />
      {proposal && <ProposalPlanDialog shell={shell} project={tree.data?.project ?? "this project"} onClose={() => { setProposal(false); tree.reload(); }} />}
      {repoint != null && <RepointDialog shell={shell} device={{ id: repoint, name: idx.get(repoint)?.node.name ?? `#${repoint}` }}
                                         onClose={() => setRepoint(null)} />}
      {renaming && <RenameMany shell={shell} idx={idx} room={renaming.room} picked={[]} onClose={() => setRenaming(null)} />}
      {copyFrom != null && <CopySettings shell={shell} idx={idx} from={copyFrom} onClose={() => setCopyFrom(null)} />}
      {swap != null && (() => {
        const roomNode = chain(idx, swap).reverse().find((x) => x.kind === "room");
        const siblings = roomNode ? (idx.get(roomNode.id)?.node.children ?? []).filter((c) => c.kind === "device" && c.id !== swap).map((c) => ({ id: c.id, name: c.name })) : [];
        return <SwapWizard shell={shell} onClose={() => setSwap(null)}
                           device={{ id: swap, name: idx.get(swap)?.node.name ?? `#${swap}`, room: roomNode ? { id: roomNode.id, name: roomNode.name } : null, siblings }} />;
      })()}
    </>
  );
}

function countBelow(n: TreeNode | undefined): number {
  return n ? n.children.reduce((sum, c) => sum + 1 + countBelow(c), 0) : 0;
}
