// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { MAX_COMPARED, metricNames, toggleSlot, type Slots } from "../lib/compare";
import { replay, type RunnerItem } from "../lib/runState";

const event = (e: Record<string, unknown>): RunnerItem => ({ kind: "event", event: { schema_version: 1, run_id: "r", ts: "t", type: "x", ...e } });
const metric = (name: string, step: number, value: number) => event({ type: "metric", name, step, value });
const ITEMS: Record<string, RunnerItem[]> = {
  a: [metric("train/loss", 1, 3), metric("train/loss", 2, 2), metric("eval/loss", 1, 2.5), metric("eval/loss", 2, 2.75), event({ type: "eval", suite: "xl-compile", step: 2, metrics: { rate: 0.5 } })],
  b: [metric("train/loss", 1, 4), event({ type: "eval", suite: "eval-loss", step: 1, metrics: { ppl: 9 } })],
};
const run = (id: string) => ({ id, mode: "run", job_name: `job-${id}`, status: "succeeded", started_at: 0, summary: null });
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  api: { runs: async () => [run("a"), run("b"), { ...run("p"), mode: "plan" }], runItems: async (s: string) => ITEMS[s] },
}));
const { ComparePage } = await import("./Compare");

describe("compare", () => {
  it("overlays the selected runs and tabulates their evals", async () => {
    const { container } = render(<ComparePage sessions={{}} />);
    fireEvent.click(await screen.findByLabelText(/job-a/));
    fireEvent.click(screen.getByLabelText(/job-b/));
    expect(screen.queryByLabelText(/job-p/)).toBeNull();
    const table = await screen.findByRole("table", { name: "Evals" });
    await within(table).findByText("job-b");
    expect(within(table).getAllByRole("columnheader").map((h) => h.textContent)).toEqual([
      "Run", "Steps", "Last train loss", "Best eval loss", "xl-compile rate", "eval-loss ppl",
    ]);
    expect(within(table).getAllByRole("row").slice(1).map((r) => within(r).getAllByRole("cell").map((c) => c.textContent))).toEqual([
      ["job-a", "2", "2.000", "2.500", "0.5000", "–"],
      ["job-b", "1", "4.000", "–", "–", "9.000"],
    ]);
    expect(container.querySelectorAll(".recharts-line")).toHaveLength(2);
    await userEvent.click(screen.getByRole("combobox", { name: "Metric" }));
    await userEvent.click(await screen.findByRole("option", { name: "eval/loss" }));
    expect(container.querySelectorAll(".recharts-line")).toHaveLength(1);
    fireEvent.click(screen.getByLabelText(/job-a/));
    expect(within(table).queryByText("job-a")).toBeNull();
  });

  it("keeps the colors of the other runs and stops at the limit", () => {
    let s: Slots = {};
    for (let i = 0; i <= MAX_COMPARED; i++) s = toggleSlot(s, `r${i}`);
    expect(Object.keys(s)).toHaveLength(MAX_COMPARED);
    s = toggleSlot(s, "r2");
    expect(s.r3).toBe(3);
    expect(toggleSlot(s, "new").new).toBe(2);
  });

  it("orders contract metrics first", () => {
    expect(metricNames([replay([metric("zeta", 1, 1), metric("train/lr", 1, 1), metric("train/loss", 1, 1)])])).toEqual(["train/loss", "train/lr", "zeta"]);
  });
});
