import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { toast } from "sonner";
import App from "./App";
import { AppBoundary } from "./components/CrashReport";
import { api, errText } from "./api";
import { startAppearance } from "./lib/appearance";
import { startup } from "./lib/perf";

// Base first — everything after it overrides. Each of the rest belongs to one area of the app.
import "./styles/base.css";
import "./styles/shell.css";
import "./styles/dialogs.css";
import "./styles/panes.css";
import "./styles/diff.css";
import "./styles/approvals.css";
import "./styles/design.css";
import "./styles/programming.css";
import "./styles/tables.css";
import "./styles/network.css";
import "./styles/cameras.css";
import "./styles/system.css";
import "./styles/drivers.css";
import "./styles/agent.css";
import "./styles/settings.css";
import "./styles/connect.css";
import "./styles/control.css";
import "./styles/navigator.css";
import "./styles/touch.css";
import "./styles/sources.css";
import "./styles/remote.css";
import "./styles/reports.css";
import "./styles/tools.css";
import "./styles/palette.css";
import "./styles/agentbar.css";
// Last: the shared motion tokens and where the shell uses them override older one-off animations.
import "./styles/motion.css";

// Suppress the webview's built-in context menu (Reload, Inspect Element, Back/Forward…) so the
// app feels native. The app's own right-click menus (components/ContextMenu) open from their own
// handlers and still work — preventing the default menu doesn't stop them.
document.addEventListener("contextmenu", (e) => e.preventDefault());

// Links (release notes, the assistant's replies) open in the default browser: followed in place
// they'd replace the app with a web page there's no way back from. Other hrefs don't navigate.
document.addEventListener("click", (e) => {
  const a = e.target instanceof Element ? e.target.closest<HTMLAnchorElement>("a[href]") : null;
  if (!a || e.defaultPrevented) return;
  e.preventDefault();
  // The written href: a relative one resolves against the app's own origin, which isn't a site.
  if (/^(https?|mailto):/i.test(a.getAttribute("href") ?? "")) {
    void api.openUrl(a.href).catch((err) => toast.error("Couldn't open the link", { description: errText(err) }));
  }
});

// Timed from the page's time origin until the first screen past the boot screen has its data.
startup();

// The saved mode, accent and density, before anything renders.
startAppearance();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <AppBoundary>
      <App />
    </AppBoundary>
  </StrictMode>,
);
