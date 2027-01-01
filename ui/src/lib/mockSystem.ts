/** The System page's stand-in controller for the fixture backend (mock.ts): a made-up machine
 *  whose memory and CPU wander a little between readings, a few services, and logs that write
 *  a line now and then. Every name and number here is invented. */

import type {
  ControllerLogEvent, DriverMemoryGroup, DriverMemoryReport, Outcome, ProcPoll, SysAbout, SysInfo, SysLogs, SysOverview, SysProcess, SysService, SysmanAction,
} from "../api/types";

const PROGRAMS: [string, number][] = [
  ["director", 248_000], ["phoenix-ui", 182_000], ["surfaceflinger", 61_000], ["node", 58_400], ["screensaver", 41_200], ["system_server", 39_800],
  ["launcher", 33_100], ["c4rmengined", 28_900], ["node", 17_300], ["raproxyd", 10_400], ["zserver2", 9_800], ["c4metricsd", 8_700],
  ["ioserver", 7_300], ["syslog-ng", 5_200], ["zap", 4_900], ["sysmand", 4_300], ["audio3client", 4_600], ["zwaved", 4_400],
  ["vidmand", 3_700], ["upmand", 3_600], ["nginx", 3_400], ["smbd", 3_200], ["mosquitto", 2_900], ["shaird", 3_100],
  ["spotifyd", 1_800], ["avahi-daemon", 1_600], ["ntpd", 1_400], ["sddpd", 1_300], ["dhclient", 1_300], ["crond", 520], ["dropbear", 430], ["init", 490],
];
const KERNEL = ["kthreadd", "ksoftirqd/0", "kworker/0:0", "rcu_preempt", "watchdog/0", "migration/0", "ksoftirqd/1", "kswapd0", "mmcqd/0", "jbd2/mmcblk0p1", "cifsd"];

const SERVICES: SysService[] = [
  "avahi-daemon", "broker", "crond", "director", "dropbear", "imageservice", "ioserver", "mosquitto", "navigator", "nginx", "nmbd", "ntpd",
  "sddpd", "shaird", "smbd", "spotifyd", "sysmand", "upmand", "vidmand", "zap", "zserver2", "zwaved",
].map((name) => ({ name, enabled: true, state: "enabled" })).concat(
  ["freeswitch", "openvpn", "redis-server", "stunserver"].map((name) => ({ name, enabled: false, state: "disabled" })),
);
const stopped = new Set<string>();
let timezone = "America/Denver";

const about = (): SysAbout => {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return {
    common_name: "control4_ea5_000FFF0A1B2C", model: "EA5", mac: "00:0F:FF:0A:1B:2C", uuid: "Main-House-EA5-000FFF0A1B2C",
    service_tag: "1234567", system_version: "3.4.3.741215-res", hostname: "Main-House-EA5", nameservers: ["192.168.1.1"], director_host: true,
    date: `${p(d.getMonth() + 1)}/${p(d.getDate())}/${d.getFullYear()}`, time: `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`, timezone,
  };
};

const wobble = (n: number, by = 0.04) => Math.max(0, Math.round(n * (1 + (Math.random() - 0.5) * by)));

function live(): ProcPoll {
  let pid = 1800;
  const processes: SysProcess[] = KERNEL.map((name, i) => ({ pid: i + 2, name, rss_kb: 0, cpu: 0, kernel: true }));
  for (const [name, rss] of PROGRAMS) {
    pid += 7 + (name.length % 11);
    if (stopped.has(name)) continue;
    const busy = name === "director" ? 3 + Math.round(Math.random() * 9) : name === "phoenix-ui" ? Math.round(Math.random() * 6) : Math.random() < 0.12 ? 1 : 0;
    processes.push({ pid, name, rss_kb: wobble(rss), cpu: busy, kernel: false });
  }
  const used = processes.reduce((s, p) => s + p.rss_kb, 0) + 180_000;
  const total = 1_597_780;
  return {
    load: { one: +(1.6 + Math.random() * 0.9).toFixed(2), five: 1.84, fifteen: 1.71, running: 1 + Math.round(Math.random() * 2), tasks: 412 },
    memory: { total_kb: total, free_kb: 118_000, available_kb: total - used, used_kb: used, buffers_kb: 150_000, cached_kb: 340_000, swap_total_kb: 2_097_148, swap_free_kb: 1_957_640 },
    processes,
  };
}

