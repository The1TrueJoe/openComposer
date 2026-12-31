// Types for the MQTT viewer, the network scan and the Doctor (crates/opencomposer-core/src/
// mqtt.rs, netscan.rs, doctor.rs). Field names are the Rust ones.

import type { Report } from "./types";

// ---- MQTT (crates/c4-mqtt) -------------------------------------------------------------------

export interface MqttMessage {
  at_ms: number;
  size: number;
  truncated: boolean;
  retained: boolean;
  qos: number;
  /** The payload as text, when it is UTF-8. */
  text: string | null;
  /** Pretty-printed, when it is JSON. */
  json: string | null;
  /** The first bytes in hex, when it isn't text. */
  hex: string | null;
}

export interface MqttTopic {
  topic: string;
  count: number;
  first_at_ms: number;
  last_at_ms: number;
  /** Newest first. */
  messages: MqttMessage[];
}

export interface MqttSnapshotData {
  topics: MqttTopic[];
  topics_seen: number;
  messages_seen: number;
  dropped_topics: number;
}

export interface MqttWatchState {
  phase: "connecting" | "connected" | "subscribed" | "stopped" | "failed";
  filter: string;
  broker: string;
  started_ms: number;
  error: string | null;
  login: string;
}

export interface MqttSnapshot {
  live: boolean;
  state?: MqttWatchState;
  snapshot: MqttSnapshotData;
  listened_seconds?: number;
}

// ---- Network scan (crates/c4-netscan) --------------------------------------------------------

export interface ScanHost {
  ip: string;
  mac: string | null;
  vendor: string | null;
  hostname: string | null;
  open_ports: number[];
  services: string[];
  names: string[];
  model: string | null;
  sddp: { device_type: string; manufacturer: string; model: string; host: string } | null;
  kind: string | null;
  control4: boolean;
  found_by: string[];
  /** Project devices identified at this address. */
  project: { id: number; name: string; path: string }[];
}

export interface NetScan {
  hosts: ScanHost[];
  subnets: string[];
  ports: number[];
  probes: number;
  elapsed_ms: number;
  stopped: boolean;
  notes: string[];
  control4: number;
  matched_project: boolean;
}

export interface NetScanArgs {
  subnets?: string[];
  ports?: number[];
  rate?: number;
  mdns?: boolean;
  sddp?: boolean;
}

// ---- Speed test (crates/opencomposer-core/src/speedtest.rs) ---------------------------------

export interface SpeedLatency {
  sent: number;
  answered: number;
  min_ms: number;
  median_ms: number;
  max_ms: number;
  jitter_ms: number;
}

export interface SpeedThroughput {
  bytes: number;
  seconds: number;
  mbps: number;
}

export interface SpeedRun {
  at: string;
  kind: "controller" | "internet";
  against: string;
  over: string;
  latency: SpeedLatency | null;
  download: SpeedThroughput | null;
  upload: SpeedThroughput | null;
  notes: string[];
}

export interface SpeedHistory {
  history: SpeedRun[];
  /** The internet test's endpoint host, or null when Settings has none that works. */
  endpoint: string | null;
  endpoint_error: string | null;
}

// ---- Doctor (crates/c4-doctor) ---------------------------------------------------------------

export type DoctorStatus = "pass" | "skip" | "warn" | "fail";

export interface DoctorFix {
  label: string;
  /** An app page ("settings", "system", "backups", "network", "approvals"). */
  view?: string | null;
  tab?: string | null;
  url?: string | null;
}

export interface DoctorCheck {
  id: string;
  title: string;
  status: DoctorStatus;
  summary: string;
  detail: string[];
  fix?: DoctorFix | null;
}

export interface DoctorResult {
  overall: DoctorStatus;
  checks: DoctorCheck[];
  director: string | null;
  project: string | null;
  ran_at: string;
  report: Report;
}
