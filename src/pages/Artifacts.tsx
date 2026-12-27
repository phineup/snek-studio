// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Adapters and models by training run, with merge and push to Hugging Face. snek-tune does both;
// the push goes to the repo named in the run's own job (`output.push`).

import { useCallback, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableRow } from "@/components/ui/table";
import { CheckField, ConfirmButton, Muted, Notice, Page, Section, StateBadge, StatusBadge } from "../components/common";
import { MergeForm } from "../components/MergeForm";
import { RunView } from "../components/RunView";
import { api, bytes, errorText, isTraining, type ArtifactInfo, type RunRecord } from "../lib/api";
import { pushTarget } from "../lib/job";
import type { RunState } from "../lib/runState";

const KIND: Record<string, string> = {
  adapter: "Adapter",
  model: "Model",
  "merged-model": "Merged model",
  "model-card": "Model card",
  checkpoint: "Checkpoint",
};

interface Props {
  sessions: Record<string, RunState>;
  track: (session: string) => void;
}

export function ArtifactsPage({ sessions, track }: Props) {
  const [items, setItems] = useState<ArtifactInfo[]>();
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [hfToken, setHfToken] = useState(true);
  const [merging, setMerging] = useState<{ session: string; adapter: string } | null>(null);
  const [started, setStarted] = useState<{ id: string; title: string } | null>(null);
  const [cards, setCards] = useState(false);
  const [err, setErr] = useState<string>();
  const fail = (e: unknown) => setErr(errorText(e));

  const load = useCallback(() => {
    api.artifacts().then(setItems).catch(fail);
    api.runs(500).then(setRuns).catch(fail);
  }, []);
  // New artifacts appear while sessions run and when they end.
  const seen = Object.values(sessions).reduce((n, s) => n + s.artifacts.length + (s.status === "running" ? 0 : 1), 0);
  useEffect(load, [load, seen]);
  useEffect(() => {
    api.settings().then((s) => setHfToken(s.hf_token_set)).catch(() => {});
  }, []);

  const follow = (id: string, title: string) => {
    track(id);
    setStarted({ id, title });
    setMerging(null);
  };
  const push = (run: RunRecord, to: { repo: string; private: boolean }) => {
    setErr(undefined);
    api.push(run.id).then((s) => follow(s, `Push to ${to.repo}`)).catch(fail);
  };

  const groups = new Map<string, ArtifactInfo[]>();
  for (const a of items ?? [])
    if (cards || a.kind !== "model-card") groups.set(a.run_session, [...(groups.get(a.run_session) ?? []), a]);
  const live = started ? sessions[started.id] : undefined;

  return (
    <Page
      title="Artifacts"
      actions={
        <>
          <CheckField label="Show model cards" checked={cards} onChange={setCards} />
          <Button variant="outline" onClick={load}>
            Refresh
          </Button>
        </>
      }
    >
      {err && <Notice tone="error">{err}</Notice>}
      {items && groups.size === 0 && <Muted>No adapters or models yet. They appear here when a training run saves them.</Muted>}
      {live && started && (
        <RunView
          state={live}
          title={started.title}
          onCancel={() => api.cancelJob(started.id).catch(fail)}
          actions={
            live.status !== "running" && (
              <Button variant="outline" onClick={() => setStarted(null)}>
                Close
              </Button>
            )
          }
        />
      )}
      {merging && <MergeForm {...merging} onStarted={(s) => follow(s, "Merge adapter")} onClose={() => setMerging(null)} />}
      {[...groups].map(([session, list]) => {
        const run = runs.find((r) => r.id === session);
        const to = run ? pushTarget(run.job_yaml) : null;
        const canPush = run && isTraining(run) && run.cli_run_id && run.status === "succeeded";
        return (
          <Section
            key={session}
            title={list[0].job_name}
            extra={
              <>
                {run && <StatusBadge status={run.status} />}
                {run && <Muted>{new Date(run.started_at).toLocaleString()}</Muted>}
                <span className="flex-1" />
                {canPush &&
                  (to ? (
                    <ConfirmButton
                      title={`Push to ${to.repo}?`}
                      description={`This uploads the result of "${run.job_name}" to the ${to.private ? "private" : "PUBLIC"} Hugging Face repo ${to.repo}.`}
                      action="Upload"
                      onConfirm={() => push(run, to)}
                    >
                      Push to {to.repo}
                      {!to.private && " (public)"}
                    </ConfirmButton>
                  ) : (
                    <Muted>
                      No push: the job has no <code>output.push</code> repo.
                    </Muted>
                  ))}
              </>
            }
          >
            {canPush && to && !hfToken && (
              <Muted>
                No Hugging Face token in Settings; snek-tune will look for <code>HF_TOKEN</code> or its own keychain entry.
              </Muted>
            )}
            <Table>
              <TableBody>
                {list.map((a) => (
                  <TableRow key={a.id}>
                    <TableCell>{KIND[a.kind] ?? a.kind}</TableCell>
                    <TableCell className="whitespace-normal">
                      <code className="text-xs break-all">{a.path ?? a.url}</code>
                    </TableCell>
                    <TableCell className="text-right">{a.exists ? a.size !== null && bytes(a.size) : <StateBadge state="failed">missing</StateBadge>}</TableCell>
                    <TableCell className="space-x-2 text-right">
                      <Button variant="outline" size="sm" onClick={() => navigator.clipboard.writeText(a.path ?? a.url ?? "").catch(fail)}>
                        Copy {a.path ? "path" : "link"}
                      </Button>
                      {a.kind === "adapter" && a.path && a.exists && (
                        <Button variant="outline" size="sm" onClick={() => setMerging({ session, adapter: a.path! })}>
                          Merge
                        </Button>
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </Section>
        );
      })}
    </Page>
  );
}
