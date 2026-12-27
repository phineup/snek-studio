// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Folds runner items (forwarded by the Rust runner) into the state the run view shows.

export type RunStatus = "running" | "succeeded" | "failed" | "cancelled" | "lost";

/** Event as serialized by src-tauri/src/events.rs (flat, `type`-tagged). */
export type SuiteEvent = {
  schema_version: number;
  run_id: string | null;
  ts: string | number;
  type: string;
  [k: string]: unknown;
};

export type RunnerItem =
  | { kind: "event"; event: SuiteEvent }
  | { kind: "text"; stream: "stdout" | "stderr"; line: string }
  | { kind: "invalid"; line: string; error: string }
  | {
      kind: "exit";
      exit: {
        code: number | null;
        cancelled: boolean;
        status: Exclude<RunStatus, "running">;
        error: string | null;
        /** Exit code 3: snek-tune does not have this command or target yet. */
        not_implemented?: boolean;
      };
    }
  /** The session is replayed from its start (reattach); what is shown is dropped. */
  | { kind: "reset" };

export interface RunnerPayload {
  session: string;
  seq: number;
  item: RunnerItem;
}

export interface LogLine {
  seq: number;
  level: "debug" | "info" | "warning" | "error" | "stderr" | "stdout" | "invalid" | "event";
  text: string;
}

export interface Point {
  step: number;
  value: number;
}

export interface PlanResult {
  device?: string;
  target?: string;
  params?: number;
  trainable_params?: number;
  tokens?: number;
  steps?: number;
  memory?: { weights?: number; trainable_state?: number; activations?: number; total?: number };
  device_memory?: number | null;
  fits?: boolean | null;
  seconds?: number;
  cost_usd?: number | null;
  assumptions?: string[];
  [k: string]: unknown;
}

export interface RunState {
  status: RunStatus;
  cliRunId: string | null;
  name: string | null;
  device: string | null;
  runDir: string | null;
  stage: string | null;
  logs: LogLine[];
  metrics: Record<string, Point[]>;
  evals: { suite: string; step: number | null; metrics: Record<string, number> }[];
  checkpoints: { step: number; path: string }[];
  artifacts: { kind: string; path: string | null; url: string | null }[];
  plan: PlanResult | null;
  validation: { ok: boolean; errors: { path: string; message: string }[] } | null;
  error: string | null;
  exitCode: number | null;
  notImplemented: boolean;
  totalSteps: number | null;
  lastSeq: number;
}

export const MAX_LOG_LINES = 5000;

export function emptyRun(): RunState {
  return {
    status: "running",
    cliRunId: null,
    name: null,
    device: null,
    runDir: null,
    stage: null,
    logs: [],
    metrics: {},
    evals: [],
    checkpoints: [],
    artifacts: [],
    plan: null,
    validation: null,
    error: null,
    exitCode: null,
    notImplemented: false,
    totalSteps: null,
    lastSeq: -1,
  };
}

const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

function pushLog(s: RunState, line: LogLine) {
  s.logs = s.logs.length >= MAX_LOG_LINES ? [...s.logs.slice(-(MAX_LOG_LINES - 1)), line] : [...s.logs, line];
}

