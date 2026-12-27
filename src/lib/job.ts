// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Job files: templates, YAML parsing, validation against the job contract and path edits that
// keep YAML comments.

import Ajv2020, { type ErrorObject } from "ajv/dist/2020";
import { isMap, isSeq, LineCounter, parseDocument, type Document } from "yaml";
import { jobSchema } from "../schema";

export type JobPath = (string | number)[];

export interface JobIssue {
  path: string;
  message: string;
  line?: number;
}

export interface ParsedJob {
  doc: Document | null;
  value: unknown;
  issues: JobIssue[];
  /** True when the YAML itself is broken (as opposed to a schema mismatch). */
  syntaxError: boolean;
}

// strict: false because the suite's schema carries pydantic's `discriminator` annotations.
const ajv = new Ajv2020({ allErrors: true, strict: false });
const validateJob = ajv.compile(jobSchema);

export const TEMPLATES: Record<string, { label: string; yaml: string }> = {
  "lora-code": {
    label: "LoRA on a code model",
    yaml: `# snek-tune job: LoRA on a third-party code model.
schema_version: 1
name: snek-xl-qwen2.5coder1.5b-v1
base: {source: hf, id: Qwen/Qwen2.5-Coder-1.5B-Instruct}
method: {kind: lora, rank: 16, alpha: 32, dropout: 0.0, targets: all-linear, rslora: false, dora: false}
data:
  train: [{path: data/xl/train.jsonl, weight: 1.0}]
  eval: [{path: data/xl/eval.jsonl}]
  template: base
train:
  lr: 2.0e-4
  epochs: 2
  max_steps: null
  seq_len: 2048
  batch_tokens: 32768
  warmup: 0.03
  schedule: cosine
  precision: auto
  seed: 1337
  max_minutes: null
target: {kind: local}
output:
  dir: runs/tune/snek-xl-qwen2.5coder1.5b-v1
  push: {hf_repo: hasircioglu/snek-xl-qwen2.5coder1.5b-v1, private: true}
  merge: false
evals: [xl-compile, regression-small]
`,
  },
  "full-snek": {
    label: "Full fine-tune of a small snek model",
    yaml: `# snek-tune job: full fine-tune of a small snek checkpoint.
schema_version: 1
name: snek-re-small-v1
base: {source: snek, path: runs/small/ckpt}
method: {kind: full}
data:
  train: [{path: data/re/train.jsonl}]
  eval: [{path: data/re/eval.jsonl}]
  template: snek
train:
  lr: 3.0e-4
  epochs: 1
  max_steps: null
  seq_len: 1024
  batch_tokens: 65536
  warmup: 0.05
  schedule: cosine
  precision: auto
  seed: 1337
  max_minutes: 120
target: {kind: local}
output:
  dir: runs/tune/snek-re-small-v1
  push: null
  merge: false
evals: [regression-small]
`,
  },
  "qlora-7b": {
    label: "QLoRA on a 7B code model (CUDA)",
    yaml: `# snek-tune job: 4-bit QLoRA, for a CUDA box (not supported on MPS).
schema_version: 1
name: snek-xl-qwen2.5coder7b-v1
base: {source: hf, id: Qwen/Qwen2.5-Coder-7B-Instruct}
method: {kind: qlora, rank: 64, alpha: 64, dropout: 0.05, targets: all-linear, rslora: true, dora: false}
data:
  train: [{path: data/xl/train.jsonl, weight: 1.0}]
  eval: [{path: data/xl/eval.jsonl}]
  template: base
train: {lr: 1.0e-4, epochs: 1, seq_len: 4096, batch_tokens: 65536, warmup: 0.03, schedule: cosine,
        precision: bf16, seed: 1337, eval_every: 100, save_every: 200}
target: {kind: local, device: cuda}
output: {dir: runs/tune/<name>, push: null, merge: true}
evals: [xl-compile]
`,
  },
};

function pathToString(path: JobPath): string {
  return path.length === 0 ? "(root)" : path.join(".");
}

function instancePath(err: ErrorObject): JobPath {
  return err.instancePath
    .split("/")
    .slice(1)
    .map((p) => p.replace(/~1/g, "/").replace(/~0/g, "~"))
    .map((p) => (/^\d+$/.test(p) ? Number(p) : p));
}

function describe(err: ErrorObject): { path: JobPath; message: string } {
  const path = instancePath(err);
  const p = err.params as Record<string, unknown>;
  switch (err.keyword) {
    case "required":
      return { path, message: `missing field \`${String(p.missingProperty)}\`` };
    case "additionalProperties":
      return { path, message: `unknown field \`${String(p.additionalProperty)}\`` };
    case "enum":
      return { path, message: `must be one of: ${(p.allowedValues as unknown[]).join(", ")}` };
    case "const":
      return { path, message: `must be ${JSON.stringify(p.allowedValue)}` };
    default:
      return { path, message: err.message ?? err.keyword };
  }
}

/** Tagged unions in the job schema: field, tag key, tag value -> `$defs` entry. */
const UNIONS: { field: string; tag: string; defs: Record<string, string> }[] = [
  { field: "base", tag: "source", defs: { hf: "HfBase", snek: "SnekBase" } },
  {
    field: "target",
    tag: "kind",
    defs: { local: "LocalTarget", ssh: "SshTarget", modal: "ModalTarget", runpod: "RunpodTarget" },
  },
];

/**
 * A failing `oneOf` reports every branch. Keep only the errors of the branch the tag selects,
 * or one clear message when the tag itself is wrong.
 */
