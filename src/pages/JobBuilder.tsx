// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Job builder: a form and a YAML editor over the same text, validated against the job contract,
// with Validate / Plan / Run buttons that call `snek-tune <cmd> <job> --json`.

import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { CheckField, ConfirmDialog, Muted, Notice, Page, Row, Section, SelectField, TextField } from "../components/common";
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

/** Shown for a field that is not in the YAML; the contract's default applies. */
const DEFAULT = "default";

function JobField({ def, value, onChange, disabled }: { def: FieldDef; value: unknown; onChange: (v: unknown) => void; disabled?: boolean }) {
  if (def.kind === "bool") return <CheckField label={def.label} checked={value === true} disabled={disabled} onChange={onChange} />;
  if (def.kind === "select")
    return (
      <SelectField
        label={def.label}
        value={display(value) || DEFAULT}
        options={[DEFAULT, ...def.options!].map((o) => ({ value: o, label: o }))}
        disabled={disabled}
        onChange={(v) => onChange(v === DEFAULT ? undefined : v)}
      />
    );
  return (
    <TextField
      label={def.label}
      defaultValue={display(value)}
      key={display(value)}
      placeholder={def.placeholder}
      disabled={disabled}
      onBlur={(e) => {
        if (e.currentTarget.value !== display(value)) onChange(coerce(def.kind, e.currentTarget.value));
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
    />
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
  const [template, setTemplate] = useState<string | null>(null);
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

  const grid = "grid grid-cols-2 items-end gap-3";
  return (
    <Page title="Job builder">
      <Row>
        <SelectField
          inline
          label="Template"
          value={null}
          placeholder="Choose…"
          options={Object.entries(TEMPLATES).map(([k, t]) => ({ value: k, label: t.label }))}
          onChange={setTemplate}
        />
        <SelectField
          inline
          label="Connection"
          value={connId}
          options={[{ value: "local", label: "This machine" }, ...connections.map((c) => ({ value: c.id, label: `${c.name} (${c.kind})` }))]}
          onChange={chooseConnection}
        />
        <span className="flex-1" />
        <Button variant="outline" onClick={() => start("validate")} disabled={running}>
          Validate
        </Button>
        <Button variant="outline" onClick={() => start("plan")} disabled={running || parsed.issues.length > 0}>
          Plan
        </Button>
        <Button onClick={() => start("run")} disabled={running || parsed.issues.length > 0}>
          Run
        </Button>
      </Row>
      <ConfirmDialog
        open={template !== null}
        onClose={() => setTemplate(null)}
        title="Replace the current job?"
        description="The template replaces everything in the editor."
        action="Use template"
        onConfirm={() => template && setText(TEMPLATES[template].yaml)}
      />
      {mismatch && (
        <Notice tone="warning">
          The job's target is <code>{String(targetKind ?? "missing")}</code> but the selected connection is{" "}
          <code>{conn?.kind ?? "local"}</code>.{" "}
          <Button variant="link" size="xs" className="px-0" onClick={() => chooseConnection(connId)}>
            Rewrite the target block
          </Button>
        </Notice>
      )}
      {err && <Notice tone="error">{err}</Notice>}

      <div className="grid items-start gap-4 lg:grid-cols-[minmax(320px,420px)_1fr]">
        <div className="flex flex-col gap-3">
          {formOff && <Notice tone="warning">Fix the YAML syntax to use the form.</Notice>}
          <Section title="Job">
            <div className={grid}>
              <JobField disabled={formOff} def={{ path: ["name"], label: "Name", kind: "text", placeholder: "snek-<domain>-<base>-<version>" }} value={getAt(value, ["name"])} onChange={(v) => set(["name"], v)} />
              <SelectField
                label="Base source"
                disabled={formOff}
                value={display(baseSource) || null}
                options={[
                  { value: "hf", label: "Hugging Face" },
                  { value: "snek", label: "snek checkpoint" },
                ]}
                onChange={(v) => set(["base"], v === "snek" ? { source: "snek", path: "" } : { source: "hf", id: "" })}
              />
              {baseSource === "snek" ? (
                <JobField disabled={formOff} def={{ path: ["base", "path"], label: "Checkpoint dir", kind: "text", placeholder: "runs/small/ckpt" }} value={getAt(value, ["base", "path"])} onChange={(v) => set(["base", "path"], v)} />
              ) : (
                <JobField disabled={formOff} def={{ path: ["base", "id"], label: "Model id", kind: "text", placeholder: "Qwen/Qwen2.5-Coder-1.5B-Instruct" }} value={getAt(value, ["base", "id"])} onChange={(v) => set(["base", "id"], v)} />
              )}
              {(targetKind === "local" || targetKind === undefined) && (
                <JobField
                  disabled={formOff}
                  def={{ path: ["target", "device"], label: "Local device", kind: "select", options: ["auto", "cpu", "mps", "cuda"] }}
                  value={getAt(value, ["target", "device"])}
                  onChange={(v) => set(["target", "device"], v)}
                />
              )}
            </div>
          </Section>
          {(
            [
              ["Method", METHOD],
              ["Data", DATA],
              ["Training", TRAIN],
              ["Output", OUTPUT],
            ] as [string, FieldDef[]][]
          ).map(([legend, defs]) => (
            <Section key={legend} title={legend}>
              <div className={grid}>
                {defs.map((d) => (
                  <JobField
                    key={d.path.join(".")}
                    def={d}
                    disabled={formOff}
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
              </div>
            </Section>
          ))}
        </div>
        <div className="flex flex-col gap-2 lg:sticky lg:top-3">
          <Label htmlFor="job-yaml">Job YAML</Label>
          <Textarea id="job-yaml" spellCheck={false} className="min-h-[560px] font-mono text-xs md:text-xs" value={text} onChange={(e) => setText(e.target.value)} />
          <Notice tone={parsed.issues.length === 0 ? "ok" : "error"} role="status">
            {parsed.issues.length === 0 ? (
              "Valid against the job contract (schema_version 1)."
            ) : (
              <ul className="list-disc pl-5">
                {parsed.issues.map((i, n) => (
                  <li key={n}>
                    {i.line !== undefined && <Muted>line {i.line}: </Muted>}
                    <code>{i.path}</code> {i.message}
                  </li>
                ))}
              </ul>
            )}
          </Notice>
          <Muted>Relative paths resolve against {workdir || "the snek-tune working directory"} (Settings).</Muted>
        </div>
      </div>
      {live && session && <RunView state={live} title={`${live.name ?? jobName(value)}`} onCancel={() => api.cancelJob(session).catch((e) => setErr(errorText(e)))} />}
    </Page>
  );
}
