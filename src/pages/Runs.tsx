// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Run history from SQLite; a selected run is replayed from its stored items, or shown live. Runs
// that snek-tune knows but the app did not start can be added from the registry.

import { useCallback, useEffect, useMemo, useState } from "react";
import { MergeForm } from "../components/MergeForm";
import { RunView, StatusBadge } from "../components/RunView";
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
    <section className="card">
      <div className="row">
        <h3>Runs started outside the app</h3>
        <span className="muted small">From the snek-tune registry of the working directory.</span>
        <span className="spacer" />
        <button onClick={load} disabled={busy}>
          {busy ? "Working…" : "Look for runs"}
        </button>
      </div>
      {err && <div className="alert alert-error">{err}</div>}
      {list && other.length === 0 && <div className="muted">None: every registered run is in the history.</div>}
      {other.length > 0 && (
        <table>
          <tbody>
            {other.map((r) => (
              <tr key={r.status.run_id}>
                <td>
                  <code className="small">{r.status.run_id}</code>
                </td>
                <td>{String(r.status.target ?? "")}</td>
                <td>
                  <StatusBadge status={String(r.status.status)} />
                </td>
                <td>
                  <button onClick={() => attach(r.status.run_id!)} disabled={busy}>
                    Add to history
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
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
  const remove = (r: RunRecord) => {
    if (window.confirm(`Remove "${r.job_name}" from the history? The run directory and its files stay on disk.`))
      act(api.deleteRun(r.id), () => {
        select(null);
        load();
      });
  };

  return (
    <div className="page">
      <div className="row">
        <h1>Runs</h1>
        <span className="spacer" />
        <input aria-label="Filter runs" placeholder="Filter by name, id, status…" value={query} onChange={(e) => setQuery(e.target.value)} />
        <label className="check">
          <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} />
          Show validate, plan, merge and push
        </label>
        <button onClick={load}>Refresh</button>
      </div>
      <table className="runs">
        <thead>
          <tr>
            <th>Started</th>
            <th>Job</th>
            {all && <th>Command</th>}
            <th>Where</th>
            <th>Status</th>
            <th className="n">Step</th>
            <th className="n">Train loss</th>
            <th className="n">Best eval loss</th>
            <th className="n">Duration</th>
          </tr>
        </thead>
        <tbody>
          {shown.length === 0 && (
            <tr>
              <td colSpan={9} className="muted">
                {runs.length === 0 ? "No runs yet. Start one from the job builder." : "No run matches."}
              </td>
            </tr>
          )}
          {shown.map((r) => {
            const n = rowNumbers(r, sessions[r.id]);
            return (
              <tr key={r.id} className={r.id === selected ? "selected" : ""} onClick={() => select(r.id)}>
                <td>{new Date(r.started_at).toLocaleString()}</td>
                <td title={r.cli_run_id ?? undefined}>{r.job_name}</td>
                {all && <td>{r.mode}</td>}
                <td>{where(r)}</td>
                <td>
                  <StatusBadge status={n.status} notImplemented={n.notImplemented} />
                </td>
                <td className="n">{n.step === null ? "" : `${n.step}${n.total ? ` / ${n.total}` : ""}`}</td>
                <td className="n">{num(n.loss)}</td>
                <td className="n">{num(n.evalLoss)}</td>
                <td className="n">{r.finished_at ? duration((r.finished_at - r.started_at) / 1000) : ""}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <Registry onAttached={openStarted} />
      {err && <div className="alert alert-error">{err}</div>}
      {state && rec && (
        <RunView
          state={state}
          title={isTraining(rec) ? rec.job_name : `${rec.mode}: ${rec.job_name}`}
          onCancel={live ? () => act(api.cancelJob(rec.id)) : undefined}
          actions={
            !active && (
              <>
                {rec.status === "lost" && isTraining(rec) && rec.cli_run_id && (
                  <button onClick={() => act(api.reattach(rec.id), () => openStarted(rec.id))}>Reattach</button>
                )}
                {adapter && isTraining(rec) && <button onClick={() => setMerging(true)}>Merge adapter</button>}
                <button className="danger" onClick={() => remove(rec)}>
                  Remove from history
                </button>
              </>
            )
          }
        />
      )}
      {merging && rec && adapter && <MergeForm session={rec.id} adapter={adapter} onStarted={openStarted} onClose={() => setMerging(false)} />}
      {rec && rec.job_yaml && (
        <details className="card">
          <summary>Job YAML</summary>
          <pre>{rec.job_yaml}</pre>
        </details>
      )}
    </div>
  );
}
