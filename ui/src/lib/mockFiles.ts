/** System › Files and Terminal on the fixture backend (mock.ts): a small made-up controller file
 *  system and a pretend root shell that answers a few commands. Every name here is invented. */

import type { FileEdit, FileEntry, FileKind, FileListing, FileText, Outcome, TerminalExitEvent, TerminalOpened, TerminalOutputEvent } from "../api/types";

interface Node {
  kind: FileKind;
  size?: number;
  modified: number;
  mode: string;
  owner?: string;
  text?: string;
  target?: string;
}

const DAY = 86_400;
const now = () => Math.floor(Date.now() / 1000);
const t0 = now();

const dir = (age: number, mode = "rwxr-xr-x"): Node => ({ kind: "folder", size: 4096, modified: t0 - age * DAY, mode });
const file = (text: string, age: number, mode = "rw-r--r--"): Node => ({ kind: "file", text, size: new TextEncoder().encode(text).length, modified: t0 - age * DAY, mode });
const blob = (size: number, age: number, mode = "rwxr-xr-x"): Node => ({ kind: "file", size, modified: t0 - age * DAY, mode });
const link = (target: string, age: number): Node => ({ kind: "link", target, size: target.length, modified: t0 - age * DAY, mode: "rwxrwxrwx" });

const HOSTS = "127.0.0.1\tlocalhost\n127.0.1.1\tMain-House-EA5\n192.168.1.20\tgarage-ea1\n";
const PROFILE = "# Login shell settings\nexport PATH=/control4/bin:/usr/sbin:/usr/bin:/sbin:/bin\nexport PS1='\\u@\\h:\\w\\$ '\numask 022\n";
const NTP = "# Time servers the controller asks\nserver 0.pool.ntp.org iburst\nserver 1.pool.ntp.org iburst\ndriftfile /var/lib/ntp/ntp.drift\n";
const VERSION = "3.4.3.741215-res\n";

const fs = new Map<string, Node>([
  ["/", dir(400)],
  ["/bin", dir(400)], ["/bin/busybox", blob(1_034_712, 400)], ["/bin/sh", link("busybox", 400)], ["/bin/ls", link("busybox", 400)],
  ["/control4", dir(120)], ["/control4/bin", dir(120)], ["/control4/bin/director", blob(9_412_880, 120)], ["/control4/bin/sysmand", blob(611_204, 120)],
  ["/control4/etc", dir(120)], ["/control4/etc/version", file(VERSION, 120)], ["/control4/etc/director.conf", file("[director]\nport=5020\nlog_level=info\n", 42)],
  ["/etc", dir(30)], ["/etc/hosts", file(HOSTS, 3)], ["/etc/profile", file(PROFILE, 120)], ["/etc/ntp.conf", file(NTP, 120)],
  ["/etc/hostname", file("Main-House-EA5\n", 3)], ["/etc/init.d", dir(120)], ["/etc/init.d/rcS", file("#!/bin/sh\nfor s in /etc/rc.d/*; do $s start; done\n", 120, "rwxr-xr-x")],
  ["/etc/.ssh", dir(40, "rwx------")],
  ["/home", dir(400)], ["/lib", dir(400)], ["/media", dir(200)], ["/media/images", link("/mnt/internal/images", 200)],
  ["/mnt", dir(400)], ["/mnt/internal", dir(200)], ["/mnt/internal/images", dir(14)], ["/mnt/internal/images/front-door.jpg", blob(184_220, 14, "rw-r--r--")],
  ["/opt", dir(400)], ["/proc", dir(0, "r-xr-xr-x")], ["/sys", dir(0, "r-xr-xr-x")], ["/dev", dir(0)],
  ["/sbin", dir(400)], ["/usr", dir(400)], ["/var", dir(1)], ["/var/log", dir(0)], ["/var/log/messages", file("Dec 25 09:14:02 Main-House-EA5 ntpd: synchronized to 162.159.200.1\n", 0)],
  ["/tmp", dir(0, "rwxrwxrwx")], ["/tmp/oc-scratch", dir(0)], ["/tmp/oc-scratch/notes.txt", file("Scratch notes for testing.\n", 0)],
]);
const owner = (p: string) => (p.startsWith("/home/") ? "c4" : "root");

