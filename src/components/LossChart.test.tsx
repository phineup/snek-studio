// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { downsample, extent, LossChart } from "./LossChart";

const pts = (n: number) => Array.from({ length: n }, (_, i) => ({ step: i * 10, value: 3 - i * 0.01 }));

describe("LossChart", () => {
  it("draws one path per non-empty series with the last value in the legend", () => {
    const { container } = render(
      <LossChart
        title="Loss"
        series={[
          { name: "train/loss", points: pts(50), color: "red" },
          { name: "eval/loss", points: [{ step: 100, value: 2.5 }], color: "blue", dashed: true },
          { name: "empty", points: [], color: "green" },
        ]}
      />,
    );
    expect(container.querySelectorAll("path[data-series]")).toHaveLength(2);
    expect(container.querySelector('path[data-series="eval/loss"]')?.getAttribute("stroke-dasharray")).toBe("6 4");
    expect(screen.getByText("2.51")).toBeTruthy();
    expect(screen.queryByText("empty")).toBeNull();
  });

  it("shows an empty state", () => {
    render(<LossChart series={[{ name: "x", points: [], color: "red" }]} empty="Waiting for metrics" />);
    expect(screen.getByText("Waiting for metrics")).toBeTruthy();
  });

  it("downsamples long series and keeps the last point", () => {
    const d = downsample(pts(10000), 100);
    expect(d).toHaveLength(100);
    expect(d[99].step).toBe(99990);
    expect(downsample(pts(5), 100)).toHaveLength(5);
  });

  it("pads flat ranges", () => {
    const e = extent([{ name: "a", points: [{ step: 1, value: 2 }], color: "x" }])!;
    expect(e.x1).toBeGreaterThan(e.x0);
    expect(e.y1).toBeGreaterThan(e.y0);
  });
});
