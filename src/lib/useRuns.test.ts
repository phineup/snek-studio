// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RunnerItem, RunnerPayload } from "./runState";

let send: (p: RunnerPayload) => void = () => {};
const runItems = vi.fn<(s: string) => Promise<RunnerItem[]>>();
const activeRuns = vi.fn<() => Promise<string[]>>();
vi.mock("./api", () => ({
  api: {
    onRunner: async (fn: typeof send) => {
      send = fn;
      return () => {};
    },
    runItems,
    activeRuns,
  },
}));
const { useRuns } = await import("./useRuns");

const text = (line: string): RunnerItem => ({ kind: "text", stream: "stdout", line });
const lines = (h: { result: { current: ReturnType<typeof useRuns> } }, s: string) => h.result.current.sessions[s]?.logs.map((l) => l.text);

describe("useRuns", () => {
  beforeEach(() => {
    runItems.mockReset().mockResolvedValue([]);
    activeRuns.mockReset().mockResolvedValue([]);
  });

  it("loads runs that were active before the window listened", async () => {
    activeRuns.mockResolvedValue(["s"]);
    runItems.mockResolvedValue([text("a"), text("b")]);
    const h = renderHook(() => useRuns());
    await waitFor(() => expect(lines(h, "s")).toEqual(["a", "b"]));
    act(() => send({ session: "s", seq: 2, item: text("c") }));
    expect(lines(h, "s")).toEqual(["a", "b", "c"]);
    expect(runItems).toHaveBeenCalledTimes(1);
  });

  it("fills a gap from the store", async () => {
    const h = renderHook(() => useRuns());
    await waitFor(() => expect(activeRuns).toHaveBeenCalled());
    act(() => send({ session: "s", seq: 0, item: text("a") }));
    runItems.mockResolvedValue([text("a"), text("b"), text("c")]);
    act(() => send({ session: "s", seq: 2, item: text("c") }));
    await waitFor(() => expect(lines(h, "s")).toEqual(["a", "b", "c"]));
  });

  it("starts over on a reset", async () => {
    const h = renderHook(() => useRuns());
    await waitFor(() => expect(activeRuns).toHaveBeenCalled());
    act(() => {
      send({ session: "s", seq: 0, item: text("old") });
      send({ session: "s", seq: 0, item: { kind: "reset" } });
      send({ session: "s", seq: 0, item: text("new") });
    });
    expect(lines(h, "s")).toEqual(["new"]);
  });
});
