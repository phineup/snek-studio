// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { downsample, LossChart, nearest, toRows } from "./LossChart";

const pts = (n: number) => Array.from({ length: n }, (_, i) => ({ step: i * 10, value: 3 - i * 0.01 }));

describe("LossChart", () => {
  it("draws one line per non-empty series with the last value in the legend", () => {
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
    expect(container.querySelectorAll(".recharts-line")).toHaveLength(2);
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

  it("finds the nearest point for the hover readout", () => {
    const p = [{ step: 10, value: 1 }, { step: 20, value: 2 }, { step: 40, value: 3 }];
    expect([-5, 14, 16, 31, 99].map((s) => nearest(p, s)?.step)).toEqual([10, 10, 20, 40, 40]);
    expect(nearest([], 1)).toBeNull();
  });

  it("merges series that log at different steps into ordered rows", () => {
    const a = { name: "a", color: "x", points: [{ step: 1, value: 5 }, { step: 3, value: 4 }] };
    const b = { name: "b", color: "y", points: [{ step: 2, value: 9 }, { step: 3, value: 8 }] };
    expect(toRows([a, b])).toEqual([{ step: 1, s0: 5 }, { step: 2, s1: 9 }, { step: 3, s0: 4, s1: 8 }]);
  });
});
