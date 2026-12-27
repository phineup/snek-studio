// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

const run = (id: string, push: string) => ({
  id, mode: "run", job_name: `job-${id}`, status: "succeeded", started_at: 0, cli_run_id: `cli-${id}`, summary: null,
  job_yaml: `name: job-${id}\noutput: {push: ${push}}\n`,
});
const art = (id: number, s: string, kind: string, exists = true) => ({
  id, session: s, run_session: s, job_name: `job-${s}`, kind, path: `/runs/${s}/${kind}`, url: null, exists, size: exists ? 2048 : null, created_at: 0,
});
const push = vi.fn(async () => "s-push");
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  api: {
    runs: async () => [run("a", "{hf_repo: me/a}"), run("b", "null")],
    artifacts: async () => [art(1, "a", "adapter"), art(2, "a", "model-card"), art(3, "b", "merged-model", false)],
    settings: async () => ({ hf_token_set: false }),
    push,
  },
}));
const { ArtifactsPage } = await import("./Artifacts");

describe("ArtifactsPage", () => {
  it("lists adapters and models per run", async () => {
    render(<ArtifactsPage sessions={{}} track={() => {}} />);
    expect(await screen.findByText("/runs/a/adapter")).toBeTruthy();
    expect(screen.getByText("2.0 KB")).toBeTruthy();
    expect(screen.getByText("missing")).toBeTruthy();
    expect(screen.queryByText("/runs/a/model-card")).toBeNull();
    fireEvent.click(screen.getByLabelText("Show model cards"));
    expect(screen.getByText("/runs/a/model-card")).toBeTruthy();
    expect(await screen.findByText(/the job has no/)).toBeTruthy();
  });

  it("pushes only after a confirmation that names the repo", async () => {
    const track = vi.fn();
    render(<ArtifactsPage sessions={{}} track={track} />);
    const button = await screen.findByRole("button", { name: "Push to me/a" });
    fireEvent.click(button);
    expect(await screen.findByText(/to the private Hugging Face repo me\/a/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Keep as is" }));
    expect(push).not.toHaveBeenCalled();
    fireEvent.click(button);
    fireEvent.click(await screen.findByRole("button", { name: "Upload" }));
    await waitFor(() => expect(track).toHaveBeenCalledWith("s-push"));
    expect(push).toHaveBeenCalledWith("a");
  });
});
