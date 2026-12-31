/** The Drivers page's stand-in for the fixture backend (mock.ts): two made-up driver projects,
 *  one from the template and one cloned from Open C4 Drivers, with a build log, saved tests and
 *  a device whose bench output trickles in. Every name and path here is invented. */

import type {
  BenchRead, BuildLog, BuildOutcome, DevTools, DriverProject, DriverTest, NewDriverResult, PreparedPr, TestRun, TestStep, WorkOnResult,
} from "../api/driverdev";
import type { ActionName } from "../api/actions.gen";

type Args = Record<string, unknown>;

const HOME = "/Users/you/Drivers";
const CHIME = `${HOME}/control4-front-door-chime`;
const HTTP = `${HOME}/control4-universal-http-sender`;

const tool = (name: string, path: string | null, used_for: string, install_url: string, install_hint: string) => ({ name, path, used_for, install_url, install_hint });
const TOOLS: DevTools = {
  tools: {
    copier: tool("copier", null, "making a project from the Finite Labs template", "https://copier.readthedocs.io/en/stable/#installation", "Install uv (then uvx runs copier for you), or pipx install copier."),
    uvx: tool("uvx", "/Users/you/.local/bin/uvx", "running copier without installing it", "https://docs.astral.sh/uv/getting-started/installation/", "Install uv; it comes with uvx."),
    pipx: tool("pipx", null, "installing copier for good", "https://pipx.pypa.io/stable/installation/", "Install pipx, then pipx install copier."),
    make: tool("make", "/usr/bin/make", "building template projects (make init, make package)", "https://www.gnu.org/software/make/", "On a Mac: xcode-select --install."),
    git: tool("git", "/usr/bin/git", "cloning and committing", "https://git-scm.com/downloads", "Install Git."),
    gh: tool("gh", "/opt/homebrew/bin/gh", "forking and opening pull requests", "https://cli.github.com/", "Install GitHub CLI, then run gh auth login once."),
  },
  copier: { via: "uvx", path: "/Users/you/.local/bin/uvx" },
  template: {
    name: "Control4 driver template", url: "https://github.com/finitelabs/control4-driver-template", author: "Finite Labs", author_url: "https://github.com/finitelabs",
    license: "AGPL-3.0", license_url: "https://github.com/finitelabs/control4-driver-template/blob/main/LICENSE",
    license_note: "The template is licensed AGPL-3.0, and so is a driver made from it.",
    build_note: "A template project builds with make init, then make package.",
  },
  sdk_docs: "https://snap-one.github.io/docs-driverworks/",
  packager_note: "Folders with no build of their own are packed by openComposer as a plain, unencrypted .c4z. Encrypted drivers are out of scope.",
};

const minutesAgo = (m: number) => new Date(Date.now() - m * 60_000).toISOString();

const chimeBuild: BuildOutcome = {
  ok: true, c4z: `${CHIME}/dist/front_door_chime.c4z`, filename: "front_door_chime.c4z", version: "20261224",
  files: ["driver.xml", "driver.lua", "www/documentation.html", "www/icons/device_lg.png", "www/icons/device_sm.png"],
  message: "built", seconds: 6.4, finished: minutesAgo(3),
};

const projects: DriverProject[] = [
  {
    path: CHIME, name: "control4-front-door-chime", exists: true, build: { kind: "make", init: false }, build_command: null, filename: null, registry: null,
    last_build: chimeBuild, watching: { on: false }, tests: 1, devices: [{ id: 480, name: "Front Door Chime" }],
  },
  {
    path: HTTP, name: "Universal HTTP Sender", exists: true, build: { kind: "pack", dir: HTTP }, build_command: null, filename: "universal_http_sender.c4z",
    registry: { id: "universal-http-sender", upstream: "example-author/control4-universal-http-sender" },
    last_build: null, watching: { on: false }, tests: 0, devices: [],
  },
];

const BUILD_LINES = [
  `Building ${CHIME}`,
  `$ /usr/bin/make package`,
  "Bundling src/driver.lua with its modules",
  "  src/lib/chime.lua",
  "  src/lib/http.lua",
  "Writing driver.xml (version 20261224, modified 12/24/2026 9:41 AM)",
  "Packing dist/front_door_chime.c4z",
  "  driver.xml",
  "  driver.lua",
  "  www/documentation.html",
  "  www/icons/device_lg.png",
  "  www/icons/device_sm.png",
  "exit 0",
  `Built ${CHIME}/dist/front_door_chime.c4z (6.4 s)`,
];
const logs = new Map<string, BuildLog>([[CHIME, { lines: BUILD_LINES.map((text, i) => ({ seq: i + 1, text })), last_seq: BUILD_LINES.length, running: false, last: chimeBuild }]]);