function sysinfo(): SysInfo {
  const p = live();
  return {
    uname: "Linux Main-House-EA5 4.9.0 #1 SMP PREEMPT armv7l GNU/Linux",
    disks: [
      { filesystem: "/dev/mmcblk0p1", mount: "/", size_kb: 6_061_632, used_kb: 2_978_672, available_kb: 2_752_004, network: false },
      { filesystem: "tmpfs", mount: "/tmp", size_kb: 32_768, used_kb: 32, available_kb: 32_736, network: false },
      { filesystem: "tmpfs", mount: "/var", size_kb: 65_536, used_kb: 51_200, available_kb: 14_336, network: false },
      { filesystem: "/dev/mmcblk0p3", mount: "/mnt/persistent", size_kb: 27_633, used_kb: 2_179, available_kb: 23_161, network: false },
      { filesystem: "//Garage-EA1/media", mount: "/mnt/internal/net/Garage-EA1_media", size_kb: 6_061_632, used_kb: 2_027_232, available_kb: 4_034_400, network: true },
    ],
    memory: p.memory,
    interfaces: [
      { name: "eth0", mac: "00:0F:FF:0A:1B:2C", ipv4: "192.168.1.20", netmask: "255.255.255.0", ipv6: ["fe80::20f:ffff:fe0a:1b2c/64"], up: true, running: true, loopback: false, mtu: 1500, rx_bytes: 1_438_156_735, tx_bytes: 1_134_541_568, rx_errors: 0, tx_errors: 0 },
      { name: "wlan0", mac: "00:0F:FF:0A:1B:2D", ipv4: null, netmask: null, ipv6: [], up: false, running: false, loopback: false, mtu: 1500, rx_bytes: 0, tx_bytes: 0, rx_errors: 0, tx_errors: 0 },
      { name: "lo", mac: null, ipv4: "127.0.0.1", netmask: "255.0.0.0", ipv6: ["::1/128"], up: true, running: true, loopback: true, mtu: 65536, rx_bytes: 3_114_725_673, tx_bytes: 3_114_725_673, rx_errors: 0, tx_errors: 0 },
    ],
    sockets: [
      ...[22, 80, 139, 443, 445, 5021, 5810, 8883, 6600, 7950, 9200, 25021].map((port) => ({ proto: "tcp", local_address: "0.0.0.0", local_port: port, remote_address: "0.0.0.0", remote_port: 0, state: "LISTEN" })),
      ...[5020, 3000, 6730].map((port) => ({ proto: "tcp", local_address: "127.0.0.1", local_port: port, remote_address: "0.0.0.0", remote_port: 0, state: "LISTEN" })),
      ...[["192.168.1.21", 445], ["192.168.1.21", 5810], ["192.168.1.21", 7900], ["192.168.1.30", 8080], ["192.168.1.40", 8060], ["192.168.1.21", 5115]].map(([a, port]) => ({
        proto: "tcp", local_address: "192.168.1.20", local_port: 40000 + Number(port) % 999, remote_address: String(a), remote_port: Number(port), state: "ESTABLISHED",
      })),
    ],
    hosts: ["127.0.0.1     localhost Main-House-EA5", "192.168.1.21 Garage-EA1", "", "###UserDefined", "127.0.0.1     director"].filter(Boolean),
    processes: p.processes.map((x) => ({ pid: x.pid, user: "root", vsz_kb: x.kernel ? 0 : x.rss_kb * 3, state: x.kernel ? "SW" : x.cpu ? "R" : "S", command: x.kernel ? `[${x.name}]` : `/usr/sbin/${x.name}` })),
    packages: [
      ["busybox", "1.27.1-8.10", "Busybox - base system utilities"], ["director", "3.4.3.741215-res", "Project runtime"], ["mosquitto", "1.6.12-3", "MQTT broker"],
      ["nginx", "1.18.0-2", "Web server"], ["openssl", "1.1.1w-1", "Secure sockets"], ["avahi", "0.7-8.3", "Multicast DNS responder"], ["ntp", "4.2.8p15-1", "Network time"],
      ["samba", "4.12.5-1", "File sharing"], ["zlib", "1.2.11-2", "Compression library"], ["dropbear", "2019.78-1", "SSH server"],
    ].map(([name, version, description]) => ({ name, version, arch: "armhf", description })),
    kernel: [
      "[    0.000000] Booting Linux on physical CPU 0x0", "[    1.204511] mmc0: new HS200 MMC card at address 0001", "[    2.881020] EXT4-fs (mmcblk0p1): mounted filesystem with ordered data mode",
      "[    4.550844] usbcore: registered new interface driver usbhid", "[    7.102300] eth0: link up, 1000 Mbps, full duplex", "[  812.004211] CIFS VFS: Server Garage-EA1 has not responded in 120 seconds. Reconnecting...",
      "[  812.390010] CIFS VFS: reconnected to Garage-EA1", "[ 9031.551200] warning: process 'phoenix-ui' used the deprecated sysctl system call",
    ].join("\n"),
    wireless: "",
  };
}

