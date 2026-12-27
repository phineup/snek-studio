// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Run history from SQLite; a selected run is replayed from its stored items, or shown live. Runs
// that snek-tune knows but the app did not start can be added from the registry.

import { useCallback, useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { CheckField, ConfirmButton, Muted, Notice, Page, Section, StatusBadge } from "../components/common";
import { MergeForm } from "../components/MergeForm";
import { RunView } from "../components/RunView";
import { api, duration, errorText, isTraining, type Connection, type RegistryRun, type RunRecord } from "../lib/api";
import { currentStep, METRICS, replay, type RunState } from "../lib/runState";

interface Props {
  connections: Connection[];
  sessions: Record<string, RunState>;
  track: (session: string) => void;
}

const num = (v: number | null | undefined) => (v === null || v === undefined ? "" : v.toPrecision(4));

/** Numbers of a history row: live state first, else the stored summary. */
export function rowNumbers(r: RunRecord, live?: RunState) {
  const s = r.summary;
  const evals = live?.metrics[METRICS.evalLoss]?.map((p) => p.value);
  return {
    status: live?.status ?? r.status,
    notImplemented: live?.notImplemented ?? s?.not_implemented ?? false,
    step: (live && currentStep(live)) ?? s?.step ?? null,
    total: live?.totalSteps ?? s?.total_steps ?? null,
    loss: live?.metrics[METRICS.trainLoss]?.at(-1)?.value ?? s?.train_loss,
    evalLoss: evals?.length ? Math.min(...evals) : s?.best_eval_loss,
  };
}

function Registry({ onAttached }: { onAttached: (session: string) => void }) {
  const [list, setList] = useState<RegistryRun[]>();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const load = () => {
    setBusy(true);
    setErr(undefined);
    api
      .registry()
      .then(setList)
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  };
  const attach = (id: string) => {
    setBusy(true);
    setErr(undefined);
    api
      .attach(id)
      .then((s) => {
        setList((l) => l?.map((r) => (r.status.run_id === id ? { ...r, session: s } : r)));
        onAttached(s);
      })
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  };
  const other = list?.filter((r) => r.session === null) ?? [];
  return (
    <Section
      title="Runs started outside the app"
      extra={
        <>
          <Muted>From the snek-tune registry of the working directory.</Muted>
          <span className="flex-1" />
          <Button variant="outline" onClick={load} disabled={busy}>
            {busy ? "Working…" : "Look for runs"}
          </Button>
        </>
      }
    >
      {(err || list) && (
        <>
          {err && <Notice tone="error">{err}</Notice>}
          {list && other.length === 0 && <Muted>None: every registered run is in the history.</Muted>}
          {other.length > 0 && (
            <Table>
              <TableBody>
                {other.map((r) => (
                  <TableRow key={r.status.run_id}>
                    <TableCell>
                      <code className="text-xs">{r.status.run_id}</code>
                    </TableCell>
                    <TableCell>{String(r.status.target ?? "")}</TableCell>
                    <TableCell>
                      <StatusBadge status={String(r.status.status)} />
                    </TableCell>
                    <TableCell>
                      <Button variant="outline" size="sm" aria-label={`Add ${r.status.run_id} to history`} onClick={() => attach(r.status.run_id!)} disabled={busy}>
                        Add to history
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </>
      )}
    </Section>
  );
}

export function RunsPage({ connections, sessions, track }: Props) {
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [stored, setStored] = useState<{ id: string; state: RunState } | null>(null);
  const [err, setErr] = useState<string>();
  const [all, setAll] = useState(false);
  const [query, setQuery] = useState("");
  const [merging, setMerging] = useState(false);

  const load = useCallback(() => {
    api
      .runs(500)
      .then(setRuns)
      .catch((e) => setErr(errorText(e)));
  }, []);

  // Refresh the list when a session appears or ends.
  const states = Object.values(sessions);
  const liveDone = states.filter((s) => s.status !== "running").length;
  useEffect(load, [load, states.length, liveDone]);

  const live = selected ? sessions[selected] : undefined;
  const isLive = live !== undefined;
  useEffect(() => {
    if (!selected || isLive) return;
    let stale = false;
    api
      .runItems(selected)
      .then((items) => !stale && setStored({ id: selected, state: replay(items) }))
      .catch((e) => setErr(errorText(e)));
    return () => {
      stale = true;
    };
  }, [selected, isLive]);

  const select = (id: string | null) => {
    setSelected(id);
    setMerging(false);
    setErr(undefined);
  };
  const openStarted = (id: string) => {
    track(id);
    load();
    select(id);
  };

  const where = (r: RunRecord) =>
    r.connection_id ? (connections.find((c) => c.id === r.connection_id)?.name ?? "deleted connection") : (r.summary?.target ?? "local");
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return runs.filter(
      (r) =>
        (all || isTraining(r) || r.id === selected) &&
        (q === "" || [r.job_name, r.cli_run_id, r.mode, r.status, r.summary?.target].some((v) => v?.toLowerCase().includes(q))),
    );
  }, [runs, all, query, selected]);

  const rec = runs.find((r) => r.id === selected);
  const view = live ?? (stored?.id === selected ? stored?.state : undefined);
  // A stored run without an exit item ended as the record says (e.g. the app closed).
  const state = view && !live && rec && view.status === "running" ? { ...view, status: rec.status as RunState["status"], error: rec.error } : view;
  const adapter = state?.artifacts.find((a) => a.kind === "adapter")?.path;
  const active = state?.status === "running";

  const act = (p: Promise<unknown>, then?: () => void) => p.then(then).catch((e) => setErr(errorText(e)));
  const remove = (r: RunRecord) =>
    act(api.deleteRun(r.id), () => {
      select(null);
      load();
    });
  const NUM = "text-right tabular-nums";

  return (
    <Page
      title="Runs"
      actions={
        <>
          <Input aria-label="Filter runs" className="w-60" placeholder="Filter by name, id, status…" value={query} onChange={(e) => setQuery(e.target.value)} />
          <CheckField label="Show validate, plan, merge and push" checked={all} onChange={setAll} />
          <Button variant="outline" onClick={load}>
            Refresh
          </Button>
        </>
      }
    >
      <Table aria-label="Run history">
        <TableHeader>
          <TableRow>
            <TableHead>Started</TableHead>
            <TableHead>Job</TableHead>
            {all && <TableHead>Command</TableHead>}
            <TableHead>Where</TableHead>
            <TableHead>Status</TableHead>
            <TableHead className={NUM}>Step</TableHead>
            <TableHead className={NUM}>Train loss</TableHead>
            <TableHead className={NUM}>Best eval loss</TableHead>
            <TableHead className={NUM}>Duration</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {shown.length === 0 && (
            <TableRow>
              <TableCell colSpan={9} className="text-muted-foreground">
                {runs.length === 0 ? "No runs yet. Start one from the job builder." : "No run matches."}
              </TableCell>
            </TableRow>
          )}
          {shown.map((r) => {
            const n = rowNumbers(r, sessions[r.id]);
            return (
              // A press on the job's button bubbles to the row, so the whole row opens the run.
              <TableRow key={r.id} data-state={r.id === selected ? "selected" : undefined} className="cursor-pointer" onClick={() => select(r.id)}>
                <TableCell>{new Date(r.started_at).toLocaleString()}</TableCell>
                <TableCell title={r.cli_run_id ?? undefined}>
                  <Button variant="link" className="h-auto p-0">
                    {r.job_name}
                  </Button>
                </TableCell>
                {all && <TableCell>{r.mode}</TableCell>}
                <TableCell>{where(r)}</TableCell>
                <TableCell>
                  <StatusBadge status={n.status} notImplemented={n.notImplemented} />
                </TableCell>
                <TableCell className={NUM}>{n.step === null ? "" : `${n.step}${n.total ? ` / ${n.total}` : ""}`}</TableCell>
                <TableCell className={NUM}>{num(n.loss)}</TableCell>
                <TableCell className={NUM}>{num(n.evalLoss)}</TableCell>
                <TableCell className={NUM}>{r.finished_at ? duration((r.finished_at - r.started_at) / 1000) : ""}</TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
      <Registry onAttached={openStarted} />
      {err && <Notice tone="error">{err}</Notice>}
      {state && rec && (
        <RunView
          state={state}
          title={isTraining(rec) ? rec.job_name : `${rec.mode}: ${rec.job_name}`}
          onCancel={live ? () => act(api.cancelJob(rec.id)) : undefined}
          actions={
            !active && (
              <>
                {rec.status === "lost" && isTraining(rec) && rec.cli_run_id && (
                  <Button variant="outline" onClick={() => act(api.reattach(rec.id), () => openStarted(rec.id))}>
                    Reattach
                  </Button>
                )}
                {adapter && isTraining(rec) && (
                  <Button variant="outline" onClick={() => setMerging(true)}>
                    Merge adapter
                  </Button>
                )}
                <ConfirmButton
                  destructive
                  title={`Remove ${rec.job_name} from the history?`}
                  description="The run directory and its files stay on disk."
                  action="Remove run"
                  onConfirm={() => remove(rec)}
                >
                  Remove from history
                </ConfirmButton>
              </>
            )
          }
        />
      )}
      {merging && rec && adapter && <MergeForm session={rec.id} adapter={adapter} onStarted={openStarted} onClose={() => setMerging(false)} />}
      {rec && rec.job_yaml && (
        <Section title="Job YAML">
          <pre className="font-mono text-xs whitespace-pre-wrap">{rec.job_yaml}</pre>
        </Section>
      )}
    </Page>
  );
}
