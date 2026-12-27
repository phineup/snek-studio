// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { applyItem, emptyRun, METRICS, replay, type RunnerItem, type SuiteEvent } from "./runState";
import { reduceSessions } from "./useRuns";

function fixture(name: string): RunnerItem[] {
  const text = readFileSync(join(process.cwd(), "fixtures/events", name), "utf8");
  return text
    .split("\n")
    .filter((l) => l.trim() !== "")
    .map((l) => ({ kind: "event", event: JSON.parse(l) as SuiteEvent }));
}

const exit = (status: "succeeded" | "failed" | "cancelled", code: number, error: string | null = null): RunnerItem => ({
  kind: "exit",
  exit: { code, cancelled: status === "cancelled", status, error },
});

describe("run state", () => {
  it("folds a successful run", () => {
    const s = replay([...fixture("run-ok.jsonl"), exit("succeeded", 0)]);
    expect(s.status).toBe("succeeded");
    expect(s.name).toBe("snek-xl-qwen2.5coder1.5b-v1");
    expect(s.device).toBe("mps");
    expect(s.cliRunId).toBe("fake-run-0001");
    expect(s.metrics[METRICS.trainLoss]).toHaveLength(24);
    expect(s.metrics[METRICS.evalLoss].map((p) => p.step)).toEqual([80, 160, 240]);
    expect(s.evals[0]).toEqual({ suite: "eval-loss", step: 240, metrics: { loss: 2.0981, ppl: 8.151 } });
    expect(s.artifacts.map((a) => a.kind)).toEqual(["adapter", "model-card"]);
    expect(s.checkpoints.map((c) => c.step)).toEqual([80, 160]);
    expect(s.stage).toBe("save");
    expect(s.logs.some((l) => l.level === "warning")).toBe(true);
  });

  it("keeps the failure reason", () => {
    const s = replay([...fixture("run-fail.jsonl"), exit("failed", 1)]);
    expect(s.status).toBe("failed");
    expect(s.error).toContain("out of memory");
  });

  it("reads plan and validation results", () => {
    const p = replay([...fixture("plan.jsonl"), exit("succeeded", 0)]);
    expect(p.plan?.fits).toBe(true);
    expect(p.plan?.memory?.total).toBe(9281016320);
    expect(p.cliRunId).toBeNull();
    const v = replay([...fixture("validate-invalid.jsonl"), exit("failed", 2, "invalid job or arguments (exit 2)")]);
    expect(v.validation).toEqual({ ok: false, errors: [{ path: "data.train.0.path", message: "file not found: data/xl/train.jsonl" }] });
    expect(v.status).toBe("failed");
    expect(v.exitCode).toBe(2);
  });

  it("ignores unknown event types and duplicate seqs", () => {
    let s = emptyRun();
    s = applyItem(s, 0, { kind: "event", event: { schema_version: 1, run_id: "r", ts: "t", type: "future.thing", x: 1 } });
    expect(s.logs).toHaveLength(0);
    expect(s.lastSeq).toBe(0);
    const before = s;
    expect(applyItem(s, 0, { kind: "text", stream: "stderr", line: "dup" })).toBe(before);
    s = applyItem(s, 1, { kind: "invalid", line: "{bad", error: "eof" });
    expect(s.logs[0].level).toBe("invalid");
  });

  it("tracks several sessions", () => {
    let all = {};
    all = reduceSessions(all, { session: "a", seq: 0, item: { kind: "text", stream: "stdout", line: "x" } });
    all = reduceSessions(all, { session: "b", seq: 0, item: exit("cancelled", 4) });
    expect(Object.keys(all)).toEqual(["a", "b"]);
    expect((all as Record<string, { status: string }>).b.status).toBe("cancelled");
  });
});
