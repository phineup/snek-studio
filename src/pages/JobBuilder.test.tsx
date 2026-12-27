// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const startJob = vi.fn(async () => "s-1");
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  api: {
    settings: vi.fn(async () => ({ resolved_workdir: "/work" })),
    startJob,
    cancelJob: vi.fn(async () => {}),
  },
}));

const { JobBuilderPage, coerce } = await import("./JobBuilder");

const conns = [{ id: "ssh-1", kind: "ssh" as const, name: "box", config: { host: "gpu.lan", port: 22 }, secret_keys: [], created_at: 0, updated_at: 0 }];

describe("JobBuilderPage", () => {
  beforeEach(() => {
    localStorage.clear();
    startJob.mockClear();
  });

  it("shows schema issues from the YAML editor and blocks Run", async () => {
    render(<JobBuilderPage connections={conns} sessions={{}} track={() => {}} />);
    expect(screen.getByText(/Valid against the job contract/)).toBeTruthy();
    const editor = screen.getByLabelText("Job YAML") as HTMLTextAreaElement;
    fireEvent.change(editor, { target: { value: editor.value.replace("rank: 16", "rank: -1") } });
    expect(screen.getByText("method.rank")).toBeTruthy();
    expect((screen.getByText("Run") as HTMLButtonElement).disabled).toBe(true);
  });

  it("writes the connection into the target block and starts a plan", async () => {
    const track = vi.fn();
    render(<JobBuilderPage connections={conns} sessions={{}} track={track} />);
    fireEvent.change(screen.getByLabelText("Connection"), { target: { value: "ssh-1" } });
    const yaml = (screen.getByLabelText("Job YAML") as HTMLTextAreaElement).value;
    expect(yaml).toMatch(/target: \{ kind: ssh, host: gpu\.lan, port: 22 \}|kind: ssh/);
    await act(async () => {
      fireEvent.click(screen.getByText("Plan"));
    });
    expect(startJob).toHaveBeenCalledWith(expect.objectContaining({ mode: "plan", connection_id: "ssh-1", job_name: "snek-xl-qwen2.5coder1.5b-v1" }));
    expect(track).toHaveBeenCalledWith("s-1");
  });

  it("coerces form values", () => {
    expect(coerce("nullable-int", "")).toBeNull();
    expect(coerce("int", "12")).toBe(12);
    expect(coerce("list", "a, b")).toEqual(["a", "b"]);
    expect(coerce("text", "q_proj,v_proj")).toEqual(["q_proj", "v_proj"]);
    expect(coerce("text", "data/a.jsonl")).toBe("data/a.jsonl");
  });
});