const parentOf = (p: string) => (p.lastIndexOf("/") <= 0 ? "/" : p.slice(0, p.lastIndexOf("/")));
const baseOf = (p: string) => p.slice(p.lastIndexOf("/") + 1);
const joinPath = (d: string, n: string) => (d === "/" ? `/${n}` : `${d}/${n}`);
function tidy(p: string): string {
  if (!p.startsWith("/")) throw `“${p}” isn't a full path; give it from the root, like /etc/hosts`;
  const parts = p.split("/").filter((x) => x && x !== ".");
  if (parts.includes("..")) throw `give “${p}” without “..”`;
  return `/${parts.join("/")}`;
}
function refusal(p: string): string | null {
  const under = (d: string) => p === d || p.startsWith(`${d}/`);
  if (p === "/") return "the root folder can't be changed";
  if (under("/dev")) return `${p} can't be changed here: /dev holds the controller's devices, its flash and eMMC among them; writing there could leave it unable to start`;
  if (under("/proc") || under("/sys")) return `${p} can't be changed here: /proc and /sys are the kernel's live view of the system, not files`;
  if (under("/boot")) return `${p} can't be changed here: /boot holds what the controller starts from`;
  if (under("/etc/.ssh")) return `${p} can't be changed here: it holds the SSH host keys and openComposer's own login key; a change there could lock openComposer out`;
  return null;
}

function entry(path: string, n: Node): FileEntry {
  const target = n.target ? (n.target.startsWith("/") ? n.target : joinPath(parentOf(path), n.target)) : undefined;
  return {
    name: baseOf(path), path, kind: n.kind, size: n.size ?? 0, modified: n.modified, mode: n.mode, owner: n.owner ?? owner(path), group: "root",
    ...(n.target ? { target: n.target, target_kind: target ? fs.get(target)?.kind : undefined } : {}),
  };
}

function list(path: string): FileListing {
  const p = tidy(path);
  if (fs.get(p)?.kind !== "folder") throw `${p} isn't a folder`;
  const entries = [...fs.entries()].filter(([k]) => k !== "/" && parentOf(k) === p).map(([k, n]) => entry(k, n));
  const folder = (e: FileEntry) => e.kind === "folder" || e.target_kind === "folder";
  entries.sort((a, b) => Number(folder(b)) - Number(folder(a)) || a.name.localeCompare(b.name));
  return { path: p, entries };
}

function read(path: string, max: number): FileText {
  const p = tidy(path);
  const n = fs.get(p);
  if (!n || n.kind !== "file") throw `${p} isn't a file`;
  if (n.text == null) return { path: p, size: n.size ?? 0, binary: true, truncated: false, note: "a binary file: its contents aren't shown; download it with download_controller_file" };
  return { path: p, size: n.size ?? 0, text: n.text.slice(0, max), binary: false, truncated: n.text.length > max };
}

let seq = 0;
function change(c: FileEdit, log: (what: string, summary: string) => void): Outcome & { notes: string[] } {
  let text = "";
  const notes: string[] = [];
  const check = (p: string) => { const why = refusal(p); if (why) throw why; };
  switch (c.change) {
    case "write": {
      const p = tidy(c.path); check(p);
      const was = fs.get(p);
      if (was?.kind === "folder") throw `${p} is a folder`;
      fs.set(p, { ...file(c.text, 0, was?.mode ?? "rw-r--r--") });
      text = `Save ${p} on the controller (${new TextEncoder().encode(c.text).length} bytes)`;
      if (was) notes.push(`the old file is in ~/openComposer/backups/controller-files/d-main/${t0}-${++seq}-${p.slice(1).replace(/\//g, "_")}`);
      break;
    }
    case "upload": {
      const name = c.name || baseOf(c.from.replace(/\\/g, "/"));
      const p = joinPath(tidy(c.to), name); check(p);
      fs.set(p, blob(48_213, 0, "rw-r--r--"));
      text = `Upload ${name} to ${p} (48 KB)`;
      break;
    }
    case "delete": {
      const p = tidy(c.path); check(p);
      if (p.split("/").length === 2) throw `${p} is a top-level system folder; openComposer won't delete or rename it`;
      if (!fs.has(p)) throw `there's nothing at ${p}`;
      for (const k of [...fs.keys()]) if (k === p || k.startsWith(`${p}/`)) fs.delete(k);
      text = `Delete ${p} from the controller (openComposer keeps a copy to put back)`;
      break;
    }
    case "rename": {
      const from = tidy(c.from), to = tidy(c.to); check(from); check(to);
      if (fs.has(to)) throw `${to} already exists`;
      if (!fs.has(from)) throw `there's nothing at ${from}`;
      for (const [k, n] of [...fs.entries()]) {
        if (k === from || k.startsWith(`${from}/`)) { fs.delete(k); fs.set(to + k.slice(from.length), n); }
      }
      text = `Rename ${from} to ${to} on the controller`;
      break;
    }
    case "new_folder": {
      const p = tidy(c.path); check(p);
      if (fs.has(p)) throw `mkdir: can't create directory '${p}': File exists`;
      fs.set(p, dir(0));
      text = `Create the folder ${p} on the controller`;
      break;
    }
  }
  log("change_controller_file", text);
  return { status: "applied", message: text, approval_id: `ap-${Date.now().toString(36)}`, changes: [text], created_item_ids: [], restore_point: null, verification: null, notes };
}

