// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// One run: status, plan or validation result, live charts, evals, artifacts and the log.

import { cn } from "cn";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { bytes, duration } from "../lib/api";
import { currentStep, METRICS, type LogLine, type RunState } from "../lib/runState";
import { Button } from "@/components/ui/button";
import { Progress, ProgressLabel } from "@/components/ui/progress";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Toggle } from "@/components/ui/toggle";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { KeyValues, Muted, Notice, Row, Section, StateBadge, StatusBadge } from "./common";
import { LossChart } from "./LossChart";

interface Props {
  state: RunState;
  title?: string;
  onCancel?: () => void;
  /** Extra buttons in the header. */
  actions?: ReactNode;
}

function StepProgress({ state }: { state: RunState }) {
  const step = currentStep(state);
  if (step === null) return null;
  const total = state.totalSteps;
  const text = `step ${step.toLocaleString()}${total === null ? "" : ` / ${total.toLocaleString()}`}`;
  if (total === null || state.status !== "running") return <Muted className="tabular-nums">{text}</Muted>;
  return (
    <Progress value={Math.min(step, total)} max={total} className="w-44 gap-1">
      <ProgressLabel className="text-xs font-normal text-muted-foreground tabular-nums">{text}</ProgressLabel>
    </Progress>
  );
}

function PlanCard({ plan }: { plan: NonNullable<RunState["plan"]> }) {
  const m = plan.memory ?? {};
  return (
    <Section
      title="Plan"
      extra={
        <>
          {plan.fits === false && <StateBadge state="failed">does not fit</StateBadge>}
          {plan.fits === true && <StateBadge state="ok">fits</StateBadge>}
        </>
      }
    >
      <KeyValues
        items={[
          ["Target / device", `${plan.target ?? "?"} / ${plan.device ?? "?"}`],
          ["Parameters", `${plan.params?.toLocaleString() ?? "?"} (${plan.trainable_params?.toLocaleString() ?? "?"} trainable)`],
          ["Steps / tokens", `${plan.steps ?? "?"} / ${plan.tokens?.toLocaleString() ?? "?"}`],
          [
            "Memory",
            `${bytes(m.total)} total (weights ${bytes(m.weights)}, trainable state ${bytes(m.trainable_state)}, activations ${bytes(m.activations)}); device has ${plan.device_memory ? bytes(plan.device_memory) : "unknown"}`,
          ],
          ["Time", duration(plan.seconds)],
          ["Cost", plan.cost_usd === null || plan.cost_usd === undefined ? "none (local)" : `$${plan.cost_usd.toFixed(2)}`],
        ]}
      />
      {plan.assumptions && plan.assumptions.length > 0 && (
        <ul className="list-disc pl-5 text-xs text-muted-foreground">
          {plan.assumptions.map((a) => (
            <li key={a}>{a}</li>
          ))}
        </ul>
      )}
    </Section>
  );
}

/** Exit code 3: nothing went wrong and nothing was started. */
function NotImplemented({ state }: { state: RunState }) {
  const reason = state.logs.filter((l) => l.level === "error").at(-1)?.text;
  return (
    <Notice tone="warning">
      <b>This version of snek-tune does not support this yet (exit code 3).</b> Nothing was started. Update snek-tune and
      try again.
      {reason && <div className="text-xs text-muted-foreground">snek-tune: {reason}</div>}
    </Notice>
  );
}

const LEVELS: LogLine["level"][] = ["debug", "info", "warning", "error", "event", "stdout", "stderr", "invalid"];
const LEVEL_COLOR: Partial<Record<LogLine["level"], string>> = {
  warning: "text-amber-800 dark:text-amber-300",
  error: "text-destructive",
  invalid: "text-destructive",
  event: "text-emerald-700 dark:text-emerald-300",
  stderr: "text-muted-foreground",
  debug: "text-muted-foreground",
};

