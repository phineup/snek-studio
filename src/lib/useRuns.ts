// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Live run sessions: listens to the Rust runner and keeps one RunState per session. The backend
// stores every item before it sends it, so a session that started before the window listened (a
// reattached run, a reload) is filled in from the store.

import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import { applyItem, emptyRun, replay, type RunnerPayload, type RunState } from "./runState";

export type Sessions = Record<string, RunState>;

export function reduceSessions(prev: Sessions, p: RunnerPayload): Sessions {
  const cur = prev[p.session] ?? emptyRun();
  const next = applyItem(cur, p.seq, p.item);
  return next === cur ? prev : { ...prev, [p.session]: next };
}

/** True when items before this one were missed. */
export function hasGap(prev: Sessions, p: RunnerPayload): boolean {
  return p.item.kind !== "reset" && p.seq > (prev[p.session]?.lastSeq ?? -1) + 1;
}

export function useRuns() {
  const [sessions, setSessions] = useState<Sessions>({});
  const current = useRef<Sessions>({});

  const commit = useCallback((next: Sessions) => {
    if (next === current.current) return;
    current.current = next;
    setSessions(next);
  }, []);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let closed = false;
    const loading = new Map<string, boolean>(); // session -> another gap came up while loading
    const resets = new Map<string, number>();

    const hydrate = (session: string) => {
      if (loading.has(session)) {
        loading.set(session, true);
        return;
      }
      loading.set(session, false);
      const generation = resets.get(session) ?? 0;
      api
        .runItems(session)
        .then((items) => {
          if (closed || generation !== (resets.get(session) ?? 0)) return;
          const state = replay(items);
          if (state.lastSeq > (current.current[session]?.lastSeq ?? -1)) commit({ ...current.current, [session]: state });
        })
        .catch(() => {})
        .finally(() => {
          const again = loading.get(session);
          loading.delete(session);
          if (again && !closed) hydrate(session);
        });
    };

    api
      .onRunner((p) => {
        if (p.item.kind === "reset") resets.set(p.session, (resets.get(p.session) ?? 0) + 1);
        if (hasGap(current.current, p)) hydrate(p.session);
        else commit(reduceSessions(current.current, p));
      })
      .then((un) => {
        if (closed) return un();
        stop = un;
        return api.activeRuns().then((ids) => ids.forEach(hydrate));
      })
      .catch(() => {
        /* not running inside Tauri (tests, plain browser) */
      });
    return () => {
      closed = true;
      stop?.();
    };
  }, [commit]);

  const track = useCallback(
    (session: string) => {
      if (!current.current[session]) commit({ ...current.current, [session]: emptyRun() });
    },
    [commit],
  );

  return { sessions, track };
}