const tests = new Map<string, DriverTest[]>([[CHIME, [{
  name: "Ring the chime",
  steps: [
    { kind: "send_command", command: "CHIME", params: [{ name: "TUNE", value: "Westminster", type: "LIST" }] },
    { kind: "wait_event", event: "Chime Rang", timeout_ms: 5000 },
    { kind: "wait_variable", variable: "LAST_TUNE", value: "Westminster", timeout_ms: 5000 },
    { kind: "lua_contains", text: "playing Westminster", timeout_ms: 5000 },
  ],
}]]]);

// The bench: what the chime's driver printed and changed, a line every few seconds.
const LUA = [
  "[openComposer event tap on]",
  "front_door_chime: ExecuteCommand CHIME {TUNE=Westminster}",
  "front_door_chime: playing Westminster at volume 60",
  "[openComposer event] Chime Rang",
  "front_door_chime: idle",
  "front_door_chime: poll ok (12 ms)",
];
let benchSeq = 0;
const bench: { lua: BenchRead["lua"]; events: BenchRead["events"]; variables: BenchRead["variables"] } = { lua: [], events: [], variables: [] };
function benchTick() {
  const i = bench.lua.length + bench.events.length;
  if (i >= 12) return;
  const text = LUA[i % LUA.length];
  const time = Math.floor(Date.now() / 1000);
  benchSeq += 1;
  const ev = text.match(/^\[openComposer event\] (.+)$/);
  if (ev) bench.events.push({ seq: benchSeq, time, event: ev[1] });
  else bench.lua.push({ seq: benchSeq, time, text });
  if (text.includes("playing")) bench.variables.push({ seq: benchSeq, variable: 1001, name: "LAST_TUNE", value: "Westminster" }, { seq: benchSeq, variable: 1002, name: "VOLUME", value: "60" });
}
for (let i = 0; i < 5; i++) benchTick();

const find = (which: unknown) => projects.find((p) => p.path === which || p.name === which);
const need = (which: unknown) => {
  const p = find(which);
  if (!p) throw `${String(which)} isn't one of your driver projects; add its folder first (add_driver_project)`;
  return p;
};

export const DRIVER_DEV_ACTIONS = new Set<ActionName>([
  "driver_projects", "driver_dev_tools", "new_driver_project", "add_driver_project", "remove_driver_project", "build_driver", "driver_build_log",
  "push_driver", "watch_driver", "driver_event_tap", "driver_bench", "driver_tests", "add_driver_test_step", "save_driver_tests", "run_driver_tests",
  "work_on_registry_driver", "prepare_driver_pull_request", "open_driver_pull_request",
]);