export function LogView({ lines }: { lines: LogLine[] }) {
  const [levels, setLevels] = useState<string[]>(LEVELS.filter((l) => l !== "debug"));
  const [follow, setFollow] = useState(true);
  const ref = useRef<HTMLDivElement>(null);
  const shown = useMemo(() => lines.filter((l) => levels.includes(l.level)), [lines, levels]);
  useEffect(() => {
    if (follow && ref.current) ref.current.scrollTop = ref.current.scrollHeight;
  }, [shown, follow]);
  return (
    <Section
      title="Log"
      extra={
        <>
          <ToggleGroup aria-label="Log levels" multiple size="sm" spacing={1} value={levels} onValueChange={(v) => setLevels(v)}>
            {LEVELS.map((l) => (
              <ToggleGroupItem key={l} value={l}>
                {l}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
          <span className="flex-1" />
          <Toggle size="sm" variant="outline" pressed={follow} onPressedChange={setFollow}>
            Follow
          </Toggle>
        </>
      }
    >
      <div ref={ref} role="log" aria-label="Run log" tabIndex={0} className="max-h-90 overflow-auto rounded-lg bg-muted/50 p-2 font-mono text-xs">
        {shown.length === 0 && <div className="text-muted-foreground">No output yet.</div>}
        {shown.map((l, i) => (
          <div key={`${l.seq}-${i}`} className={cn("break-words whitespace-pre-wrap", LEVEL_COLOR[l.level])}>
            <span className="inline-block w-16 text-muted-foreground">{l.level}</span>
            {l.text}
          </div>
        ))}
      </div>
    </Section>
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
    <section aria-label={title ?? "Run"} className="flex flex-col gap-3">
      <Row>
        <h2 className="text-base font-semibold">{title ?? state.name ?? "Run"}</h2>
        <StatusBadge status={state.status} notImplemented={state.notImplemented} />
        <StepProgress state={state} />
        {state.stage && <Muted>stage: {state.stage}</Muted>}
        {state.device && <Muted>device: {state.device}</Muted>}
        {state.cliRunId && <code className="text-xs">{state.cliRunId}</code>}
        {tps.length > 0 && <Muted>{Math.round(tps[tps.length - 1].value).toLocaleString()} tok/s</Muted>}
        <span className="flex-1" />
        {state.status === "running" && onCancel && (
          <Button variant="destructive" onClick={onCancel}>
            Cancel run
          </Button>
        )}
        {actions}
      </Row>
      {state.notImplemented ? (
        <NotImplemented state={state} />
      ) : (
        state.error && <Notice tone={state.status === "lost" ? "warning" : "error"}>{state.error}</Notice>
      )}
      {state.validation && !state.validation.ok && (
        <Section title="Validation failed">
          <ul className="list-disc pl-5">
            {state.validation.errors.map((e, i) => (
              <li key={i}>
                <code>{e.path || "(job)"}</code> {e.message}
              </li>
            ))}
          </ul>
        </Section>
      )}
      {state.validation?.ok && <Notice tone="ok">snek-tune says the job is valid.</Notice>}
      {state.plan && <PlanCard plan={state.plan} />}
      {hasTraining && (
        <>
          <LossChart
            title="Loss"
            series={[
              { name: METRICS.trainLoss, points: loss, color: "var(--s1)" },
              { name: METRICS.evalLoss, points: evalLoss, color: "var(--s2)", dashed: true },
            ]}
          />
          <div className="grid gap-3 lg:grid-cols-2">
            <LossChart title="Learning rate" height={140} series={[{ name: METRICS.lr, points: lr, color: "var(--s1)" }]} />
            <LossChart title="Grad norm" height={140} series={[{ name: METRICS.gradNorm, points: grad, color: "var(--s1)" }]} />
          </div>
        </>
      )}
      {state.evals.length > 0 && (
        <Section title="Evals">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Suite</TableHead>
                <TableHead>Step</TableHead>
                <TableHead>Metrics</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {state.evals.map((e, i) => (
                <TableRow key={i}>
                  <TableCell>{e.suite}</TableCell>
                  <TableCell>{e.step ?? ""}</TableCell>
                  <TableCell>
                    {Object.entries(e.metrics)
                      .map(([k, v]) => `${k}=${Number(v.toPrecision(4))}`)
                      .join("  ")}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Section>
      )}
      {(state.artifacts.length > 0 || state.checkpoints.length > 0) && (
        <Section title="Outputs">
          <ul className="text-xs break-all">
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
        </Section>
      )}
      <LogView lines={state.logs} />
    </section>
  );
}