function narrowUnions(errors: ErrorObject[], value: unknown): ErrorObject[] {
  let out = errors.filter((e) => e.keyword !== "oneOf");
  for (const u of UNIONS) {
    const prefix = `/${u.field}`;
    const inUnion = (e: ErrorObject) => e.instancePath === prefix || e.instancePath.startsWith(`${prefix}/`);
    if (!out.some(inUnion)) continue;
    const tag = getAt(value, [u.field, u.tag]);
    const def = typeof tag === "string" ? u.defs[tag] : undefined;
    out = out.filter((e) => !inUnion(e) || (def !== undefined && e.schemaPath.includes(`/$defs/${def}/`)));
    if (def === undefined) {
      out.push({
        instancePath: `${prefix}/${u.tag}`,
        schemaPath: "#",
        keyword: "enum",
        params: { allowedValues: Object.keys(u.defs) },
        message: "",
      } as ErrorObject);
    }
  }
  return out.length > 0 ? out : errors;
}

function lineOf(doc: Document, counter: LineCounter, path: JobPath): number | undefined {
  for (let n = path.length; n >= 0; n--) {
    const node = doc.getIn(path.slice(0, n), true) as { range?: [number, number, number] } | undefined;
    if (node && node.range) return counter.linePos(node.range[0]).line;
  }
  return undefined;
}

/** Parses and validates a job. Never throws. */
export function parseJob(text: string): ParsedJob {
  const counter = new LineCounter();
  const doc = parseDocument(text, { lineCounter: counter, prettyErrors: true });
  if (doc.errors.length > 0) {
    return {
      doc: null,
      value: undefined,
      syntaxError: true,
      issues: doc.errors.map((e) => ({
        path: "(yaml)",
        message: e.message.split("\n")[0],
        line: e.linePos?.[0]?.line,
      })),
    };
  }
  const value = doc.toJS();
  if (validateJob(value)) return { doc, value, issues: [], syntaxError: false };

  const seen = new Set<string>();
  const issues: JobIssue[] = [];
  const errors = validateJob.errors ?? [];
  const useful = narrowUnions(errors, value);
  for (const e of useful) {
    const d = describe(e);
    const key = `${pathToString(d.path)}|${d.message}`;
    if (seen.has(key)) continue;
    seen.add(key);
    issues.push({ path: pathToString(d.path), message: d.message, line: lineOf(doc, counter, d.path) });
  }
  return { doc, value, issues, syntaxError: false };
}

/** Reads a value at a path from a parsed job value. */
export function getAt(value: unknown, path: JobPath): unknown {
  let cur: unknown = value;
  for (const k of path) {
    if (cur === null || typeof cur !== "object") return undefined;
    cur = (cur as Record<string | number, unknown>)[k];
  }
  return cur;
}

/** Sets a value in the YAML text, keeping comments and layout where possible. */
export function setInYaml(text: string, path: JobPath, value: unknown): string {
  const doc = parseDocument(text);
  if (doc.errors.length > 0) throw new Error("fix the YAML errors before using the form");
  if (value === undefined) {
    doc.deleteIn(path);
  } else {
    // Create missing or scalar parents (e.g. `push: null`): a list before a numeric key,
    // a map otherwise.
    for (let n = 1; n < path.length; n++) {
      const parent = doc.getIn(path.slice(0, n));
      if (parent === undefined || parent === null || (!isMap(parent) && !isSeq(parent))) {
        doc.setIn(path.slice(0, n), doc.createNode(typeof path[n] === "number" ? [] : {}));
      }
    }
    doc.setIn(path, value);
  }
  return doc.toString({ lineWidth: 0 });
}

/** Job name from a parsed value, for display and run records. */
export function jobName(value: unknown): string {
  const n = getAt(value, ["name"]);
  return typeof n === "string" ? n : "";
}

export interface ConnectionLike {
  id: string;
  kind: string;
  config?: Record<string, unknown>;
}

const TARGET_DEFS = UNIONS.find((u) => u.field === "target")!.defs;

/** Job-contract target fields of a kind, read from the schema; anything else stays in the app. */
export function targetFields(kind: string): string[] {
  const defs = jobSchema.$defs as unknown as Record<string, { properties: Record<string, unknown> }>;
  return Object.keys(defs[TARGET_DEFS[kind]]?.properties ?? {}).filter((k) => k !== "kind");
}
const INTEGER_FIELDS = new Set(["port", "volume_gb", "timeout_minutes"]);
/** App settings whose contract field has another name. */
const CONFIG_KEY: Record<string, string> = { identity: "identity_file" };

/** The Hugging Face repo a job pushes to, or null. */
export function pushTarget(yaml: string): { repo: string; private: boolean } | null {
  const push = getAt(parseJob(yaml).value, ["output", "push"]);
  const repo = getAt(push, ["hf_repo"]);
  return typeof repo === "string" && repo !== "" ? { repo, private: getAt(push, ["private"]) !== false } : null;
}

/**
 * The `target` block for a connection: only the contract's non-secret fields (secrets go to the
 * CLI through environment variables, never into the job). `keepDevice` carries a local device
 * choice over when the target stays local.
 */
export function targetFor(conn: ConnectionLike | null, keepDevice?: unknown): Record<string, unknown> {
  if (!conn || conn.kind === "local") {
    return typeof keepDevice === "string" && keepDevice !== "auto" ? { kind: "local", device: keepDevice } : { kind: "local" };
  }
  const t: Record<string, unknown> = { kind: conn.kind };
  for (const k of targetFields(conn.kind)) {
    const v = conn.config?.[CONFIG_KEY[k] ?? k];
    if (v === "" || v === null || v === undefined) continue;
    t[k] = INTEGER_FIELDS.has(k) ? Number(v) : v;
  }
  return t;
}
