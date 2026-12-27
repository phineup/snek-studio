// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Job builder: a form and a YAML editor over the same text, validated against the job contract,
// with Validate / Plan / Run buttons that call `snek-tune <cmd> <job> --json`.

import { useEffect, useMemo, useState } from "react";
import { RunView } from "../components/RunView";
import { api, errorText, type Connection } from "../lib/api";
import { getAt, jobName, parseJob, setInYaml, targetFor, TEMPLATES, type JobPath } from "../lib/job";
import type { RunState } from "../lib/runState";

type FieldKind = "text" | "int" | "num" | "bool" | "select" | "nullable-int" | "nullable-num" | "list";

interface FieldDef {
  path: JobPath;
  label: string;
  kind: FieldKind;
  options?: string[];
  placeholder?: string;
}

const METHOD: FieldDef[] = [
  { path: ["method", "kind"], label: "Method", kind: "select", options: ["lora", "qlora", "full"] },
  { path: ["method", "rank"], label: "Rank", kind: "int" },
  { path: ["method", "alpha"], label: "Alpha", kind: "num" },
  { path: ["method", "dropout"], label: "Dropout", kind: "num" },
  { path: ["method", "targets"], label: "Target modules", kind: "text", placeholder: "all-linear or q_proj,v_proj" },
  { path: ["method", "rslora"], label: "rsLoRA", kind: "bool" },
  { path: ["method", "dora"], label: "DoRA", kind: "bool" },
];

const DATA: FieldDef[] = [
  { path: ["data", "train", 0, "path"], label: "Train file", kind: "text", placeholder: "data/xl/train.jsonl" },
  { path: ["data", "eval", 0, "path"], label: "Eval file", kind: "text", placeholder: "data/xl/eval.jsonl" },
  { path: ["data", "template"], label: "Chat template", kind: "select", options: ["base", "snek"] },
];

const TRAIN: FieldDef[] = [
  { path: ["train", "lr"], label: "Learning rate", kind: "num" },
  { path: ["train", "epochs"], label: "Epochs", kind: "num" },
  { path: ["train", "max_steps"], label: "Max steps", kind: "nullable-int", placeholder: "none" },
  { path: ["train", "seq_len"], label: "Sequence length", kind: "int" },
  { path: ["train", "batch_tokens"], label: "Batch tokens", kind: "int" },
  { path: ["train", "warmup"], label: "Warmup (fraction)", kind: "num" },
  { path: ["train", "schedule"], label: "Schedule", kind: "select", options: ["cosine", "linear", "constant"] },
  { path: ["train", "precision"], label: "Precision", kind: "select", options: ["auto", "fp32", "bf16", "fp16"] },
  { path: ["train", "seed"], label: "Seed", kind: "int" },
  { path: ["train", "max_minutes"], label: "Max minutes", kind: "nullable-num", placeholder: "none" },
  { path: ["train", "eval_every"], label: "Eval every (steps)", kind: "nullable-int", placeholder: "end only" },
  { path: ["train", "save_every"], label: "Save every (steps)", kind: "nullable-int", placeholder: "end only" },
];

const OUTPUT: FieldDef[] = [
  { path: ["output", "dir"], label: "Output dir", kind: "text", placeholder: "run directory" },
  { path: ["output", "merge"], label: "Also write merged model", kind: "bool" },
  { path: ["output", "push", "hf_repo"], label: "Push to HF repo", kind: "text", placeholder: "none" },
  { path: ["evals"], label: "Evals", kind: "list", placeholder: "xl-compile, regression-small" },
];

/** Converts a form input string to the YAML value for a field kind. */
export function coerce(kind: FieldKind, raw: string | boolean): unknown {
  if (kind === "bool") return Boolean(raw);
  const s = String(raw).trim();
  switch (kind) {
    case "int":
    case "num":
      return s === "" ? undefined : Number(s);
    case "nullable-int":
    case "nullable-num":
      return s === "" ? null : Number(s);
    case "list":
      return s === "" ? [] : s.split(",").map((x) => x.trim()).filter(Boolean);
    case "text":
      if (s.includes(",") && !s.includes("/")) return s.split(",").map((x) => x.trim()).filter(Boolean);
      return s === "" ? undefined : s;
    default:
      return s === "" ? undefined : s;
  }
}

