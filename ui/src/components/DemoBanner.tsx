/** The strip under the tabs while the demo house is open: what it is, and the way out. */

import { House, LogOut } from "lucide-react";
import { useState } from "react";
import { Spinner } from "./controls";

export function DemoBanner({ onLeave }: { onLeave: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  return (
    <div className="demo-banner" role="status">
      <House size={14} strokeWidth={1.8} />
      <b>Demo house</b>
      <span className="grow">
        You're trying openComposer on a sample house. Changes, the agent and MCP all work here, and
        stay here: nothing reaches a controller, and leaving drops them.
      </span>
      <button className="act small" disabled={busy} onClick={() => { setBusy(true); void onLeave().finally(() => setBusy(false)); }}>
        {busy ? <Spinner /> : <LogOut size={13} strokeWidth={1.8} />}Leave demo
      </button>
    </div>
  );
}