export async function filesAct(name: string, a: Record<string, unknown>, sleep: (ms: number) => Promise<unknown>, log: (what: string, summary: string) => void): Promise<unknown> {
  await sleep(name === "list_controller_files" ? 250 : 350);
  switch (name) {
    case "list_controller_files": return list(String(a.path ?? "/"));
    case "read_controller_file": return read(String(a.path), Number(a.max_bytes ?? 65_536));
    case "download_controller_file": {
      const p = tidy(String(a.path));
      const n = fs.get(p);
      if (!n) throw `there's nothing at ${p}`;
      log("download_controller_file", `${p} → ${a.to}`);
      return { saved: String(a.to), bytes: n.kind === "folder" ? 20_480 : n.size ?? 0, folder: n.kind === "folder" };
    }
    case "change_controller_file": return change(a.change as FileEdit, log);
  }
  throw `unknown action ${name}`;
}

// ---- the pretend terminal ------------------------------------------------------------------

const enc = (s: string) => {
  const bytes = new TextEncoder().encode(s);
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin);
};

interface Term { line: string; cwd: string }
const terms = new Map<number, Term>();
let nextTerm = 1;
let confirmed = false;

type Out = (e: TerminalOutputEvent) => void;
type Exit = (e: TerminalExitEvent) => void;

const prompt = (t: Term) => `\x1b[1;32mroot@Main-House-EA5\x1b[0m:\x1b[1;34m${t.cwd}\x1b[0m# `;

export function terminalOpen(mode: string, ok: boolean, out: Out): TerminalOpened {
  if (mode === "read_only") throw "Main House is read-only in openComposer, and a root shell can change anything, so there's no terminal for it. Set it to Approve or Auto in Settings to use one.";
  if (mode === "approve" && !confirmed) {
    if (!ok) throw "CONFIRM_ROOT_SHELL: You're opening a root shell on Main House. What you type runs at once as root: it skips openComposer's approvals, and it can't be undone from here.";
    confirmed = true;
  }
  const id = nextTerm++;
  const t: Term = { line: "", cwd: "/" };
  terms.set(id, t);
  setTimeout(() => out({ id, data: enc(`\r\nBusyBox v1.27.1 built-in shell (ash)\r\n\r\n${prompt(t)}`) }), 200);
  return { id, director: "Main House", host: "192.168.1.25" };
}

