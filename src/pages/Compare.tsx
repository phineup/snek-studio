// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Compares training runs: one chart with a line per run, and a table of losses and evals.

import { useEffect, useState } from "react";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { CheckField, Muted, Notice, Page, Row, Section, SelectField, StatusBadge } from "../components/common";
import { LossChart } from "../components/LossChart";
import { api, errorText, isTraining, type RunRecord } from "../lib/api";
import { evalTable, MAX_COMPARED, metricNames, slotColor, toggleSlot, type Slots } from "../lib/compare";
import { METRICS, replay, type RunState } from "../lib/runState";

const num = (v: number | null | undefined) => (v === null || v === undefined ? "–" : v.toPrecision(4));

export function ComparePage({ sessions }: { sessions: Record<string, RunState> }) {
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [slots, setSlots] = useState<Slots>({});
  const [stored, setStored] = useState<Record<string, RunState>>({});
  const [metric, setMetric] = useState<string>(METRICS.trainLoss);
  const [err, setErr] = useState<string>();

  const count = Object.keys(sessions).length;
  useEffect(() => {
    api
      .runs(500)
      .then((r) => setRuns(r.filter((x) => isTraining(x) && !x.summary?.not_implemented)))
      .catch((e) => setErr(errorText(e)));
  }, [count]);

  const toggle = (id: string) => {
    const next = toggleSlot(slots, id);
    setSlots(next);
    if (id in next && !sessions[id] && !stored[id])
      api
        .runItems(id)
        .then((items) => setStored((s) => ({ ...s, [id]: replay(items) })))
        .catch((e) => setErr(errorText(e)));
  };

  const chosen = runs.flatMap((r) => {
    const state = sessions[r.id] ?? stored[r.id];
    return r.id in slots && state ? [{ run: r, state, color: slotColor(slots[r.id]) }] : [];
  });
  // Runs of one job share its name; the start time tells them apart.
  const label = (r: RunRecord) =>
    runs.filter((x) => x.job_name === r.job_name).length > 1
      ? `${r.job_name} (${new Date(r.started_at).toLocaleString(undefined, { dateStyle: "short", timeStyle: "medium" })})`
      : r.job_name;
  const names = metricNames(chosen.map((c) => c.state));
  const shownMetric = names.includes(metric) ? metric : (names[0] ?? metric);
  const table = evalTable(chosen.map((c) => c.state));
  const full = Object.keys(slots).length >= MAX_COMPARED;

  const NUM = "text-right tabular-nums";
  return (
    <Page title="Compare">
      {err && <Notice tone="error">{err}</Notice>}
      <Section
        title="Runs"
        extra={
          <Muted>
            {Object.keys(slots).length} of at most {MAX_COMPARED} selected
          </Muted>
        }
      >
        {runs.length === 0 ? (
          <Muted>No training runs yet.</Muted>
        ) : (
          <div className="flex max-h-56 flex-col gap-1.5 overflow-y-auto p-1">
            {runs.map((r) => (
              <Row key={r.id}>
                <CheckField label={label(r)} checked={r.id in slots} disabled={full && !(r.id in slots)} onChange={() => toggle(r.id)} />
                <StatusBadge status={sessions[r.id]?.status ?? r.status} />
              </Row>
            ))}
          </div>
        )}
      </Section>
      {chosen.length === 0 ? (
        <Muted>Select runs to overlay their curves.</Muted>
      ) : (
        <>
          <Row>
            <SelectField inline label="Metric" value={shownMetric} options={names.map((n) => ({ value: n, label: n }))} onChange={setMetric} />
          </Row>
          <LossChart
            title={`${shownMetric} by step`}
            height={320}
            empty="These runs have no metrics"
            series={chosen.map((c) => ({ id: c.run.id, name: label(c.run), color: c.color, points: c.state.metrics[shownMetric] ?? [] }))}
          />
          <Table aria-label="Evals">
            <TableHeader>
              <TableRow>
                <TableHead>Run</TableHead>
                <TableHead className={NUM}>Steps</TableHead>
                <TableHead className={NUM}>Last train loss</TableHead>
                <TableHead className={NUM}>Best eval loss</TableHead>
                {table.columns.map((c) => (
                  <TableHead key={c} className={NUM}>
                    {c}
                  </TableHead>
                ))}
              </TableRow>
            </TableHeader>
            <TableBody>
              {chosen.map((c, i) => {
                const row = table.rows[i];
                return (
                  <TableRow key={c.run.id}>
                    <TableCell>
                      <span className="mr-2 inline-block size-3 rounded-[3px] align-[-1px]" style={{ background: c.color }} />
                      {label(c.run)}
                    </TableCell>
                    <TableCell className={NUM}>{row.step ?? "–"}</TableCell>
                    <TableCell className={NUM}>{num(row.trainLoss)}</TableCell>
                    <TableCell className={NUM}>{num(row.bestEvalLoss)}</TableCell>
                    {table.columns.map((col) => (
                      <TableCell key={col} className={NUM}>
                        {num(row.evals[col])}
                      </TableCell>
                    ))}
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </>
      )}
    </Page>
  );
}