function display(v: unknown): string {
  if (v === null || v === undefined) return "";
  if (Array.isArray(v)) return v.join(", ");
  return String(v);
}

function Field({ def, value, onChange, disabled }: { def: FieldDef; value: unknown; onChange: (v: unknown) => void; disabled?: boolean }) {
  const id = def.path.join(".");
  if (def.kind === "bool")
    return (
      <label className="check">
        <input id={id} type="checkbox" checked={value === true} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
        {def.label}
      </label>
    );
  return (
    <label htmlFor={id}>
      {def.label}
      {def.kind === "select" ? (
        <select id={id} value={display(value)} disabled={disabled} onChange={(e) => onChange(e.target.value || undefined)}>
          <option value="">default</option>
          {def.options!.map((o) => (
            <option key={o}>{o}</option>
          ))}
        </select>
      ) : (
        <input
          id={id}
          defaultValue={display(value)}
          key={display(value)}
          placeholder={def.placeholder}
          disabled={disabled}
          onBlur={(e) => {
            if (e.target.value !== display(value)) onChange(coerce(def.kind, e.target.value));
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
          }}
        />
      )}
    </label>
  );
}

interface Props {
  connections: Connection[];
  sessions: Record<string, RunState>;
  track: (session: string) => void;
}

const DRAFT_KEY = "snek-studio.job-draft";