function run(t: Term, cmd: string): string {
  const [word, ...args] = cmd.trim().split(/\s+/);
  const nl = (s: string) => s.replace(/\n/g, "\r\n");
  switch (word) {
    case "": return "";
    case "uname": return args.includes("-a") ? "Linux Main-House-EA5 4.9.0 #1 SMP PREEMPT armv7l GNU/Linux\r\n" : "Linux\r\n";
    case "uptime": return ` ${new Date().toTimeString().slice(0, 8)} up 12 days,  3:41,  load average: 1.84, 1.79, 1.71\r\n`;
    case "whoami": return "root\r\n";
    case "pwd": return `${t.cwd}\r\n`;
    case "cd": {
      const to = args[0] ? (args[0].startsWith("/") ? args[0] : joinPath(t.cwd, args[0])) : "/";
      try { const p = tidy(to); if (fs.get(p)?.kind !== "folder") return `sh: cd: can't cd to ${args[0]}\r\n`; t.cwd = p; return ""; } catch { return `sh: cd: can't cd to ${args[0]}\r\n`; }
    }
    case "ls": {
      const at = args.filter((x) => !x.startsWith("-"))[0] ?? t.cwd;
      try {
        const l = list(at.startsWith("/") ? at : joinPath(t.cwd, at));
        return `${l.entries.map((e) => (e.kind === "folder" || e.target_kind === "folder" ? `\x1b[1;34m${e.name}\x1b[0m` : e.kind === "link" ? `\x1b[1;36m${e.name}\x1b[0m` : e.name)).join("  ")}\r\n`;
      } catch { return `ls: ${at}: No such file or directory\r\n`; }
    }
    case "cat": {
      const at = args[0] ?? "";
      const n = fs.get(at.startsWith("/") ? at : joinPath(t.cwd, at));
      return n?.text != null ? nl(n.text) : `cat: can't open '${at}': No such file or directory\r\n`;
    }
    case "df": return "Filesystem           1K-blocks      Used Available Use% Mounted on\r\n/dev/mmcblk0p1         6061632   2976968   2753708  52% /\r\ntmpfs                    32768        32     32736   0% /tmp\r\n";
    case "free": return "              total        used        free      shared  buffers\r\nMem:        1597780     1479780      118000        8120   150000\r\n";
    case "clear": return "\x1b[2J\x1b[H";
    default: return `sh: ${word}: not found\r\n`;
  }
}

export function terminalInput(id: number, data: string, out: Out, exit: Exit) {
  const t = terms.get(id);
  if (!t) throw "that terminal has closed";
  let echo = "";
  for (const ch of data) {
    if (ch === "\r") {
      const cmd = t.line;
      t.line = "";
      if (cmd.trim() === "exit") {
        out({ id, data: enc(`${echo}\r\n`) });
        terms.delete(id);
        exit({ id, code: 0, error: null });
        return;
      }
      echo += `\r\n${run(t, cmd)}${prompt(t)}`;
    } else if (ch === "\x7f") {
      if (t.line) { t.line = t.line.slice(0, -1); echo += "\b \b"; }
    } else if (ch === "\x03") {
      t.line = ""; echo += `^C\r\n${prompt(t)}`;
    } else if (ch >= " ") {
      t.line += ch; echo += ch;
    }
  }
  if (echo) out({ id, data: enc(echo) });
}

export function terminalClose(id: number, exit: Exit) {
  if (terms.delete(id)) exit({ id, code: null, error: null });
}

// ---- Network › Terminal: LAN devices ----------------------------------------------------------

/** Accepted keys and saved logins, for this browser session. */
const lanKeys = new Map<string, string>();
let lanLogins: { host: string; port: number; protocol: "ssh" | "telnet"; user: string }[] = [
  { host: "192.168.1.2", port: 22, protocol: "ssh", user: "admin" },
  { host: "192.168.1.60", port: 23, protocol: "telnet", user: "" },
];

/** A pretend switch or bridge for the LAN terminal: a host key to accept once, a login, a shell. */
export function lanAct(name: string, a: Record<string, unknown>, out: Out, exit: Exit): unknown {
  switch (name) {
    case "lan_terminal_open": {
      const host = String(a.host ?? "").trim();
      const protocol = a.protocol === "telnet" ? "telnet" : "ssh";
      const port = Number(a.port) || (protocol === "ssh" ? 22 : 23);
      if (!host) throw "“” isn't a host name or address";
      const key = `${host}:${port}`;
      const fp = "SHA256:q3Tn8Xc0VdM4mWJ2b7pE1kRZsL9yHfA6uGtN5oKiB0w";
      if (protocol === "ssh") {
        if (!lanKeys.has(key)) {
          if (a.accept_host_key !== fp) throw `HOST_KEY_UNKNOWN:${JSON.stringify({ host, port, algorithm: "ssh-ed25519", fingerprint: fp })}`;
          lanKeys.set(key, fp);
        }
        if (!a.user) throw "NEEDS_LOGIN: Enter the user name to log in to " + host + " with.";
      }
      const id = nextTerm++;
      const t: Term = { line: "", cwd: "/" };
      terms.set(id, t);
      const banner = protocol === "ssh" ? `\r\nWelcome to the managed switch CLI\r\n\r\n${prompt(t)}` : `\r\nGlobal bridge v2.1\r\nlogin: `;
      setTimeout(() => out({ id, data: enc(banner) }), 200);
      if (a.save) lanLogins = [{ host, port, protocol, user: String(a.user ?? "") }, ...lanLogins.filter((l) => !(l.host === host && l.port === port))];
      const label = protocol === "ssh" ? `${a.user}@${host}` : `telnet ${host}:${port}`;
      return { id, host, port, protocol, label, controller: null, notes: [] };
    }
    case "lan_terminal_input":
      terminalInput(Number(a.id), String(a.data), out, exit);
      return null;
    case "lan_terminal_resize":
      return null;
    case "lan_terminal_close":
      terminalClose(Number(a.id), exit);
      return null;
    case "lan_logins":
      return { logins: lanLogins };
    case "forget_lan_login":
      lanLogins = lanLogins.filter((l) => !(l.host === a.host && l.port === a.port && l.user === a.user));
      return { logins: lanLogins };
    case "forget_host_key":
      return { forgotten: lanKeys.delete(`${a.host}:${a.port}`) };
    default:
      return undefined;
  }
}
