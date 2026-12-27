// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Small dependency-free SVG line chart for loss and other metric curves.

import type { Point } from "../lib/runState";

export interface Series {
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

const W = 640;
const PAD = { l: 52, r: 12, t: 12, b: 28 };

/** Even-stride downsampling that always keeps the last point. */
export function downsample(points: Point[], max: number): Point[] {
  if (points.length <= max) return points;
  const stride = points.length / max;
  const out: Point[] = [];
  for (let i = 0; i < max - 1; i++) out.push(points[Math.floor(i * stride)]);
  out.push(points[points.length - 1]);
  return out;
}

export function extent(series: Series[]) {
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const s of series)
    for (const p of s.points) {
      x0 = Math.min(x0, p.step);
      x1 = Math.max(x1, p.step);
      y0 = Math.min(y0, p.value);
      y1 = Math.max(y1, p.value);
    }
  if (!Number.isFinite(x0)) return null;
  if (x0 === x1) x1 = x0 + 1;
  if (y0 === y1) {
    y0 -= 0.5;
    y1 += 0.5;
  }
  const pad = (y1 - y0) * 0.05;
  return { x0, x1, y0: y0 - pad, y1: y1 + pad };
}

export function pathFor(points: Point[], sx: (x: number) => number, sy: (y: number) => number): string {
  return points.map((p, i) => `${i === 0 ? "M" : "L"}${sx(p.step).toFixed(1)},${sy(p.value).toFixed(1)}`).join("");
}

function fmt(v: number): string {
  const a = Math.abs(v);
  if (a !== 0 && (a < 1e-3 || a >= 1e5)) return v.toExponential(1);
  return Number(v.toPrecision(3)).toString();
}

export function LossChart({ series, height = 240, title, empty = "No data yet" }: Props) {
  const visible = series.filter((s) => s.points.length > 0).map((s) => ({ ...s, points: downsample(s.points, 1500) }));
  const ext = extent(visible);
  const H = height;
  return (
    <figure className="chart" aria-label={title ?? "chart"}>
      {title && <figcaption>{title}</figcaption>}
      {!ext ? (
        <div className="chart-empty" style={{ height: H }}>{empty}</div>
      ) : (
        (() => {
          const sx = (x: number) => PAD.l + ((x - ext.x0) / (ext.x1 - ext.x0)) * (W - PAD.l - PAD.r);
          const sy = (y: number) => PAD.t + (1 - (y - ext.y0) / (ext.y1 - ext.y0)) * (H - PAD.t - PAD.b);
          const yTicks = [0, 0.25, 0.5, 0.75, 1].map((f) => ext.y0 + f * (ext.y1 - ext.y0));
          const xTicks = [0, 0.5, 1].map((f) => Math.round(ext.x0 + f * (ext.x1 - ext.x0)));
          return (
            <svg viewBox={`0 0 ${W} ${H}`} role="img" preserveAspectRatio="none" style={{ width: "100%", height: H }}>
              {yTicks.map((t) => (
                <g key={`y${t}`}>
                  <line className="grid" x1={PAD.l} x2={W - PAD.r} y1={sy(t)} y2={sy(t)} />
                  <text className="tick" x={PAD.l - 6} y={sy(t) + 4} textAnchor="end">{fmt(t)}</text>
                </g>
              ))}
              {xTicks.map((t) => (
                <text key={`x${t}`} className="tick" x={sx(t)} y={H - 8} textAnchor="middle">{t}</text>
              ))}
              {visible.map((s) => (
                <path
                  key={s.name}
                  data-series={s.name}
                  d={pathFor(s.points, sx, sy)}
                  fill="none"
                  stroke={s.color}
                  strokeWidth={2}
                  strokeDasharray={s.dashed ? "6 4" : undefined}
                  vectorEffect="non-scaling-stroke"
                />
              ))}
              {visible.map((s) =>
                s.points.length <= 40
                  ? s.points.map((p) => <circle key={`${s.name}${p.step}`} cx={sx(p.step)} cy={sy(p.value)} r={2.5} fill={s.color} />)
                  : null,
              )}
            </svg>
          );
        })()
      )}
      {visible.length > 0 && (
        <div className="legend">
          {visible.map((s) => {
            const last = s.points[s.points.length - 1];
            return (
              <span key={s.name}>
                <i style={{ background: s.color }} /> {s.name} <b>{fmt(last.value)}</b> @ {last.step}
              </span>
            );
          })}
        </div>
      )}
    </figure>
  );
}
