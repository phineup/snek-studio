// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Live run sessions: listens to the Rust runner and keeps one RunState per session.

import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { applyItem, emptyRun, type RunnerPayload, type RunState } from "./runState";

export type Sessions = Record<string, RunState>;

export function reduceSessions(prev: Sessions, p: RunnerPayload): Sessions {
  const cur = prev[p.session] ?? emptyRun();
  const next = applyItem(cur, p.seq, p.item);
  return next === cur ? prev : { ...prev, [p.session]: next };
}

export function useRuns() {
  const [sessions, setSessions] = useState<Sessions>({});

  useEffect(() => {
    let stop: (() => void) | undefined;
    let cancelled = false;
    api
      .onRunner((p) => setSessions((prev) => reduceSessions(prev, p)))
      .then((un) => {
        if (cancelled) un();
        else stop = un;
      })
      .catch(() => {
        /* not running inside Tauri (tests, plain browser) */
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);

  const track = useCallback((session: string) => {
    setSessions((prev) => (prev[session] ? prev : { ...prev, [session]: emptyRun() }));
  }, []);

  return { sessions, track };
}
