// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Typed wrappers around the Tauri commands in src-tauri/src/lib.rs.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { RunnerItem, RunnerPayload, SuiteEvent } from "./runState";

export type Kind = "local" | "ssh" | "modal" | "runpod";
export type HealthState = "ok" | "warning" | "error" | "not_configured";

export interface Gpu {
  name: string;
  memory_mb: number | null;
  driver: string | null;
}

export interface LocalInfo {
  os: string;
  os_version: string;
  arch: string;
  hostname: string;
  cpu_brand: string;
  cpu_cores: number;
  memory_total: number;
  memory_available: number;
  disk_path: string;
  disk_total: number;
  disk_free: number;
  backend: "cuda" | "mps" | "cpu";
  gpus: Gpu[];
  warnings: string[];
}

export interface Health {
  state: HealthState;
  message: string;
  details: string[];
  checked_at: number;
  local?: LocalInfo;
}

export interface Connection {
  id: string;
  kind: Kind;
  name: string;
  config: Record<string, unknown>;
  secret_keys: string[];
  created_at: number;
  updated_at: number;
}

export interface ConnectionInput {
  id?: string;
  kind: Kind;
  name: string;
  config: Record<string, unknown>;
  secrets: Record<string, string>;
  clear_secrets?: string[];
}

/** See `Summary` in src-tauri/src/sessions.rs; null for sessions of older versions. */
export interface RunSummary {
  target?: string | null;
  device?: string | null;
  run_dir?: string | null;
  stage?: string | null;
  step?: number | null;
  total_steps?: number | null;
  train_loss?: number | null;
  eval_loss?: number | null;
  best_eval_loss?: number | null;
  exit_code?: number | null;
  not_implemented?: boolean;
}

export interface RunRecord {
  id: string;
  /** `attach` is a training run that was started outside the app. */
  mode: "validate" | "plan" | "run" | "attach" | "merge" | "push";
  job_name: string;
  connection_id: string | null;
  job_yaml: string;
  cli_run_id: string | null;
  status: string;
  error: string | null;
  started_at: number;
  finished_at: number | null;
  /** The training run a merge or push belongs to. */
  parent_id: string | null;
  summary: RunSummary | null;
}

export const isTraining = (r: RunRecord) => r.mode === "run" || r.mode === "attach";

export interface RegistryRun {
  status: SuiteEvent;
  session: string | null;
}

export interface ArtifactInfo {
  id: number;
  session: string;
  cli_run_id: string | null;
  kind: string;
  path: string | null;
  url: string | null;
  created_at: number;
  job_name: string;
  run_session: string;
  exists: boolean;
  size: number | null;
}

export interface MergeInput {
  session: string;
  adapter: string;
  out?: string;
  base?: string;
}

export interface Settings {
  snek_tune_path: string;
  resolved_cli: string;
  workdir: string;
  resolved_workdir: string;
  data_dir: string;
  hf_token_set: boolean;
}

export interface About {
  name: string;
  version: string;
  notice: string;
  license: string;
}

export const api = {
  about: () => invoke<About>("about"),
  openAbout: () => invoke<void>("open_about"),
  settings: () => invoke<Settings>("get_settings"),
  setCliPath: (path: string) => invoke<void>("set_cli_path", { path }),
  setWorkdir: (path: string) => invoke<void>("set_workdir", { path }),
  connections: () => invoke<Connection[]>("list_connections"),
  saveConnection: (input: ConnectionInput) => invoke<Connection>("save_connection", { input }),
  deleteConnection: (id: string) => invoke<void>("delete_connection", { id }),
  check: (id: string | null) => invoke<Health>("check_connection", { id }),
  startJob: (input: { mode: "validate" | "plan" | "run"; yaml: string; job_name: string; connection_id: string | null }) =>
    invoke<string>("start_job", { input }),
  cancelJob: (session: string) => invoke<void>("cancel_job", { session }),
  runs: (limit?: number) => invoke<RunRecord[]>("list_runs", { limit }),
  runItems: (session: string) => invoke<RunnerItem[]>("run_items", { session }),
  activeRuns: () => invoke<string[]>("active_runs"),
  reattach: (session: string) => invoke<void>("reattach_run", { session }),
  registry: () => invoke<RegistryRun[]>("registry_runs"),
  attach: (runId: string) => invoke<string>("attach_run", { runId }),
  merge: (input: MergeInput) => invoke<string>("merge_adapter", { input }),
  push: (session: string) => invoke<string>("push_run", { session }),
  artifacts: () => invoke<ArtifactInfo[]>("list_artifacts"),
  setHfToken: (token: string) => invoke<void>("set_hf_token", { token }),
  deleteRun: (session: string) => invoke<void>("delete_run", { session }),
  onRunner: (fn: (p: RunnerPayload) => void): Promise<UnlistenFn> => listen<RunnerPayload>("runner", (e) => fn(e.payload)),
};

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return "?";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 10 || i === 0 ? 0 : 1)} ${units[i]}`;
}

export function duration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return "?";
  if (seconds < 90) return `${Math.round(seconds)} s`;
  if (seconds < 5400) return `${Math.round(seconds / 60)} min`;
  return `${(seconds / 3600).toFixed(1)} h`;
}
