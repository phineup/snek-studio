// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { replay, type RunnerItem } from "../lib/runState";
import { RunView } from "./RunView";

const event = (e: Record<string, unknown>): RunnerItem => ({ kind: "event", event: { schema_version: 1, run_id: null, ts: "t", type: "x", ...e } });

describe("RunView", () => {
  it("shows exit code 3 as missing support, not as a failure", () => {
    const state = replay([
      event({ type: "log", level: "error", message: "target runpod is not implemented yet" }),
      { kind: "exit", exit: { code: 3, cancelled: false, status: "failed", error: "not implemented yet in snek-tune (exit 3)", not_implemented: true } },
    ]);
    const { container } = render(<RunView state={state} />);
    expect(screen.getByText("not available yet")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("target runpod is not implemented yet");
    expect(container.querySelector("[role=alert], [data-state=failed]")).toBeNull();
  });

  it("shows progress once the step count is known", () => {
    const state = replay([
      event({ type: "stage", name: "train", total_steps: 200 }),
      event({ type: "metric", name: "train/loss", step: 50, value: 1 }),
    ]);
    render(<RunView state={state} />);
    const bar = screen.getByRole("progressbar", { name: "step 50 / 200" });
    expect([bar.getAttribute("aria-valuenow"), bar.getAttribute("aria-valuemax")]).toEqual(["50", "200"]);
  });
});
