// Driver development (crates/opencomposer-core/src/driver_dev.rs): driver projects on this
// computer, their builds, pushing them to a controller, the test bench and saved tests, and the
// fork and pull request flow for Open C4 Drivers. Each call is the MCP tool of the same name.

import { action } from "./client";

export interface DevTool {
  name: string;
  path: string | null;
  used_for: string;
  install_url: string;
  install_hint: string;
}

export interface DevTools {
  tools: Record<"copier" | "uvx" | "pipx" | "make" | "git" | "gh", DevTool>;
  copier: { via: "copier" | "uvx"; path: string } | null;
  template: {
    name: string; url: string; author: string; author_url: string;
    license: string; license_url: string; license_note: string; build_note: string;
  };
  sdk_docs: string;
  packager_note: string;
}

export type BuildPlan =
  | { kind: "make"; init: boolean }
  | { kind: "command"; command: string }
  | { kind: "pack"; dir: string }
  | { kind: "unknown"; reason: string };

export interface BuildOutcome {
  ok: boolean;
  c4z: string | null;
  filename: string | null;
  version: string | null;
  files: string[];
  message: string;
  seconds: number;
  finished: string;
}

export interface DriverProject {
  path: string;
  name: string;
  exists: boolean;
  build: BuildPlan;
  build_command: string | null;
  filename: string | null;
  registry: { id: string; upstream: string } | null;
  last_build: BuildOutcome | null;
  watching: { on: boolean; director?: string; pushes?: number; last?: string | null };
  tests: number | null;
  /** Devices running its driver; null when no Director is connected. */
  devices: { id: number; name: string }[] | null;
}

export interface BuildLog {
  lines: { seq: number; text: string }[];
  last_seq: number;
  running: boolean;
  last: BuildOutcome | null;
}

export interface NewDriverAnswers {
  project_name: string;
  github_org: string;
  driver_slug: string;
  description?: string;
  visibility: "private" | "public";
}

export interface NewDriverResult {
  status: "ready" | "made" | "failed" | "needs_copier";
  command?: string;
  folder?: string;
  project?: string;
  message?: string;
  log?: string;
  install?: DevTool[];
}

export interface TestParam { name: string; value: string; type?: string }

export type TestStep =
  | { kind: "send_command"; command: string; params: TestParam[]; to_proxy?: boolean }
  | { kind: "wait_event"; event: string; timeout_ms: number }
  | { kind: "wait_variable"; variable: string; value: string; contains?: boolean; timeout_ms: number }
  | { kind: "lua_contains"; text: string; timeout_ms: number }
  | { kind: "delay"; ms: number };

export interface DriverTest { name: string; steps: TestStep[] }
export interface TestFile { version: number; tests: DriverTest[] }

export interface StepResult { index: number; step: string; ok: boolean; ms: number; detail: string }
export interface TestResult { name: string; ok: boolean; steps: StepResult[] }
export interface TestRun { device: number; passed: number; failed: number; results: TestResult[]; event_tap: string | null }

export interface BenchRead {
  device: number;
  lua: { seq: number; time: number; text: string }[];
  events: { seq: number; time: number; event: string }[];
  variables: { seq: number; variable: number; name?: string; value: string }[];
  last_lua: number;
  last_variable: number;
  tap_seen: boolean;
}

export interface PushResult {
  status: string;
  action: "install" | "update";
  filename?: string;
  devices?: { id: number; name: string }[];
  build: BuildOutcome;
  log?: string;
}

export interface Ran { command: string; ok: boolean; output: string }

export interface WorkOnResult {
  status: "ready" | "failed" | "needs_git";
  project?: string;
  upstream?: string;
  forked?: boolean;
  ran?: Ran[];
  note?: string;
  message?: string;
}

export interface PreparedPr {
  status: "prepared" | "failed";
  branch: string;
  ran: Ran[];
  push_command: string;
  pr_command: string;
  compare_url: string | null;
  forked: boolean;
  note: string;
}

export const devApi = {
  projects: () => action<{ projects: DriverProject[]; connected: boolean }>("driver_projects"),
  tools: () => action<DevTools>("driver_dev_tools"),
  newProject: (folder: string, answers: NewDriverAnswers, run: boolean) =>
    action<NewDriverResult>("new_driver_project", { folder, ...answers, run }),
  addProject: (path: string, opts: { name?: string; build_command?: string; filename?: string } = {}) =>
    action<{ project: unknown; build: BuildPlan }>("add_driver_project", { path, ...opts }),
  removeProject: (project: string) => action<unknown>("remove_driver_project", { project }),
  build: (project: string) => action<{ build: BuildOutcome; log: string }>("build_driver", { project }),
  buildLog: (project: string, after?: number) => action<BuildLog>("driver_build_log", { project, after }),
  push: (project: string, build = true) => action<PushResult>("push_driver", { project, build }),
  watch: (project: string, on: boolean) => action<{ watching: boolean; note?: string }>("watch_driver", { project, on }),
  eventTap: (device: number) => action<{ status: string }>("driver_event_tap", { device }),
  bench: (device: number, after_lua?: number, after_variable?: number) =>
    action<BenchRead>("driver_bench", { device, after_lua, after_variable }),
  tests: (project: string) => action<{ file: string; tests: DriverTest[] }>("driver_tests", { project }),
  addStep: (project: string, test: string, step: TestStep, index?: number) =>
    action<{ added: string }>("add_driver_test_step", { project, test, step, index }),
  saveTests: (project: string, tests: DriverTest[]) =>
    action<{ saved: number }>("save_driver_tests", { project, tests: { version: 1, tests } }),
  runTests: (project: string, device?: number, test?: string) =>
    action<TestRun>("run_driver_tests", { project, device, test }),
  workOn: (id: string, folder: string) => action<WorkOnResult>("work_on_registry_driver", { id, folder }),
  preparePr: (project: string, title: string, body?: string) =>
    action<PreparedPr>("prepare_driver_pull_request", { project, title, body }),
  openPr: (project: string, branch: string, title: string, body?: string) =>
    action<{ ran: Ran[]; ok: boolean; browser: boolean; compare_url: string | null }>("open_driver_pull_request", { project, branch, title, body }),
};