export function JobBuilderPage({ connections, sessions, track }: Props) {
  const [text, setText] = useState<string>(() => {
    try {
      return localStorage.getItem(DRAFT_KEY) ?? TEMPLATES["lora-code"].yaml;
    } catch {
      return TEMPLATES["lora-code"].yaml;
    }
  });
  const [connId, setConnId] = useState<string>("local");
  const [session, setSession] = useState<string | null>(null);
  const [err, setErr] = useState<string>();
  const [workdir, setWorkdir] = useState<string>("");

  useEffect(() => {
    try {
      localStorage.setItem(DRAFT_KEY, text);
    } catch {
      /* storage unavailable */
    }
  }, [text]);
  useEffect(() => {
    api.settings().then((s) => setWorkdir(s.resolved_workdir)).catch(() => {});
  }, []);

  const parsed = useMemo(() => parseJob(text), [text]);
  const value = parsed.value;
  const conn = connections.find((c) => c.id === connId) ?? null;

  const set = (path: JobPath, v: unknown) => {
    try {
      setText(setInYaml(text, path, v));
      setErr(undefined);
    } catch (e) {
      setErr(errorText(e));
    }
  };

  const chooseConnection = (id: string) => {
    setConnId(id);
    const c = connections.find((x) => x.id === id) ?? null;
    set(["target"], targetFor(c, getAt(value, ["target", "device"])));
  };

  const start = (mode: "validate" | "plan" | "run") => {
    setErr(undefined);
    api
      .startJob({ mode, yaml: text, job_name: jobName(value), connection_id: connId === "local" ? null : connId })
      .then((s) => {
        track(s);
        setSession(s);
      })
      .catch((e) => setErr(errorText(e)));
  };

  const baseSource = getAt(value, ["base", "source"]);
  const targetKind = getAt(value, ["target", "kind"]);
  const mismatch = (conn?.kind ?? "local") !== (targetKind ?? "local");
  const live = session ? sessions[session] : undefined;
  const running = live?.status === "running";
  const formOff = parsed.syntaxError;

  return (
    <div className="page builder">
      <h1>Job builder</h1>
      <div className="row">
        <label>
          Template{" "}
          <select
            aria-label="Template"
            value=""
            onChange={(e) => {
              if (e.target.value && window.confirm("Replace the current job with this template?")) setText(TEMPLATES[e.target.value].yaml);
            }}
          >
            <option value="">choose…</option>
            {Object.entries(TEMPLATES).map(([k, t]) => (
              <option key={k} value={k}>
                {t.label}
              </option>
            ))}
          </select>
        </label>
        <label>
          Connection{" "}
          <select aria-label="Connection" value={connId} onChange={(e) => chooseConnection(e.target.value)}>
            <option value="local">This machine</option>
            {connections.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} ({c.kind})
              </option>
            ))}
          </select>
        </label>
        <span className="spacer" />
        <button onClick={() => start("validate")} disabled={running}>
          Validate
        </button>
        <button onClick={() => start("plan")} disabled={running || parsed.issues.length > 0}>
          Plan
        </button>
        <button className="primary" onClick={() => start("run")} disabled={running || parsed.issues.length > 0}>
          Run
        </button>
      </div>
      {mismatch && (
        <div className="alert alert-warning">
          The job's target is <code>{String(targetKind ?? "missing")}</code> but the selected connection is{" "}
          <code>{conn?.kind ?? "local"}</code>. Pick the connection again to rewrite the target block.
        </div>
      )}
      {err && <div className="alert alert-error">{err}</div>}

      <div className="split">
        <div className="form">
          {formOff && <div className="alert alert-warning">Fix the YAML syntax to use the form.</div>}
          <fieldset disabled={formOff}>
            <legend>Job</legend>
            <Field def={{ path: ["name"], label: "Name", kind: "text", placeholder: "snek-<domain>-<base>-<version>" }} value={getAt(value, ["name"])} onChange={(v) => set(["name"], v)} />
            <label>
              Base source
              <select
                value={display(baseSource)}
                onChange={(e) => set(["base"], e.target.value === "snek" ? { source: "snek", path: "" } : { source: "hf", id: "" })}
              >
                <option value="hf">Hugging Face</option>
                <option value="snek">snek checkpoint</option>
              </select>
            </label>
            {baseSource === "snek" ? (
              <Field def={{ path: ["base", "path"], label: "Checkpoint dir", kind: "text", placeholder: "runs/small/ckpt" }} value={getAt(value, ["base", "path"])} onChange={(v) => set(["base", "path"], v)} />
            ) : (
              <Field def={{ path: ["base", "id"], label: "Model id", kind: "text", placeholder: "Qwen/Qwen2.5-Coder-1.5B-Instruct" }} value={getAt(value, ["base", "id"])} onChange={(v) => set(["base", "id"], v)} />
            )}
            {targetKind === "local" || targetKind === undefined ? (
              <Field
                def={{ path: ["target", "device"], label: "Local device", kind: "select", options: ["auto", "cpu", "mps", "cuda"] }}
                value={getAt(value, ["target", "device"])}
                onChange={(v) => set(["target", "device"], v)}
              />
            ) : null}
          </fieldset>
          {[
            ["Method", METHOD],
            ["Data", DATA],
            ["Training", TRAIN],
            ["Output", OUTPUT],
          ].map(([legend, defs]) => (
            <fieldset key={legend as string} disabled={formOff}>
              <legend>{legend as string}</legend>
              {(defs as FieldDef[]).map((d) => (
                <Field
                  key={d.path.join(".")}
                  def={d}
                  value={getAt(value, d.path)}
                  onChange={(v) => {
                    const idx = d.path.findIndex((p) => typeof p === "number");
                    if (d.path[0] === "output" && d.path[1] === "push") {
                      set(["output", "push"], v === undefined ? null : { hf_repo: v, private: true });
                    } else if (v === undefined && idx > 0) {
                      // Clearing the only file of a list removes the list (e.g. no eval file).
                      set(d.path.slice(0, idx), undefined);
                    } else set(d.path, v);
                  }}
                />
              ))}
            </fieldset>
          ))}
        </div>
        <div className="editor">
          <textarea aria-label="Job YAML" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
          <div className={`issues ${parsed.issues.length === 0 ? "ok" : ""}`} aria-live="polite">
            {parsed.issues.length === 0 ? (
              <span>Valid against the job contract (schema_version 1).</span>
            ) : (
              <ul>
                {parsed.issues.map((i, n) => (
                  <li key={n}>
                    {i.line !== undefined && <span className="muted">line {i.line}: </span>}
                    <code>{i.path}</code> {i.message}
                  </li>
                ))}
              </ul>
            )}
            <div className="muted small">Relative paths resolve against {workdir || "the snek-tune working directory"} (Settings).</div>
          </div>
        </div>
      </div>
      {live && session && <RunView state={live} title={`${live.name ?? jobName(value)}`} onCancel={() => api.cancelJob(session).catch((e) => setErr(errorText(e)))} />}
    </div>
  );
}