const LOG_FILES = ["/var/log/debug/director.log", "/var/log/debug/driver_log.log", "/var/log/debug/network.log", "/var/log/debug/zigbee.log", "/var/log/alerts.log"];

const LEVELS = ["fatal", "emerg", "alert", "crit", "error", "warning", "notice", "info", "debug", "trace", "default"];
const LOGGERS = [
  { logger: "director", type: "syslog", level: "debug", status: "set", appender: "file", destination: "/var/log/debug/director.log" },
  { logger: "director", type: "program", level: "info", status: "set", appender: "rootAppender", destination: "localhost,director,uucp" },
  { logger: "driver_debug_nl", type: "named", level: "error", status: "defaulted", appender: "", destination: "" },
  { logger: "driver_log", type: "syslog", level: "info", status: "set", appender: "file", destination: "/var/log/debug/driver_log.log" },
  { logger: "network", type: "syslog", level: "warning", status: "set", appender: "file", destination: "/var/log/debug/network.log" },
  { logger: "zigbee", type: "syslog", level: "notice", status: "set", appender: "file", destination: "/var/log/debug/zigbee.log" },
  { logger: "alerts", type: "syslog", level: "error", status: "set", appender: "file", destination: "/var/log/alerts.log" },
];

export async function systemAct(name: string, a: Record<string, unknown>, sleep: (ms: number) => Promise<unknown>, log: (what: string, summary: string) => void): Promise<unknown> {
  if (name === "controller_net_test") {
    await sleep(900);
    const host = a.host as string | null;
    if (host && /^nowhere/.test(host)) return { answer: [`CAN'T RESOLVE HOST ${host}`] };
    return { answer: host ? [`${host}${a.port ? `:${a.port}` : ""} reachable`] : ["All default targets reachable"] };
  }
  if (name === "log_level") {
    await sleep(300);
    const rows = LOGGERS.filter((l) => l.logger === a.logger);
    if (!a.level) return { loggers: a.logger ? rows : LOGGERS };
    if (!rows.length) throw `the controller's system manager refused “log ${a.logger} ${a.level}”: Cannot find logger ${a.logger}`;
    const row = rows.find((r) => r.type === "program") ?? rows[0];
    row.level = a.level === "default" ? "error" : String(a.level);
    row.status = a.level === "default" ? "defaulted" : "set";
    const text = `Set the controller's ${a.logger} log level to ${a.level}`;
    log("log_level", text);
    const out: Outcome = { status: "applied", message: text, approval_id: `ap-${Date.now().toString(36)}`, changes: [text], created_item_ids: [], restore_point: null, verification: null };
    return out;
  }
  if (name === "controller_action") {
    const change = a.change as SysmanAction;
    await sleep(500);
    const text = describe(change);
    if ("service" in change) {
      // As on the controller: stop disables it, start enables it, restart keeps it on.
      const s = SERVICES.find((x) => x.name === change.service);
      if (change.action === "stop_service") { stopped.add(change.service); if (s) { s.enabled = false; s.state = "disabled"; } }
      if (change.action === "start_service") { stopped.delete(change.service); if (s) { s.enabled = true; s.state = "enabled"; } }
    }
    if (change.action === "set_timezone") timezone = change.timezone;
    log("controller_action", text);
    const out: Outcome = { status: "applied", message: text, approval_id: `ap-${Date.now().toString(36)}`, changes: [text], created_item_ids: [], restore_point: null, verification: null };
    return out;
  }
  await sleep(name === "controller_system" && a.part === "system" ? 700 : 200);
  switch (a.part ?? "overview") {
    case "maintenance": return { controllers: [] };
    case "recovery": return [];
    case "live":
    case "live_watch": return live();
    case "about": return about();
    case "services": return { services: SERVICES };
    case "system": return sysinfo();
    case "timezones": return { timezones: ["America/Chicago", "America/Denver", "America/Los_Angeles", "America/New_York", "Europe/London", "Europe/Paris", "UTC"] };
    case "driver_memory": return driverMemory();
    case "logs": {
      const out: SysLogs = { files: LOG_FILES, loggers: LOGGERS, levels: LEVELS };
      return out;
    }
    default: {
      const l = live();
      const o: SysOverview = {
        about: about(), load: l.load, memory: l.memory, processes: l.processes.length,
        most_memory: [...l.processes].sort((x, y) => y.rss_kb - x.rss_kb).slice(0, 8),
        most_cpu: l.processes.filter((x) => x.cpu > 0).sort((x, y) => y.cpu - x.cpu).slice(0, 8),
        services: SERVICES, uname: sysinfo().uname, disks: sysinfo().disks, interfaces: sysinfo().interfaces.filter((i) => !i.loopback && i.ipv4),
      };
      return o;
    }
  }
}

