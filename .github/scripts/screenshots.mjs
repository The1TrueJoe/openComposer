// Screenshots of the UI on its built-in fixture data (the browser build runs on ui/src/lib/mock.ts),
// each framed in a macOS window, in light and dark, plus a 1280x640 social card.
//   node .github/scripts/screenshots.mjs <url of a served ui/dist> <out dir>
// Needs the `playwright` package and its Chromium (see .github/workflows/screenshots.yml).

import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { chromium } from "playwright";

const [base = "http://localhost:4173/", out = "shots"] = process.argv.slice(2);
const W = 1440, H = 900;

/** Each page to capture: how to get there from the open project. A shot whose page isn't in
 *  this build (a tab that doesn't exist yet) is skipped, not failed. */
const SHOTS = [
  { name: "home", go: async (p) => { await tab(p, "Home"); await p.locator(".home-head").waitFor({ timeout: 20_000 }); await p.locator(".home-wait").waitFor({ state: "hidden", timeout: 20_000 }).catch(() => {}); } },
  { name: "design", go: async (p) => { await tab(p, "Design"); await p.getByRole("treeitem", { name: /Living TV/ }).first().click(); await p.getByRole("tab", { name: /^Properties$/ }).or(p.getByRole("button", { name: /^Properties$/ })).first().click(); } },
  // The project itself selected: its location, owner and notes.
  { name: "project-settings", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem").first().click();
    await p.locator(".proj").first().waitFor({ timeout: 20_000 });
  }, optional: true },
  // Further down the same panel: the lighting defaults new dimmers and keypads get.
  { name: "lighting-defaults", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem").first().click();
    const part = p.locator(".ld-part").first();
    await part.waitFor({ timeout: 20_000 });
    await part.scrollIntoViewIfNeeded();
  }, optional: true },
  // Copy one dimmer's settings to another running the same driver.
  { name: "copy-settings", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /^Kitchen Lights/ }).first().click({ button: "right" });
    await p.getByRole("menuitem", { name: /Copy settings to/ }).click();
    const d = p.locator(".dlg.cs");
    await d.locator(".cs-pick input").first().waitFor({ timeout: 20_000 });
    await d.locator(".cs-target", { hasText: "Bedroom Lights" }).getByRole("checkbox").check();
    await d.locator(".cs-changes li").first().waitFor({ timeout: 20_000 });
  } },
  { name: "connections", go: (p) => connections(p, "Table") },
  { name: "connections-graph", go: async (p) => { await connections(p, "Graph"); await p.locator(".react-flow__node").first().waitFor({ timeout: 20_000 }); } },
  { name: "programming", go: (p) => tab(p, "Programming") },
  // An opened event with Run now and each line's run button, then the question Run now asks.
  { name: "programming-run", go: async (p) => {
    await tab(p, "Programming");
    await p.locator("button.prog-open", { hasText: "Button 2 Pressed" }).first().click({ timeout: 20_000 });
    await p.getByRole("button", { name: /Run now/ }).first().click({ timeout: 20_000 });
    await p.locator(".dlg").first().waitFor({ timeout: 10_000 });
  }, optional: true },
  { name: "repoint-programming", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Living TV/ }).first().click({ button: "right" });
    await p.getByRole("menuitem", { name: /^Re-point programming/ }).click();
    await p.locator(".repoint-table .repoint-row:not(.head)").first().waitFor({ timeout: 20_000 });
  }, optional: true },
  // Programming › Live events: what the house pushed, a pinned volume and an opened light change.
  { name: "programming-live", go: async (p) => {
    await tab(p, "Programming");
    await p.getByRole("tab", { name: /^Live events$/ }).click();
    await p.locator(".lf-row").first().waitFor({ timeout: 20_000 });
    const pin = p.locator(".lf-row", { hasText: "VOLUME_LEVEL" }).first().getByRole("button", { name: "Pin", exact: true });
    if (await pin.count()) await pin.click();
    await p.locator(".lf-row", { hasText: "LIGHT_LEVEL = 65" }).first().locator(".lf-main").click();
  }, after: (p) => p.getByRole("tab", { name: /^Editor$/ }).click(), optional: true },
  // An event's script as a flowchart, the sample's longest one.
  { name: "programming-chart", go: async (p) => {
    await tab(p, "Programming");
    // Start from the event list, whatever the shot before left open.
    const back = p.getByRole("button", { name: "All programming" });
    if (await back.count()) await back.first().click();
    await p.locator("button.prog-open", { hasText: "Button 2 Pressed" }).first().click({ timeout: 20_000 });
    await p.getByRole("radio", { name: /Chart/ }).click();
    await p.locator(".sc-step").first().waitFor({ timeout: 20_000 });
  }, after: async (p) => {
    await p.getByRole("radio", { name: /List/ }).click();
    await p.getByRole("button", { name: "All programming" }).first().click();
  } },
  // A lighting scene read from the lights as they are, before it's proposed.
  { name: "scene-from-room", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Advanced Lighting/ }).first().click();
    await p.getByRole("tab", { name: /Lighting/ }).first().click({ timeout: 20_000 });
    await p.getByRole("row", { name: /Kitchen Evening/ }).first().click({ timeout: 20_000 });
    await p.getByRole("button", { name: "Set it from the room as it is now" }).click();
    await p.locator(".ag-capture tbody tr").first().waitFor({ timeout: 20_000 });
  } },
  // Typing in an endpoint filter marks the free endpoint Enter would connect.
  { name: "connections-filter", go: async (p) => {
    // The matrix's Bar TV output has room for one more, so Enter has a free endpoint to join.
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Theater Matrix/ }).first().click();
    await p.getByRole("tab", { name: /^Connections$/ }).first().click();
    await p.getByRole("tab", { name: /^Table$/ }).first().click();
    await p.locator(".conn-top tr.pick", { hasText: "HDMI OUT 2" }).first().click({ timeout: 20_000 });
    const f = p.getByLabel("Filter endpoints");
    await f.waitFor({ timeout: 10_000 });
    await f.fill("in");
    await p.locator("tr.top-match").first().waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no free endpoint to mark"); });
  }, optional: true },
  // A new scheduled event starts switched off.
  { name: "scheduler-new", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Scheduler/ }).first().click();
    await p.getByRole("tab", { name: /Scheduler/ }).first().click({ timeout: 20_000 });
    await p.getByRole("button", { name: /Add event/ }).first().click({ timeout: 20_000 });
  } },
  // Right-click menus: a device in the tree (with its Open submenu), a programming line, a backup
  // and a text field. A build without a menu there still gets its shot, as the "before".
  { name: "menu-tree", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Living TV/ }).first().click({ button: "right" });
    await p.locator(".ctx").first().waitFor({ timeout: 10_000 });
    const open = p.locator(".ctx").getByRole("menuitem", { name: /^Open/ });
    if (await open.count()) { await open.first().hover(); await p.locator(".ctx.ctx-sub").waitFor({ timeout: 5_000 }).catch(() => {}); }
    await p.waitForTimeout(300);
  }, after: (p) => p.keyboard.press("Escape") },
  { name: "menu-script", go: async (p) => {
    await tab(p, "Programming");
    await p.locator("button.prog-open", { hasText: "Button 2 Pressed" }).first().click({ timeout: 20_000 });
    await p.locator(".script .sl").nth(1).click({ button: "right", timeout: 20_000 });
    await p.locator(".ctx").first().waitFor({ timeout: 3_000 }).catch(() => {});
    await p.waitForTimeout(300);
  }, after: (p) => p.keyboard.press("Escape"), optional: true },
  { name: "menu-backup", go: async (p) => {
    await tab(p, "Backups");
    await p.locator(".backup").first().click({ button: "right", position: { x: 60, y: 12 }, timeout: 20_000 });
    await p.locator(".ctx").first().waitFor({ timeout: 3_000 }).catch(() => {});
    await p.waitForTimeout(300);
  }, after: (p) => p.keyboard.press("Escape"), optional: true },
  { name: "menu-field", go: async (p) => {
    await tab(p, "Design");
    const box = p.getByRole("textbox", { name: /^Ask the agent/ });
    await box.waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no agent bar"); });
    await box.fill("Why does the Living TV have no sound?");
    await box.selectText();
    await box.click({ button: "right" });
    await p.locator(".ctx").first().waitFor({ timeout: 3_000 }).catch(() => {});
    await p.waitForTimeout(300);
  }, after: async (p) => { await p.keyboard.press("Escape"); await p.getByRole("textbox", { name: /^Ask the agent/ }).fill(""); await p.keyboard.press("Escape"); }, optional: true },
  // Rename many: the Theater's devices with the room's name taken off, old and new side by side.
  { name: "rename-many", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /^Theater/ }).first().click({ button: "right" });
    await p.getByRole("menuitem", { name: /Rename its devices/ }).click();
    await p.getByRole("radio", { name: /Remove the room's name/ }).click();
    await p.locator(".dlg.rn tbody tr").first().waitFor({ timeout: 20_000 });
  } },
  // Drivers: a project with its build output, the test bench on its device, the new-driver dialog.
  { name: "drivers", go: async (p) => { await pageTab(p, "Drivers", "My drivers"); await p.waitForTimeout(1500); }, optional: true },
  { name: "drivers-build", go: async (p) => { await pageTab(p, "Drivers", "Develop"); await p.locator(".dd-log").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "drivers-bench", go: async (p) => { await pageTab(p, "Drivers", "Develop"); await p.getByRole("tab", { name: /^Test bench$/ }).click(); await p.locator(".dd-feed li").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "drivers-new", go: async (p) => {
    await pageTab(p, "Drivers", "Develop");
    await p.getByRole("button", { name: /^New driver/ }).first().click();
    const d = p.locator(".dd-new");
    await d.getByPlaceholder("Where the project folder goes").fill("/Users/you/Drivers");
    await d.getByPlaceholder("control4-acme-shades").fill("control4-acme-shades");
    await d.getByPlaceholder("Your GitHub user or organisation").fill("you");
    await d.getByPlaceholder("Optional").fill("Acme motorised shades over their local API");
    await d.getByRole("button", { name: /^Next$/ }).click();
    await d.locator(".snippet").waitFor({ timeout: 10_000 });
  }, optional: true },
  { name: "cameras", go: async (p) => { await tab(p, "Cameras"); await p.locator(".cams-tile").first().click(); await p.locator(".cams-check li").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "drivers-library", go: async (p) => { await pageTab(p, "Drivers", "Library"); await p.locator(".dl-lib tbody tr").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "network", go: (p) => tab(p, "Network") },
  { name: "system", go: (p) => tab(p, "System"), optional: true },
  { name: "system-update", go: (p) => systemTab(p, "System update"), optional: true },
  { name: "system-services", go: async (p) => { await systemTab(p, "Services"); await p.locator(".sys-svc").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "system-files", go: (p) => systemFiles(p), optional: true },
  { name: "system-terminal", go: (p) => systemTerminal(p), optional: true },
  { name: "network-scan", go: async (p) => { await tab(p, "Network"); await p.getByRole("tab", { name: /^Network scan$/ }).click(); await p.getByRole("button", { name: /^Scan$/ }).click(); await p.locator(".ns-table").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "network-speed", go: async (p) => { await tab(p, "Network"); await p.getByRole("tab", { name: /^Speed test$/ }).click(); await p.locator(".st-table").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "network-wifi", go: async (p) => { await tab(p, "Network"); await p.getByRole("tab", { name: /^Wi-Fi$/ }).click(); await p.locator(".wf-chart").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "network-terminal", go: async (p) => { await tab(p, "Network"); await p.getByRole("tab", { name: /^Terminal$/ }).click(); await p.locator(".lt-connect").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "network-mqtt", go: async (p) => { await tab(p, "Network"); await p.getByRole("tab", { name: /^MQTT$/ }).click(); await p.locator(".mq-node", { hasText: /^▸living-room/ }).first().click(); await p.locator(".mq-node", { hasText: /^media/ }).first().click(); await p.locator(".mq-payload").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "system-doctor", go: async (p) => { await tab(p, "System"); await p.getByRole("tab", { name: /^Doctor$/ }).click(); await p.locator(".doc-list").waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "system-project-check", go: async (p) => { await tab(p, "System"); await p.getByRole("tab", { name: /^Project check$/ }).click(); await p.locator(".hc-findings").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "doctor-memory", go: async (p) => {
    await tab(p, "System");
    await p.getByRole("tab", { name: /^Doctor$/ }).click();
    await p.getByRole("button", { name: /^Analyze driver memory$/ }).click();
    const c = p.locator(".dm-chart").first();
    await c.waitFor({ timeout: 20_000 });
    await p.locator(".dm-head").first().evaluate((el) => el.scrollIntoView({ block: "start" }));
  }, optional: true },
  // Backups: the newest backup against the live project. Drivers › Updates: the updates batch.
  { name: "backups-compare", go: async (p) => { await tab(p, "Backups"); await p.getByRole("button", { name: /Compare with live/ }).first().click(); await p.locator(".compare-head").first().waitFor({ timeout: 20_000 }); }, optional: true },
  { name: "driver-updates", go: async (p) => { await pageTab(p, "Drivers", "Updates"); await p.getByRole("button", { name: /^Update all/ }).first().waitFor({ timeout: 20_000 }); }, optional: true },
  // A proposal PDF read into a draft plan (the mock picks a sample file).
  { name: "proposal-plan", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("button", { name: /^Plan from a proposal$/ }).first().click();
    await p.getByRole("button", { name: /^Choose a PDF/ }).click();
    await p.locator(".pp-rooms .pp-room").first().waitFor({ timeout: 20_000 });
  }, optional: true },
  { name: "agent", go: (p) => tab(p, "Agent") },
  // The agent bar grown into a conversation about the selected TV, then running a command.
  { name: "agent-bar", go: async (p) => {
    await SHOTS.find((s) => s.name === "design").go(p);
    const box = p.getByRole("textbox", { name: /^Ask the agent/ });
    await box.waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no agent bar"); });
    await box.click();
    await box.fill("Why does the Living TV have no sound?");
    await box.press("Enter");
    await p.locator(".ab-scroll .msg.assistant").first().waitFor({ timeout: 20_000 });
    await p.waitForTimeout(600);
  }, after: (p) => p.keyboard.press("Escape"), optional: true },
  { name: "agent-bar-commands", go: async (p) => {
    await tab(p, "Network");
    const box = p.getByRole("textbox", { name: /^Ask the agent/ });
    await box.waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no agent bar"); });
    await box.click();
    await box.fill(">back");
    await p.locator(".ab-cmd").first().waitFor({ timeout: 10_000 });
    await p.waitForTimeout(400);
  }, after: async (p) => { await p.getByRole("textbox", { name: /^Ask the agent/ }).fill(""); await p.keyboard.press("Escape"); }, optional: true },
  // The palette: a search across the project, and the last row that hands a question to the bar.
  { name: "palette", go: async (p) => {
    await tab(p, "Design");
    const open = p.getByRole("button", { name: /^Search and commands$/ });
    if (!(await open.count())) throw new Skip("no command palette");
    await open.click();
    await p.keyboard.type("living");
    await p.locator(".palette-item").nth(2).waitFor({ timeout: 20_000 });
    await p.waitForTimeout(500);
  }, after: (p) => p.keyboard.press("Escape"), optional: true },
  { name: "palette-ask", go: async (p) => {
    await tab(p, "Design");
    const open = p.getByRole("button", { name: /^Search and commands$/ });
    if (!(await open.count())) throw new Skip("no command palette");
    await open.click();
    await p.keyboard.type("why is the den dark at night");
    await p.locator(".palette-ask").waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no Ask row"); });
    await p.waitForTimeout(500);
  }, after: (p) => p.keyboard.press("Escape"), optional: true },
  { name: "reports", go: (p) => tab(p, "Reports"), optional: true },
  { name: "history", go: (p) => pageTab(p, "History", "Changes"), optional: true },
  { name: "history-calls", go: (p) => pageTab(p, "History", "Tool calls"), optional: true },
  { name: "backups", go: (p) => tab(p, "Backups"), optional: true },
  { name: "reports-media-grid", go: async (p) => { await tab(p, "Reports"); await p.getByRole("option", { name: /^Media grid/ }).click(); await p.locator(".mg td .mg-mark").first().waitFor({ timeout: 20_000 }); await p.locator(".mg td .mg-mark.plays").first().hover(); }, optional: true },
  { name: "approvals", go: async (p) => { await tab(p, "Design"); await p.getByRole("button", { name: /approvals/i }).first().click(); } },
  { name: "settings-appearance", go: async (p) => { await settingsSection(p, "Appearance"); }, optional: true },
  { name: "settings-service-status", go: async (p) => { await settingsSection(p, "Snap One status"); await p.locator("#service-status .service-summary").waitFor({ timeout: 10_000 }); }, optional: true },
  { name: "settings-takeover", go: async (p) => { await settingsSection(p, "Takeover"); await p.locator("#takeover").getByRole("button", { name: /^Fix$/ }).waitFor({ timeout: 20_000 }); }, optional: true },
  // The design shot again with another accent, then back to the built-in blue.
  { name: "accent", go: async (p) => { await accent(p, "Teal"); await SHOTS.find((s) => s.name === "design").go(p); }, after: (p) => accent(p, "Blue"), optional: true },
  // A multi-zone amplifier's control panel: routes, output levels and input gains.
  { name: "control-amp", go: (p) => control(p, "Whole House Audio", ".amp-grid .rc-cell.on") },
  // Source content: the living room's streamer with its apps, its cable box with channel logos,
  // and the Theater matrix with each input's source.
  { name: "sources-apps", go: (p) => roomSource(p, /Living Streamer/), optional: true },
  { name: "sources-channels", go: (p) => roomSource(p, /Living Cable/), optional: true },
  // A tuner's channel list with a pasted lineup read back before it's proposed.
  { name: "channels-paste", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Living Receiver/ }).first().click();
    await p.getByRole("tab", { name: /^Channels$/ }).first().click();
    await p.getByRole("button", { name: /Paste list/ }).click({ timeout: 20_000 });
    await p.locator("#ch-paste").fill("88.5 KQED\n101.1 KISS FM\n98.5 The Sports Hub\n104.5, KFOG\nBig Band Hour");
  } },
  // Copying the stations another tuner has and this one doesn't.
  { name: "channels-copy", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Living Receiver/ }).first().click();
    await p.getByRole("tab", { name: /^Channels$/ }).first().click();
    await p.getByRole("button", { name: /Copy from/ }).click({ timeout: 20_000 });
    await p.locator(".ch-paste tbody tr").first().waitFor({ timeout: 20_000 });
  } },
  { name: "sources-matrix", go: async (p) => {
    await control(p, "Theater Matrix", ".rc-matrix");
    await p.locator(".rc-matrix .rc-port-art img").first().waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no source artwork on the matrix"); });
  }, optional: true },
  // The living room's touch screen, in Practice.
  { name: "touch-screen", go: async (p) => {
    await tab(p, "Design");
    await p.getByRole("treeitem", { name: /Living Room/ }).first().click();
    await p.getByRole("button", { name: /^Touch screen$/ }).first().click();
    await p.locator(".ts-stage").first().waitFor({ timeout: 20_000 });
    await p.waitForTimeout(1500);
  }, optional: true },
  { name: "remote", go: (p) => remote(p, "SR-260", true) },
  // The other remotes, light only: the SR-250's text screen and the Halo's and Neeo's navigator.
  { name: "remote-sr250", go: (p) => remote(p, "SR-250", true), only: "light" },
  { name: "remote-halo", go: (p) => remote(p, "Halo"), only: "light" },
  { name: "remote-neeo", go: (p) => remote(p, "Neeo Remote"), only: "light" },
];

/** A device's control panel, opened from Design once its live state is in. */
async function control(p, device, ready) {
  await tab(p, "Design");
  await p.getByRole("treeitem", { name: new RegExp(device) }).first().click();
  await p.locator(".insp-acts button", { hasText: /^Control$/ }).first().click();
  await p.locator(ready).first().waitFor({ timeout: 20_000 });
}

/** A remote for the living room; on an SR remote, Watch pressed so its screen lists the sources. */
async function remote(p, model, watch = false) {
  await tab(p, "Design");
  await p.getByRole("treeitem", { name: /Living Room/ }).first().click();
  await p.locator(".insp-acts button", { hasText: /^Remote$/ }).first().click();
  await p.locator(".rm-body").first().waitFor({ timeout: 20_000 });
  await p.getByRole("tab", { name: new RegExp(`^${model}`) }).first().click();
  // The room's lists come in a moment after the dialog opens.
  await p.waitForTimeout(1500);
  if (watch) {
    await p.locator(".rm-body .rm-key", { hasText: /^WATCH$/ }).first().click();
    await p.locator(".rm-display-list li:not(.none)").first().waitFor({ timeout: 10_000 });
  } else {
    await p.locator(".rm-touch .nav-tile").first().waitFor({ timeout: 10_000 });
  }
}

/** The living room's controls with Watch open and a source's apps or channels showing. */
async function roomSource(p, source) {
  await control(p, "Living Room", ".rc-nav");
  await p.locator(".rc-nav .nav-tile", { hasText: /^Watch$/ }).first().click({ timeout: 20_000 });
  await p.locator(".rc-nav .nav-item", { hasText: source }).first().click({ timeout: 10_000 });
  await p.locator(".rc-nav .nav-chip").first().waitFor({ timeout: 10_000 }).catch(() => { throw new Skip("no source content view"); });
  await p.locator(".rc-nav .nav-chip-art img").first().waitFor({ timeout: 10_000 });
}

/** A System sub-tab (Overview, Files, Terminal…), once the page has read the controller. */
async function systemTab(p, label) {
  await tab(p, "System");
  const b = p.getByRole("tab", { name: new RegExp(`^${label}$`) });
  await b.first().waitFor({ timeout: 20_000 }).catch(() => { throw new Skip(`no System ${label} tab`); });
  await b.first().click();
}

/** System › Files in /etc with a text file open. */
async function systemFiles(p) {
  await systemTab(p, "Files");
  await p.locator(".sys-file-row", { hasText: /^etc/ }).first().click();
  await p.locator(".sys-file-row", { hasText: /^hosts/ }).first().click();
  await p.locator(".sys-file-text").first().waitFor({ timeout: 10_000 });
}

/** System › Terminal after a few commands (the mock shell answers them). */
async function systemTerminal(p) {
  await systemTab(p, "Terminal");
  const open = p.getByRole("button", { name: /^Open the shell$/ });
  await open.waitFor({ timeout: 5_000 }).then(() => open.click(), () => {});
  await p.locator(".sys-term-banner.live").first().waitFor({ timeout: 10_000 });
  await p.waitForTimeout(400);
  for (const c of ["uname -a", "uptime", "ls /", "cat /etc/hosts"]) {
    await p.keyboard.type(c);
    await p.keyboard.press("Enter");
    await p.waitForTimeout(150);
  }
}

/** Pick an accent preset in Settings > Appearance. */
async function accent(p, name) {
  await settingsSection(p, "Appearance");
  const swatch = p.getByRole("radio", { name });
  if (!(await swatch.count())) throw new Skip("no Appearance settings");
  await swatch.click();
}

/** The receiver sits in the middle of the living room's AV, so its connections fill both views. */
async function connections(p, view) {
  await tab(p, "Design");
  await p.getByRole("treeitem", { name: /Living Receiver/ }).first().click();
  await p.getByRole("tab", { name: /^Connections$/ }).first().click();
  await p.getByRole("tab", { name: new RegExp(`^${view}$`) }).first().click();
}

/** A page's button in the rail on the left. */
function railButton(p, label) {
  return p.locator(`.side-nav-item[aria-label="${label}"]`);
}

async function tab(p, label) {
  const b = railButton(p, label);
  if (!(await b.count())) throw new Skip(`no ${label} page`);
  await b.click();
}

/** One of a page's tabs, after opening the page. */
async function pageTab(p, page, label) {
  await tab(p, page);
  const b = p.getByRole("tab", { name: new RegExp(`^${label}$`) }).first();
  await b.waitFor({ timeout: 20_000 }).catch(() => { throw new Skip(`no ${page} ${label} tab`); });
  await b.click();
}

/** A section of Settings, from its list on the left. */
async function settingsSection(p, label) {
  await tab(p, "Settings");
  const b = p.locator(".settings-nav-item", { hasText: new RegExp(`^${label}$`) }).first();
  await b.waitFor({ timeout: 10_000 }).catch(() => { throw new Skip(`no Settings ${label} section`); });
  await b.click();
}
class Skip extends Error {}

/** Let the page settle: fonts, lazy pages, spinners, charts that need a couple of samples. */
async function settle(p, ms = 1200) {
  await p.waitForLoadState("networkidle").catch(() => {});
  await p.evaluate(() => document.fonts.ready);
  await p.waitForTimeout(ms);
  await p.mouse.move(W - 2, H - 2);
}

const CALM = `
  *, *::before, *::after { transition: none !important; animation-duration: 0s !important; caret-color: transparent !important; }
  [data-sonner-toaster], [data-mock-notice] { display: none !important; }
`;

async function frame(browser, png, dark, title = "openComposer") {
  const page = await browser.newPage({ viewport: { width: W + 160, height: H + 200 }, deviceScaleFactor: 2 });
  const bar = dark ? "#2c2c30" : "#e9e9eb";
  const ink = dark ? "#c9c9cf" : "#4a4a50";
  const edge = dark ? "rgba(255,255,255,.10)" : "rgba(0,0,0,.14)";
  await page.setContent(`<!doctype html><html><body style="margin:0;background:transparent">
    <div id="w" style="display:inline-block;padding:56px 80px 104px">
      <div style="border-radius:12px;overflow:hidden;box-shadow:0 0 0 1px ${edge},0 28px 70px rgba(0,0,0,${dark ? ".55" : ".28"}),0 8px 22px rgba(0,0,0,.14)">
        <div style="height:38px;background:${bar};display:flex;align-items:center;position:relative;border-bottom:1px solid ${edge}">
          ${["#ff5f57", "#febc2e", "#28c840"].map((c, i) => `<span style="position:absolute;left:${16 + i * 20}px;width:12px;height:12px;border-radius:50%;background:${c};box-shadow:inset 0 0 0 .5px rgba(0,0,0,.18)"></span>`).join("")}
          <span style="margin:auto;font:600 13px -apple-system,BlinkMacSystemFont,'Segoe UI',Inter,sans-serif;color:${ink}">${title}</span>
        </div>
        <img src="data:image/png;base64,${png.toString("base64")}" style="display:block;width:${W}px;height:${H}px">
      </div>
    </div></body></html>`);
  await page.waitForLoadState("load");
  const shot = await page.locator("#w").screenshot({ omitBackground: true });
  await page.close();
  return shot;
}

/** The 1280x640 card for link previews and the repository's social preview: the icon, the
 *  name, one line, and the light design shot running off the right and bottom edges. */
async function social(browser, framed) {
  // The workflow runs a copy of this script from elsewhere, so the icon is found from the checkout.
  const icon = await readFile(join(process.env.GITHUB_WORKSPACE ?? ".", "app/icons/icon.svg"), "utf8").catch(() => "");
  const page = await browser.newPage({ viewport: { width: 1280, height: 640 }, deviceScaleFactor: 1 });
  await page.setContent(`<!doctype html><html><body style="margin:0">
    <div style="width:1280px;height:640px;overflow:hidden;position:relative;color:#e8e9ec;
                font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Inter,sans-serif;
                background:radial-gradient(760px 520px at 980px 400px,rgba(110,168,255,.22),transparent 70%),
                           radial-gradient(520px 360px at 140px 120px,rgba(90,209,142,.07),transparent 70%),#0f1013">
      <div style="position:absolute;inset:0;background-image:radial-gradient(rgba(255,255,255,.05) 1px,transparent 1px);background-size:22px 22px"></div>
      <div style="position:absolute;left:72px;top:206px;width:400px">
        <div style="width:80px;height:80px;margin-left:-7px">${icon.replace("<svg ", '<svg width="80" height="80" ')}</div>
        <div style="font-size:58px;font-weight:700;letter-spacing:-.025em;margin-top:22px">openComposer</div>
        <div style="font-size:26px;line-height:1.4;margin-top:14px;color:#a9aebb">Control4 programming on Mac, Windows and Linux.</div>
      </div>
      <img src="data:image/png;base64,${framed.toString("base64")}" style="position:absolute;left:470px;top:96px;width:1000px">
    </div></body></html>`);
  await page.waitForLoadState("load");
  const shot = await page.screenshot({ type: "png" });
  await page.close();
  return shot;
}

const browser = await chromium.launch();
await mkdir(out, { recursive: true });
const made = [];
const failed = [];
for (const scheme of ["light", "dark"]) {
  const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: scheme, reducedMotion: "reduce", locale: "en-US", timezoneId: "America/Denver" });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => console.error(`[${scheme}] page error: ${e.message}`));
  await page.goto(base);
  await page.addStyleTag({ content: CALM });
  const save = async (name) => {
    const raw = await page.screenshot({ type: "png" });
    const framed = await frame(browser, raw, scheme === "dark");
    await writeFile(join(out, `${name}-${scheme}.png`), framed);
    made.push(`${name}-${scheme}.png`);
    return framed;
  };
  // The connect screen: pick "On your network", wait for the found controllers, then open
  // the fixture project. A failure here leaves a picture of where it got stuck.
  try {
    await page.getByRole("button", { name: /On your network/ }).first().click({ timeout: 30_000 });
    await page.getByRole("button", { name: /^Open$/ }).first().waitFor({ timeout: 30_000 });
    await page.getByText(/Looking for controllers/).waitFor({ state: "hidden", timeout: 20_000 }).catch(() => {});
  } catch (e) {
    await page.screenshot({ path: join(out, `stuck-${scheme}.png`) });
    throw e;
  }
  await settle(page);
  await save("connect");
  await page.getByRole("button", { name: /^Open$/ }).first().click();
  await railButton(page, "Design").waitFor();
  for (const s of SHOTS) {
    if (s.only && s.only !== scheme) continue;
    try {
      await page.keyboard.press("Escape");
      await s.go(page);
      await settle(page, s.name === "system" ? 11_000 : 1500);
      const framed = await save(s.name);
      if (s.name === "design" && scheme === "light") await writeFile(join(out, "social.png"), await social(browser, framed));
      if (s.after) await s.after(page);
    } catch (e) {
      if (e instanceof Skip && s.optional) console.log(`skipped ${s.name}: ${e.message}`);
      else { console.error(`[${scheme}] ${s.name}: ${e.message}`); failed.push(`${s.name}-${scheme}`); }
    }
  }
  // Each report as it prints (Chromium's print path), to check the print layout before merging.
  if (scheme === "light" && (await railButton(page, "Reports").count())) {
    try {
      // The approvals drawer from the last shot would take the click.
      await page.keyboard.press("Escape");
      await page.waitForTimeout(500);
      await tab(page, "Reports");
      for (const [kind, heading] of [["Connections"], ["Programming"], ["Lighting"], ["System"], ["Home guide", "Your home guide"]]) {
        await page.getByRole("option", { name: new RegExp(`^${kind}`) }).click();
        await page.locator(".report-print h1", { hasText: heading ?? `${kind} report` }).waitFor({ state: "attached", timeout: 20_000 });
        if (kind === "Connections") await page.locator(".report-print .r-figure").first().waitFor({ state: "attached", timeout: 20_000 });
        await settle(page, 1000);
        const file = `report-${kind.toLowerCase().replace(/ /g, "-")}.pdf`;
        await page.pdf({ path: join(out, file), format: "Letter", printBackground: true, preferCSSPageSize: true });
        made.push(file);
      }
    } catch (e) {
      console.error(`[${scheme}] report PDFs: ${e.message}`);
      failed.push(`report-pdfs-${scheme}`);
    }
  }
  await ctx.close();
}
// A first launch (`?fresh`): the setup's welcome.
for (const scheme of ["light", "dark"]) {
  const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: scheme, reducedMotion: "reduce", locale: "en-US", timezoneId: "America/Denver" });
  const page = await ctx.newPage();
  const save = async (name) => {
    await writeFile(join(out, `${name}-${scheme}.png`), await frame(browser, await page.screenshot({ type: "png" }), scheme === "dark"));
    made.push(`${name}-${scheme}.png`);
  };
  try {
    await page.goto(new URL("?fresh", base).href);
    await page.addStyleTag({ content: CALM });
    await page.getByRole("heading", { name: /^Welcome to openComposer$/ }).waitFor({ timeout: 30_000 });
    await settle(page);
    await save("first-run");
  } catch (e) {
    console.error(`[${scheme}] first run: ${e.message}`);
    await page.screenshot({ path: join(out, `stuck-first-run-${scheme}.png`) }).catch(() => {});
    failed.push(`first-run-${scheme}`);
  }
  await ctx.close();
}
await browser.close();
console.log(`made ${made.length}: ${made.join(", ")}`);
if (failed.length) {
  console.error(`failed: ${failed.join(", ")}`);
  process.exit(1);
}
