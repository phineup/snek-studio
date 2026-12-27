// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Data for the compare view: color slots, metric names and the eval table.

import { currentStep, METRICS, type RunState } from "./runState";

/** One color per run; more lines than this cannot be told apart. */
export const MAX_COMPARED = 8;

/** Selected run id -> color slot (0-based). A run keeps its color while others come and go. */
export type Slots = Record<string, number>;

export function toggleSlot(slots: Slots, id: string): Slots {
  if (id in slots) {
    const { [id]: _gone, ...rest } = slots;
    return rest;
  }
  const used = new Set(Object.values(slots));
  for (let i = 0; i < MAX_COMPARED; i++) if (!used.has(i)) return { ...slots, [id]: i };
  return slots;
}

export const slotColor = (slot: number) => `var(--s${slot + 1})`;

/** Metric names present in any run: the contract's in their fixed order, then the others. */
export function metricNames(states: RunState[]): string[] {
  const known: string[] = Object.values(METRICS);
  const present = new Set(states.flatMap((s) => Object.keys(s.metrics)));
  return [...known.filter((m) => present.has(m)), ...[...present].filter((m) => !known.includes(m)).sort()];
}

export interface EvalTable {
  /** Eval columns, `suite metric`. */
  columns: string[];
  rows: { step: number | null; trainLoss: number | null; bestEvalLoss: number | null; evals: Record<string, number> }[];
}

/** One row per run, in the given order. A suite that ran several times shows its last result. */
export function evalTable(states: RunState[]): EvalTable {
  const columns: string[] = [];
  const rows = states.map((s) => {
    const evals: Record<string, number> = {};
    for (const e of s.evals)
      for (const [metric, value] of Object.entries(e.metrics)) {
        const col = `${e.suite} ${metric}`;
        if (!columns.includes(col)) columns.push(col);
        evals[col] = value;
      }
    const losses = (s.metrics[METRICS.evalLoss] ?? []).map((p) => p.value);
    return {
      step: currentStep(s),
      trainLoss: s.metrics[METRICS.trainLoss]?.at(-1)?.value ?? null,
      bestEvalLoss: losses.length ? Math.min(...losses) : null,
      evals,
    };
  });
  return { columns, rows };
}
