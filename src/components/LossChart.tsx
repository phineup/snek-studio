// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Line chart for loss and other metric curves, on the shadcn/ui chart.

import { useMemo } from "react";
import { CartesianGrid, Line, LineChart, XAxis, YAxis } from "recharts";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ChartContainer, ChartTooltip, ChartTooltipContent, type ChartConfig } from "@/components/ui/chart";
import type { Point } from "../lib/runState";

export interface Series {
  /** Unique key when names can repeat (runs of the same job). */
  id?: string;
  name: string;
  points: Point[];
  color: string;
  dashed?: boolean;
}

interface Props {
  series: Series[];
  height?: number;
  title?: string;
  empty?: string;
}

/** Even-stride downsampling that always keeps the last point. */
export function downsample(points: Point[], max: number): Point[] {
  if (points.length <= max) return points;
  const stride = points.length / max;
  const out: Point[] = [];
  for (let i = 0; i < max - 1; i++) out.push(points[Math.floor(i * stride)]);
  out.push(points[points.length - 1]);
  return out;
}

export function fmt(v: number): string {
  const a = Math.abs(v);
  if (a !== 0 && (a < 1e-3 || a >= 1e5)) return v.toExponential(1);
  return Number(v.toPrecision(3)).toString();
}

/** The point closest to a step; points are ordered by step. */
export function nearest(points: Point[], step: number): Point | null {
  if (points.length === 0) return null;
  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (points[mid].step < step) lo = mid + 1;
    else hi = mid;
  }
  const before = points[lo - 1];
  return before && step - before.step <= points[lo].step - step ? before : points[lo];
}

type Row = { step: number } & Record<string, number>;

/** One row per step that any series has; series `i` is column `s<i>`. */
export function toRows(series: Series[]): Row[] {
  const rows = new Map<number, Row>();
  series.forEach((s, i) => {
    for (const p of s.points) {
      const row = rows.get(p.step) ?? ({ step: p.step } as Row);
      row[`s${i}`] = p.value;
      rows.set(p.step, row);
    }
  });
  return [...rows.values()].sort((a, b) => a.step - b.step);
}

export function LossChart({ series, height = 240, title, empty = "No data yet" }: Props) {
  const visible = useMemo(() => series.filter((s) => s.points.length > 0).map((s) => ({ ...s, points: downsample(s.points, 1000) })), [series]);
  const rows = useMemo(() => toRows(visible), [visible]);
  const config: ChartConfig = Object.fromEntries(visible.map((s, i) => [`s${i}`, { label: s.name, color: s.color }]));
  return (
    <Card size="sm" role="group" aria-label={title ?? "chart"}>
      {title && (
        <CardHeader>
          <CardTitle>{title}</CardTitle>
        </CardHeader>
      )}
      <CardContent className="flex flex-col gap-2">
        {visible.length === 0 ? (
          <div className="grid place-items-center text-sm text-muted-foreground" style={{ height }}>
            {empty}
          </div>
        ) : (
          <>
            <ChartContainer config={config} className="aspect-auto w-full" style={{ height }}>
              <LineChart data={rows} margin={{ top: 6, right: 12, bottom: 0, left: 0 }}>
                <CartesianGrid vertical={false} />
                <XAxis dataKey="step" type="number" domain={["dataMin", "dataMax"]} tickLine={false} axisLine={false} minTickGap={40} />
                <YAxis domain={["auto", "auto"]} tickFormatter={fmt} tickLine={false} axisLine={false} width={56} />
                <ChartTooltip
                  isAnimationActive={false}
                  content={({ active, label }) => {
                    const step = Number(label);
                    // Runs log at different steps: each shows its value nearest to the hovered one.
                    const payload = visible.map((s, i) => ({ name: `s${i}`, dataKey: `s${i}`, value: nearest(s.points, step)!.value, color: s.color, graphicalItemId: `s${i}` }));
                    return (
                      <ChartTooltipContent
                        active={active}
                        payload={payload}
                        labelFormatter={() => `step ${step.toLocaleString()}`}
                        formatter={(value, name) => {
                          const i = Number(String(name).slice(1));
                          const at = nearest(visible[i].points, step)!.step;
                          return (
                            <>
                              <span className="size-2.5 rounded-[2px]" style={{ background: visible[i].color }} />
                              <span className="text-muted-foreground">
                                {visible[i].name}
                                {at !== step && ` @ ${at.toLocaleString()}`}
                              </span>
                              <span className="ml-auto font-medium tabular-nums">{fmt(Number(value))}</span>
                            </>
                          );
                        }}
                      />
                    );
                  }}
                />
                {visible.map((s, i) => (
                  <Line
                    key={s.id ?? s.name}
                    dataKey={`s${i}`}
                    name={`s${i}`}
                    type="linear"
                    stroke={s.color}
                    strokeWidth={2}
                    strokeDasharray={s.dashed ? "6 4" : undefined}
                    dot={s.points.length <= 40 ? { r: s.points.length === 1 ? 4 : 2.5, fill: s.color, strokeWidth: 0 } : false}
                    connectNulls
                    isAnimationActive={false}
                  />
                ))}
              </LineChart>
            </ChartContainer>
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
              {visible.map((s) => {
                const last = s.points[s.points.length - 1];
                return (
                  <span key={s.id ?? s.name} data-series={s.name} className="inline-flex items-center gap-1.5">
                    <span className="h-[3px] w-3" style={{ background: s.color }} />
                    {s.name} <b className="font-medium text-foreground tabular-nums">{fmt(last.value)}</b> @ {last.step}
                  </span>
                );
              })}
            </div>
          </>
        )}
      </CardContent>
    </Card>
  );
}