function describe(c: SysmanAction): string {
  switch (c.action) {
    case "start_service": return `Start the controller's ${c.service} service, now and at every boot`;
    case "stop_service": return `Stop the controller's ${c.service} service until it's started again, after a controller restart too`;
    case "restart_service": return `Restart the controller's ${c.service} service`;
    case "pause_service": return `Pause the controller's ${c.service} service (it freezes until continued)`;
    case "continue_service": return `Continue the controller's paused ${c.service} service`;
    case "sync_time": return "Set the controller's clock from its time server";
    case "set_timezone": return `Set the controller's time zone to ${c.timezone}`;
    case "reboot": return "Restart the controller (everything on it stops for a few minutes)";
  }
}

// ---- live logs ----------------------------------------------------------------------------

const tails = new Map<number, ReturnType<typeof setInterval>>();
let nextTail = 1;

const SAMPLE: [string, string][] = [
  ["INFO", "Sending to UI [device id: 41][name: Kitchen Pendants]: LIGHT_LEVEL_CHANGED 65"],
  ["DEBUG", "Ignoring UPnP device [url: http://192.168.1.40:8060/]: The device is considered to be invalid"],
  ["DEBUG", "Flash:: device not in config file, skipping example_driver.c4z"],
  ["INFO", "Binding 6001 on Living Room TV reconnected"],
  ["WARN", "Driver Example Receiver took 1240 ms to answer ReceivedFromProxy"],
  ["TRACE", "Timer 3 fired for device 112"],
  ["ERROR", "Network connection to 192.168.1.77:4998 failed: Connection refused"],
  ["INFO", "Scheduler: running event Sunset Lights"],
];

function line(): string {
  const d = new Date();
  const iso = d.toISOString().replace("T", " ").slice(0, 23);
  const [lvl, msg] = SAMPLE[Math.floor(Math.random() * SAMPLE.length)];
  return `${iso} -0700 Main-House-EA5 [2501] (2490) ${lvl}: ${msg}`;
}

export function logStart(file: string, emit: (e: ControllerLogEvent) => void): number {
  if (!LOG_FILES.includes(file)) throw `${file} doesn't exist on the controller`;
  const id = nextTail++;
  // The file's last lines first, as `tail` sends them, then a few new ones each second.
  setTimeout(() => emit({ id, lines: Array.from({ length: 60 }, line) }), 150);
  tails.set(id, setInterval(() => emit({ id, lines: Array.from({ length: 1 + Math.floor(Math.random() * 3) }, line) }), 900));
  return id;
}

export function logStop(id: number) {
  const t = tails.get(id);
  if (t) clearInterval(t);
  tails.delete(id);
}

/** Four made-up drivers over 14 days; the pool controller grows. */
function driverMemory(): DriverMemoryReport {
  const now = Math.floor(Date.now() / 1000);
  const days = Array.from({ length: 14 }, (_, i) => now - 86400 * (13 - i));
  const made: [number, string, string, string, number, number][] = [
    [101, "Living Room Lights", "Lighting", "Living Room", 900_000, 0],
    [102, "Pool Controller", "Comfort", "Back Yard", 1_400_000, 160_000],
    [103, "Den Receiver", "Media and AV", "Den", 2_100_000, 0],
    [104, "Scheduler", "Agents", "", 600_000, 0],
  ];
  const drivers = made.map(([id, name, category, room, start, grow]) => {
    const lows = days.map((_, i) => start + grow * i + (i % 3) * 9000);
    return { id, name, category, room: room ? { id: id + 1000, name: room } : null, bytes: lows[13] + 40_000, last: now,
      lows, baseline: lows.slice(-7), daily: grow || 3000, growing: grow > 0 };
  });
  const ram = 2 * 1024 * 1024 * 1024;
  const total = drivers.reduce((n, d) => n + d.bytes, 0);
  const by = (key: (d: (typeof drivers)[number]) => string): DriverMemoryGroup[] => {
    const groups = new Map<string, typeof drivers>();
    for (const d of drivers) groups.set(key(d), [...(groups.get(key(d)) ?? []), d]);
    return [...groups].map(([name, ds]) => {
      const bytes = ds.reduce((n, d) => n + d.bytes, 0);
      return { name, drivers: ds.map((d) => d.id), bytes, share_of_drivers: bytes / total, share_of_controller: bytes / ram,
        history: days.map((_, i) => ds.reduce((n, d) => n + (d.lows[i] ?? 0), 0)) };
    }).sort((a, b) => b.bytes - a.bytes);
  };
  return { drivers, days, categories: by((d) => d.category), rooms: by((d) => d.room?.name ?? "No room"), controller_memory_bytes: ram };
}
