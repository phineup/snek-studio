// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RunRecord } from "../lib/api";
import { applyItem, emptyRun, type RunnerItem } from "../lib/runState";

const mock = {
  runs: vi.fn(),
  runItems: vi.fn(),
  registry: vi.fn(),
  attach: vi.fn(),
  reattach: vi.fn(),
  merge: vi.fn(),
};
vi.mock("../lib/api", async (orig) => ({ ...(await orig<typeof import("../lib/api")>()), api: mock }));
const { RunsPage, rowNumbers } = await import("./Runs");

const rec = (over: Partial<RunRecord>): RunRecord => ({
  id: "s1",
  mode: "run",
  job_name: "job-a",
  connection_id: null,
  job_yaml: "name: job-a",
  cli_run_id: "job-a-1",
  status: "succeeded",
  error: null,
  started_at: 0,
  finished_at: 60_000,
  parent_id: null,
  summary: { target: "local", step: 40, total_steps: 40, train_loss: 1.23456, best_eval_loss: 1.5 },
  ...over,
});
const event = (e: Record<string, unknown>): RunnerItem => ({ kind: "event", event: { schema_version: 1, run_id: "job-a-1", ts: "t", type: "x", ...e } });
const adapter = event({ type: "artifact", kind: "adapter", path: "/runs/a/adapter", url: null });

describe("RunsPage", () => {
  beforeEach(() => {
    for (const f of Object.values(mock)) f.mockReset();
    mock.runs.mockResolvedValue([rec({}), rec({ id: "s2", mode: "plan", job_name: "job-b" })]);
    mock.runItems.mockResolvedValue([adapter]);
  });

  it("lists training runs with their summary and hides other commands", async () => {
    render(<RunsPage connections={[]} sessions={{}} track={() => {}} />);
    expect(await screen.findByText("40 / 40")).toBeTruthy();
    expect(screen.getByText("1.235")).toBeTruthy();
    expect(screen.getByText("60 s")).toBeTruthy();
    expect(screen.queryByText("job-b")).toBeNull();
    fireEvent.click(screen.getByLabelText(/Show validate/));
    expect(screen.getByText("job-b")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Filter runs"), { target: { value: "job-b" } });
    expect(screen.queryByText("job-a")).toBeNull();
  });

  it("merges the adapter of a finished run", async () => {
    mock.merge.mockResolvedValue("s9");
    const track = vi.fn();
    render(<RunsPage connections={[]} sessions={{}} track={track} />);
    fireEvent.click(await screen.findByText("job-a"));
    fireEvent.click(await screen.findByText("Merge adapter"));
    fireEvent.change(screen.getByLabelText("Output directory"), { target: { value: "/out" } });
    fireEvent.click(screen.getByText("Start merge"));
    await waitFor(() => expect(track).toHaveBeenCalledWith("s9"));
    expect(mock.merge).toHaveBeenCalledWith({ session: "s1", adapter: "/runs/a/adapter", out: "/out", base: undefined });
  });

  it("offers to reattach a lost run", async () => {
    mock.runs.mockResolvedValue([rec({ status: "lost", error: "log stream ended" })]);
    mock.reattach.mockResolvedValue(undefined);
    render(<RunsPage connections={[]} sessions={{}} track={() => {}} />);
    fireEvent.click(await screen.findByText("job-a"));
    expect(await screen.findByText("log stream ended")).toBeTruthy();
    fireEvent.click(screen.getByText("Reattach"));
    expect(mock.reattach).toHaveBeenCalledWith("s1");
  });

  it("adds registry runs that the app does not have", async () => {
    const status = (run_id: string) => ({ schema_version: 1, run_id, ts: "t", type: "status", status: "running", target: "local" });
    mock.registry.mockResolvedValue([
      { status: status("known"), session: "s1" },
      { status: status("outside"), session: null },
    ]);
    mock.attach.mockResolvedValue("s7");
    const track = vi.fn();
    render(<RunsPage connections={[]} sessions={{}} track={track} />);
    fireEvent.click(screen.getByText("Look for runs"));
    expect(await screen.findByText("outside")).toBeTruthy();
    expect(screen.queryByText("known")).toBeNull();
    fireEvent.click(screen.getByText("Add to history"));
    await waitFor(() => expect(track).toHaveBeenCalledWith("s7"));
    expect(mock.attach).toHaveBeenCalledWith("outside");
  });

  it("prefers live numbers and marks exit code 3", () => {
    let live = applyItem(emptyRun(), 0, event({ type: "metric", name: "train/loss", step: 7, value: 2 }));
    live = applyItem(live, 1, event({ type: "status", status: "running", total_steps: 90 }));
    expect(rowNumbers(rec({}), live)).toMatchObject({ status: "running", step: 7, total: 90, loss: 2, evalLoss: 1.5 });
    live = applyItem(live, 2, { kind: "exit", exit: { code: 3, cancelled: false, status: "failed", error: "x", not_implemented: true } });
    expect(rowNumbers(rec({}), live).notImplemented).toBe(true);
  });
});
