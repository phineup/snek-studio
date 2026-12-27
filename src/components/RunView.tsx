// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// One run: status, plan or validation result, live charts, evals, artifacts and the log.

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { bytes, duration } from "../lib/api";
import { currentStep, METRICS, type LogLine, type RunState } from "../lib/runState";
import { LossChart } from "./LossChart";

interface Props {
  state: RunState;
  title?: string;
  onCancel?: () => void;
  /** Extra buttons in the header. */
  actions?: ReactNode;
}

export function StatusBadge({ status, notImplemented }: { status: string; notImplemented?: boolean }) {
  if (notImplemented) return <span className="badge badge-not-implemented">not available yet</span>;
  return <span className={`badge badge-${status}`}>{status}</span>;
}

function Progress({ state }: { state: RunState }) {
  const step = currentStep(state);
  if (step === null) return null;
  const total = state.totalSteps;
  return (
    <span className="progress muted">
      step {step.toLocaleString()}
      {total !== null && ` / ${total.toLocaleString()}`}
      {total !== null && state.status === "running" && <progress aria-label="Training progress" value={Math.min(step, total)} max={total} />}
    </span>
  );
}

function PlanCard({ plan }: { plan: NonNullable<RunState["plan"]> }) {
  const m = plan.memory ?? {};
  return (
    <section className="card">
      <h3>
        Plan {plan.fits === false && <span className="badge badge-failed">does not fit</span>}
        {plan.fits === true && <span className="badge badge-succeeded">fits</span>}
      </h3>
      <dl className="kv">
        <dt>Target / device</dt>
        <dd>
          {plan.target ?? "?"} / {plan.device ?? "?"}
        </dd>
        <dt>Parameters</dt>
        <dd>
          {plan.params?.toLocaleString() ?? "?"} ({plan.trainable_params?.toLocaleString() ?? "?"} trainable)
        </dd>
        <dt>Steps / tokens</dt>
        <dd>
          {plan.steps ?? "?"} / {plan.tokens?.toLocaleString() ?? "?"}
        </dd>
        <dt>Memory</dt>
        <dd>
          {bytes(m.total)} total (weights {bytes(m.weights)}, trainable state {bytes(m.trainable_state)}, activations{" "}
          {bytes(m.activations)}); device has {plan.device_memory ? bytes(plan.device_memory) : "unknown"}
        </dd>
        <dt>Time</dt>
        <dd>{duration(plan.seconds)}</dd>
        <dt>Cost</dt>
        <dd>{plan.cost_usd === null || plan.cost_usd === undefined ? "none (local)" : `$${plan.cost_usd.toFixed(2)}`}</dd>
      </dl>
      {plan.assumptions && plan.assumptions.length > 0 && (
        <ul className="muted small">
          {plan.assumptions.map((a) => (
            <li key={a}>{a}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** Exit code 3: nothing went wrong and nothing was started. */
function NotImplemented({ state }: { state: RunState }) {
  const reason = state.logs.filter((l) => l.level === "error").at(-1)?.text;
  return (
    <div className="alert alert-warning" role="status">
      <b>This version of snek-tune does not support this yet (exit code 3).</b> Nothing was started.
      Update snek-tune and try again.
      {reason && <div className="small muted">snek-tune: {reason}</div>}
    </div>
  );
}

const LEVELS: LogLine["level"][] = ["debug", "info", "warning", "error", "event", "stdout", "stderr", "invalid"];

export function LogView({ lines }: { lines: LogLine[] }) {
  const [hidden, setHidden] = useState<Set<string>>(new Set(["debug"]));
  const [follow, setFollow] = useState(true);
  const ref = useRef<HTMLDivElement>(null);
  const shown = useMemo(() => lines.filter((l) => !hidden.has(l.level)), [lines, hidden]);
  useEffect(() => {
    if (follow && ref.current) ref.current.scrollTop = ref.current.scrollHeight;
  }, [shown, follow]);
  return (
    <section className="card">
      <div className="row">
        <h3>Log</h3>
        <div className="filters">
          {LEVELS.map((l) => (
            <label key={l} className="chip">
              <input
                type="checkbox"
                checked={!hidden.has(l)}
                onChange={() => {
                  const n = new Set(hidden);
                  if (n.has(l)) n.delete(l);
                  else n.add(l);
                  setHidden(n);
                }}
              />
              {l}
            </label>
          ))}
          <label className="chip">
            <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} />
            follow
          </label>
        </div>
      </div>
      <div className="log" ref={ref} role="log">
        {shown.length === 0 && <div className="muted">No output yet.</div>}
        {shown.map((l, i) => (
          <div key={`${l.seq}-${i}`} className={`log-line log-${l.level}`}>
            <span className="log-level">{l.level}</span>
            {l.text}
          </div>
        ))}
      </div>
    </section>
  );
}

export function RunView({ state, title, onCancel, actions }: Props) {
  const loss = state.metrics[METRICS.trainLoss] ?? [];
  const evalLoss = state.metrics[METRICS.evalLoss] ?? [];
  const lr = state.metrics[METRICS.lr] ?? [];
  const grad = state.metrics[METRICS.gradNorm] ?? [];
  const tps = state.metrics[METRICS.tokensPerSec] ?? [];
  const hasTraining = loss.length + evalLoss.length > 0 || state.stage !== null;
  return (
    <div className="run-view">
      <div className="run-head">
        <h2>{title ?? state.name ?? "Run"}</h2>
        <StatusBadge status={state.status} notImplemented={state.notImplemented} />
        <Progress state={state} />
        {state.stage && <span className="muted">stage: {state.stage}</span>}
        {state.device && <span className="muted">device: {state.device}</span>}
        {state.cliRunId && <code className="small">{state.cliRunId}</code>}
        {tps.length > 0 && <span className="muted">{Math.round(tps[tps.length - 1].value).toLocaleString()} tok/s</span>}
        <span className="spacer" />
        {state.status === "running" && onCancel && (
          <button className="danger" onClick={onCancel}>
            Cancel
          </button>
        )}
        {actions}
      </div>
      {state.notImplemented ? (
        <NotImplemented state={state} />
      ) : (
        state.error && <div className={`alert alert-${state.status === "lost" ? "warning" : "error"}`}>{state.error}</div>
      )}
      {state.validation && !state.validation.ok && (
        <section className="card">
          <h3>Validation failed</h3>
          <ul>
            {state.validation.errors.map((e, i) => (
              <li key={i}>
                <code>{e.path || "(job)"}</code> {e.message}
              </li>
            ))}
          </ul>
        </section>
      )}
      {state.validation?.ok && <div className="alert alert-ok">snek-tune says the job is valid.</div>}
      {state.plan && <PlanCard plan={state.plan} />}
      {hasTraining && (
        <div className="charts">
          <LossChart
            title="Loss"
            series={[
              { name: METRICS.trainLoss, points: loss, color: "var(--c1)" },
              { name: METRICS.evalLoss, points: evalLoss, color: "var(--c2)", dashed: true },
            ]}
          />
          <div className="chart-pair">
            <LossChart title="Learning rate" height={140} series={[{ name: METRICS.lr, points: lr, color: "var(--c3)" }]} />
            <LossChart title="Grad norm" height={140} series={[{ name: METRICS.gradNorm, points: grad, color: "var(--c4)" }]} />
          </div>
        </div>
      )}
      {state.evals.length > 0 && (
        <section className="card">
          <h3>Evals</h3>
          <table>
            <thead>
              <tr>
                <th>Suite</th>
                <th>Step</th>
                <th>Metrics</th>
              </tr>
            </thead>
            <tbody>
              {state.evals.map((e, i) => (
                <tr key={i}>
                  <td>{e.suite}</td>
                  <td>{e.step ?? ""}</td>
                  <td>
                    {Object.entries(e.metrics)
                      .map(([k, v]) => `${k}=${Number(v.toPrecision(4))}`)
                      .join("  ")}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {(state.artifacts.length > 0 || state.checkpoints.length > 0) && (
        <section className="card">
          <h3>Outputs</h3>
          <ul className="small">
            {state.artifacts.map((a, i) => (
              <li key={`a${i}`}>
                <b>{a.kind}</b> <code>{a.path ?? a.url}</code>
              </li>
            ))}
            {state.checkpoints.map((c) => (
              <li key={`c${c.step}`}>
                checkpoint step {c.step} <code>{c.path}</code>
              </li>
            ))}
          </ul>
        </section>
      )}
      <LogView lines={state.logs} />
    </div>
  );
}
