// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { describe, expect, it } from "vitest";
import { getAt, jobName, parseJob, setInYaml, targetFor, TEMPLATES } from "./job";

const base = TEMPLATES["lora-code"].yaml;

describe("parseJob", () => {
  it("accepts every template", () => {
    for (const [k, t] of Object.entries(TEMPLATES)) {
      const r = parseJob(t.yaml);
      expect(r.issues, k).toEqual([]);
    }
  });

  it("reports YAML syntax errors with a line", () => {
    const r = parseJob("name: a\nbase: {source: hf\n");
    expect(r.syntaxError).toBe(true);
    expect(r.issues[0].line).toBeGreaterThan(0);
  });

  it("rejects unknown keys, so secrets cannot sit in a job", () => {
    const r = parseJob(base + "hf_token: abc\n");
    expect(r.issues).toContainEqual(expect.objectContaining({ path: "(root)", message: "unknown field `hf_token`" }));
  });

  it("narrows union errors to the selected target kind", () => {
    const r = parseJob(base.replace("target: {kind: local}", "target: {kind: ssh}"));
    expect(r.issues).toEqual([expect.objectContaining({ path: "target", message: "missing field `host`" })]);
    expect(r.issues[0].line).toBe(base.split("\n").findIndex((l) => l.startsWith("target:")) + 1);
  });

  it("explains a wrong target kind once", () => {
    const r = parseJob(base.replace("target: {kind: local}", "target: {kind: vast}"));
    expect(r.issues).toEqual([expect.objectContaining({ path: "target.kind", message: "must be one of: local, ssh, modal, runpod" })]);
  });

  it("checks field types and ranges", () => {
    const r = parseJob(base.replace("rank: 16", "rank: 0").replace("schedule: cosine", "schedule: wavy"));
    const paths = r.issues.map((i) => i.path);
    expect(paths).toContain("method.rank");
    expect(paths).toContain("train.schedule");
  });

  it("requires name, base and data", () => {
    const r = parseJob("schema_version: 1\n");
    expect(r.issues.map((i) => i.message).sort()).toEqual(["missing field `base`", "missing field `data`", "missing field `name`"]);
  });
});

describe("setInYaml", () => {
  it("keeps comments and edits nested values", () => {
    const out = setInYaml(base, ["train", "lr"], 1e-4);
    expect(out).toContain("# snek-tune job: LoRA");
    expect(getAt(parseJob(out).value, ["train", "lr"])).toBe(1e-4);
  });

  it("deletes a value with undefined", () => {
    const out = setInYaml(base, ["evals"], undefined);
    expect(getAt(parseJob(out).value, ["evals"])).toBeUndefined();
  });

  it("replaces a null parent with a map", () => {
    const out = setInYaml("name: x\noutput: {push: null}\n", ["output", "push", "hf_repo"], "me/x");
    expect(getAt(parseJob(out).value, ["output", "push"])).toEqual({ hf_repo: "me/x" });
  });

  it("creates a list for a numeric key", () => {
    const out = setInYaml("name: x\ndata: {train: [{path: a}]}\n", ["data", "eval", 0, "path"], "b");
    expect(getAt(parseJob(out).value, ["data", "eval"])).toEqual([{ path: "b" }]);
  });

  it("refuses to edit broken YAML", () => {
    expect(() => setInYaml("a: [", ["a"], 1)).toThrow();
  });
});

describe("targetFor", () => {
  it("copies only contract fields", () => {
    const t = targetFor({
      id: "c",
      kind: "ssh",
      config: { host: "gpu", port: "2222", user: "me", identity_file: "~/.ssh/id", api_key: "nope", workdir: "" },
    });
    expect(t).toEqual({ kind: "ssh", host: "gpu", port: 2222, user: "me", identity: "~/.ssh/id" });
  });

  it("builds local and provider targets", () => {
    expect(targetFor(null)).toEqual({ kind: "local" });
    expect(targetFor(null, "mps")).toEqual({ kind: "local", device: "mps" });
    expect(targetFor({ id: "r", kind: "runpod", config: { gpu_type: "A40", volume_gb: "80", cloud: "secure" } })).toEqual({
      kind: "runpod",
      gpu_type: "A40",
      volume_gb: 80,
      cloud: "secure",
    });
  });

  it("produces targets the schema accepts", () => {
    const t = targetFor({ id: "m", kind: "modal", config: { gpu: "H100", timeout_minutes: "30" } });
    const yaml = setInYaml(base, ["target"], t);
    expect(parseJob(yaml).issues).toEqual([]);
    expect(jobName(parseJob(yaml).value)).toBe("snek-xl-qwen2.5coder1.5b-v1");
  });
});
