// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Run history from SQLite; a selected run is replayed from its stored items, or shown live.

import { useCallback, useEffect, useState } from "react";
import { RunView, StatusBadge } from "../components/RunView";
import { api, errorText, type Connection, type RunRecord } from "../lib/api";
import { replay, type RunState } from "../lib/runState";

interface Props {
  connections: Connection[];
  sessions: Record<string, RunState>;
}

export function RunsPage({ connections, sessions }: Props) {
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [stored, setStored] = useState<RunState | null>(null);
  const [err, setErr] = useState<string>();

  const load = useCallback(() => {
    api
      .runs(500)
      .then(setRuns)
      .catch((e) => setErr(errorText(e)));
  }, []);
  useEffect(load, [load]);

  // Refresh the list when a live run ends.
  const liveDone = Object.values(sessions).filter((s) => s.status !== "running").length;
  useEffect(load, [load, liveDone]);

  useEffect(() => {
    if (!selected) return;
    api
      .runItems(selected)
      .then((items) => setStored(replay(items)))
      .catch((e) => setErr(errorText(e)));
  }, [selected]);

  const connName = (id: string | null) => (id ? (connections.find((c) => c.id === id)?.name ?? id) : "this machine");
  const live = selected ? sessions[selected] : undefined;
  const view = live ?? stored;
  const rec = runs.find((r) => r.id === selected);

  return (
    <div className="page">
      <div className="row">
        <h1>Runs</h1>
        <span className="spacer" />
        <button onClick={load}>Refresh</button>
      </div>
      {err && <div className="alert alert-error">{err}</div>}
      <table className="runs">
        <thead>
          <tr>
            <th>Started</th>
            <th>Command</th>
            <th>Job</th>
            <th>Connection</th>
            <th>Status</th>
            <th>snek-tune run id</th>
          </tr>
        </thead>
        <tbody>
          {runs.length === 0 && (
            <tr>
              <td colSpan={6} className="muted">
                No runs yet. Start one from the job builder.
              </td>
            </tr>
          )}
          {runs.map((r) => (
            <tr key={r.id} className={r.id === selected ? "selected" : ""} onClick={() => setSelected(r.id)}>
              <td>{new Date(r.started_at).toLocaleString()}</td>
              <td>{r.mode}</td>
              <td>{r.job_name}</td>
              <td>{connName(r.connection_id)}</td>
              <td>
                <StatusBadge status={sessions[r.id]?.status ?? r.status} />
              </td>
              <td>
                <code className="small">{r.cli_run_id ?? ""}</code>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {view && rec && (
        <RunView
          state={view}
          title={`${rec.mode}: ${rec.job_name}`}
          onCancel={live ? () => api.cancelJob(rec.id).catch((e) => setErr(errorText(e))) : undefined}
        />
      )}
      {rec && (
        <details className="card">
          <summary>Job YAML</summary>
          <pre>{rec.job_yaml}</pre>
        </details>
      )}
    </div>
  );
}