export async function driverDevAct(name: string, a: Args, sleep: (ms: number) => Promise<unknown>, log: (what: string, summary: string) => void): Promise<unknown> {
  switch (name) {
    case "driver_projects":
      return { projects: projects.map((p) => ({ ...p, tests: tests.get(p.path)?.length ?? 0 })), connected: true };
    case "driver_dev_tools":
      return TOOLS;
    case "new_driver_project": {
      const dest = `${String(a.folder)}/${String(a.project_name)}`;
      const command = `/Users/you/.local/bin/uvx copier copy --trust --defaults --data project_name=${a.project_name} --data github_org=${a.github_org} --data repo_visibility=${a.visibility ?? "private"} --data readme_driver_slug=${a.driver_slug} ${TOOLS.template.url} ${dest}`;
      if (!a.run) return { status: "ready", command, folder: dest } satisfies NewDriverResult;
      await sleep(1200);
      projects.push({ path: dest, name: String(a.project_name), exists: true, build: { kind: "make", init: true }, build_command: null, filename: null, registry: null,
        last_build: null, watching: { on: false }, tests: 0, devices: [] });
      log("new_driver_project", String(a.project_name));
      return { status: "made", project: dest, command, log: `$ ${command}\nCopying from template version 1.4.0\n    create  Makefile\n    create  src/driver.lua\n    create  driver.xml` } satisfies NewDriverResult;
    }
    case "add_driver_project": {
      const p = find(a.path);
      if (p) {
        if (a.build_command !== undefined) p.build_command = String(a.build_command) || null;
        if (a.filename !== undefined) p.filename = String(a.filename) || null;
        return { project: p, build: p.build };
      }
      const path = String(a.path);
      const n: DriverProject = { path, name: path.split("/").pop() ?? path, exists: true, build: { kind: "pack", dir: path }, build_command: null, filename: null,
        registry: null, last_build: null, watching: { on: false }, tests: 0, devices: [] };
      projects.push(n);
      return { project: n, build: n.build };
    }
    case "remove_driver_project": {
      const p = need(a.project);
      projects.splice(projects.indexOf(p), 1);
      return { removed: p.path };
    }
    case "build_driver": {
      const p = need(a.project);
      const l: BuildLog = logs.get(p.path) ?? { lines: [], last_seq: 0, running: false, last: null };
      const lines = p.path === CHIME ? BUILD_LINES : [`Building ${p.path}`, "No build of its own: packing it with openComposer's packager (a plain, unencrypted zip)", "  driver.xml", "  driver.lua"];
      l.running = true;
      l.lines = [];
      logs.set(p.path, l);
      for (const text of lines) {
        await sleep(120);
        l.last_seq += 1;
        l.lines.push({ seq: l.last_seq, text });
      }
      const out: BuildOutcome = { ...chimeBuild, c4z: `${p.path}/build/${p.filename ?? "driver.c4z"}`, filename: p.filename ?? chimeBuild.filename, finished: new Date().toISOString() };
      l.running = false;
      l.last = out;
      p.last_build = out;
      return { project: p.path, build: out, log: lines.join("\n") };
    }
    case "driver_build_log": {
      const l = logs.get(need(a.project).path);
      if (!l) return { lines: [], last_seq: 0, running: false, last: null } satisfies BuildLog;
      const after = Number(a.after ?? 0);
      return { ...l, lines: l.lines.filter((x) => x.seq > after) };
    }
    case "push_driver": {
      const p = need(a.project);
      await sleep(600);
      log("push_driver", p.name);
      return { status: "applied", action: p.devices?.length ? "update" : "install", filename: p.last_build?.filename ?? p.filename, devices: p.devices, build: p.last_build ?? chimeBuild };
    }
    case "watch_driver": {
      const p = need(a.project);
      p.watching = a.on ? { on: true, pushes: 0, last: null } : { on: false };
      return { watching: !!a.on, note: "Each push waits for an approval on this controller." };
    }
    case "driver_event_tap":
      return { status: "sent" };
    case "driver_bench": {
      benchTick();
      const al = Number(a.after_lua ?? 0), av = Number(a.after_variable ?? 0);
      return {
        device: Number(a.device), lua: bench.lua.filter((x) => x.seq > al), events: bench.events.filter((x) => x.seq > al),
        variables: bench.variables.filter((x) => x.seq > av), last_lua: benchSeq, last_variable: benchSeq, tap_seen: true,
      } satisfies BenchRead;
    }
    case "driver_tests": {
      const p = need(a.project);
      return { file: `${p.path}/opencomposer-tests.json`, tests: tests.get(p.path) ?? [] };
    }
    case "add_driver_test_step": {
      const p = need(a.project);
      const list = tests.get(p.path) ?? [];
      let t = list.find((x) => x.name === a.test);
      if (!t) list.push(t = { name: String(a.test), steps: [] });
      t.steps.push(a.step as TestStep);
      tests.set(p.path, list);
      return { added: (a.step as TestStep).kind };
    }
    case "save_driver_tests": {
      const p = need(a.project);
      tests.set(p.path, (a.tests as { tests: DriverTest[] }).tests);
      return { saved: tests.get(p.path)!.length };
    }
    case "run_driver_tests": {
      const p = need(a.project);
      const list = (tests.get(p.path) ?? []).filter((t) => !a.test || t.name === a.test);
      await sleep(900);
      const results = list.map((t) => ({
        name: t.name, ok: true,
        steps: t.steps.map((s, index) => ({ index, step: s.kind, ok: true, ms: s.kind === "send_command" ? 40 : 300 + index * 120, detail: "" })),
      }));
      return { device: 480, passed: results.length, failed: 0, results, event_tap: "sent" } satisfies TestRun;
    }
    case "work_on_registry_driver":
      await sleep(800);
      return { status: "ready", project: HTTP, upstream: "example-author/control4-universal-http-sender", forked: true, ran: [],
        note: "Your fork is origin and the original is upstream. Change, build, push and test, then prepare a pull request." } satisfies WorkOnResult;
    case "prepare_driver_pull_request": {
      const branch = `fix/${String(a.title).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40)}`;
      return {
        status: "prepared", branch, ran: [], forked: true,
        push_command: `git push -u origin ${branch}`,
        pr_command: `gh pr create --web --repo example-author/control4-universal-http-sender --title "${a.title}" --body "Tested with openComposer."`,
        compare_url: `https://github.com/example-author/control4-universal-http-sender/compare/you:${branch}?expand=1`,
        note: "Nothing was pushed. Click Open a pull request to push to your fork and open the form in your browser.",
      } satisfies PreparedPr;
    }
    case "open_driver_pull_request":
      return { ran: [], ok: true, browser: true, compare_url: null };
  }
  throw `unknown action ${name}`;
}