function applyEvent(s: RunState, seq: number, e: SuiteEvent) {
  if (e.run_id && !s.cliRunId) s.cliRunId = e.run_id;
  switch (e.type) {
    case "run.started":
      s.name = str(e.name);
      s.device = str(e.device);
      s.runDir = str(e.run_dir);
      pushLog(s, { seq, level: "event", text: `run started: ${s.name ?? ""} on ${str(e.target) ?? "?"} (${s.device ?? "auto"})` });
      break;
    case "stage":
      s.stage = str(e.name);
      s.totalSteps = num(e.total_steps) ?? s.totalSteps;
      pushLog(s, { seq, level: "event", text: `stage: ${s.stage}` });
      break;
    case "log": {
      const lvl = str(e.level) ?? "info";
      const level = (["debug", "info", "warning", "error"].includes(lvl) ? lvl : "info") as LogLine["level"];
      pushLog(s, { seq, level, text: str(e.message) ?? "" });
      break;
    }
    case "metric": {
      const name = str(e.name);
      const step = num(e.step);
      const value = num(e.value);
      if (name === null || step === null || value === null) break;
      const series = s.metrics[name] ?? [];
      s.metrics = { ...s.metrics, [name]: [...series, { step, value }] };
      break;
    }
    case "checkpoint":
      s.checkpoints = [...s.checkpoints, { step: num(e.step) ?? 0, path: str(e.path) ?? "" }];
      pushLog(s, { seq, level: "event", text: `checkpoint at step ${e.step}: ${e.path}` });
      break;
    case "eval": {
      const metrics: Record<string, number> = {};
      for (const [k, v] of Object.entries((e.metrics as Record<string, unknown>) ?? {})) {
        const n = num(v);
        if (n !== null) metrics[k] = n;
      }
      s.evals = [...s.evals, { suite: str(e.suite) ?? "?", step: num(e.step), metrics }];
      pushLog(s, { seq, level: "event", text: `eval ${e.suite}: ${JSON.stringify(metrics)}` });
      break;
    }
    case "artifact":
      s.artifacts = [...s.artifacts, { kind: str(e.kind) ?? "?", path: str(e.path), url: str(e.url) }];
      pushLog(s, { seq, level: "event", text: `artifact ${e.kind}: ${e.path ?? e.url}` });
      break;
    case "run.finished": {
      const st = str(e.status);
      if (st === "succeeded" || st === "failed" || st === "cancelled") s.status = st;
      s.error = str(e.error);
      pushLog(s, { seq, level: st === "failed" ? "error" : "event", text: `run ${st}${s.error ? `: ${s.error}` : ""}` });
      break;
    }
    case "validation": {
      const errors = Array.isArray(e.errors)
        ? (e.errors as { path?: unknown; message?: unknown }[]).map((x) => ({ path: String(x.path ?? ""), message: String(x.message ?? "") }))
        : [];
      s.validation = { ok: e.ok === true, errors };
      pushLog(s, { seq, level: e.ok === true ? "event" : "error", text: e.ok === true ? "job is valid" : `job is invalid (${errors.length} issue(s))` });
      for (const x of errors) pushLog(s, { seq, level: "error", text: `${x.path || "(job)"}: ${x.message}` });
      break;
    }
    case "plan": {
      const { schema_version: _v, run_id: _r, ts: _t, type: _ty, ...rest } = e;
      s.plan = rest as PlanResult;
      pushLog(s, { seq, level: "event", text: "plan received" });
      break;
    }
    case "status":
      s.totalSteps = num(e.total_steps) ?? s.totalSteps;
      pushLog(s, { seq, level: "event", text: `status: ${str(e.status)}` });
      break;
    default:
      // Unknown event types are ignored (contract rule); they stay in the stored history.
      break;
  }
}

/** Applies one runner item. Returns a new state object; items at or before `lastSeq` are skipped. */
export function applyItem(prev: RunState, seq: number, item: RunnerItem): RunState {
  if (item.kind === "reset") return emptyRun();
  if (seq <= prev.lastSeq) return prev;
  const s: RunState = { ...prev, lastSeq: seq };
  switch (item.kind) {
    case "event":
      applyEvent(s, seq, item.event);
      break;
    case "text":
      pushLog(s, { seq, level: item.stream, text: item.line });
      break;
    case "invalid":
      pushLog(s, { seq, level: "invalid", text: `unparsed line (${item.error}): ${item.line}` });
      break;
    case "exit":
      s.status = item.exit.status;
      s.exitCode = item.exit.code;
      s.notImplemented = item.exit.not_implemented === true;
      if (item.exit.error) s.error = item.exit.error;
      break;
  }
  return s;
}

/** Replays stored items (from the run history) into a state. */
export function replay(items: RunnerItem[]): RunState {
  return items.reduce((s, it, i) => applyItem(s, i, it), emptyRun());
}

/** The step of the newest training loss. */
export function currentStep(s: RunState): number | null {
  return s.metrics[METRICS.trainLoss]?.at(-1)?.step ?? null;
}

/** Metric names the contract fixes, in display order. */
export const METRICS = {
  trainLoss: "train/loss",
  evalLoss: "eval/loss",
  lr: "train/lr",
  gradNorm: "train/grad_norm",
  tokensPerSec: "train/tokens_per_sec",
} as const;
