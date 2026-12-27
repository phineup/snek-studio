// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { useCallback, useEffect, useState } from "react";
import { api, type Connection } from "./lib/api";
import { useRuns } from "./lib/useRuns";
import { AboutPage, COPYRIGHT } from "./pages/About";
import { ConnectionsPage } from "./pages/Connections";
import { JobBuilderPage } from "./pages/JobBuilder";
import { RunsPage } from "./pages/Runs";
import { SettingsPage } from "./pages/Settings";

type Page = "connections" | "builder" | "runs" | "settings";

const NAV: [Page, string][] = [
  ["connections", "Connections"],
  ["builder", "Job builder"],
  ["runs", "Runs"],
  ["settings", "Settings"],
];

function MainWindow() {
  const [page, setPage] = useState<Page>("connections");
  const [connections, setConnections] = useState<Connection[]>([]);
  const { sessions, track } = useRuns();
  const loadConnections = useCallback(() => {
    api.connections().then(setConnections).catch(() => {});
  }, []);
  useEffect(loadConnections, [loadConnections]);
  const running = Object.values(sessions).filter((s) => s.status === "running").length;

  return (
    <div className="app">
      <nav className="sidebar">
        <div className="brand">snek-studio</div>
        {NAV.map(([id, label]) => (
          <button key={id} className={page === id ? "active" : ""} onClick={() => setPage(id)}>
            {label}
            {id === "runs" && running > 0 && <span className="count">{running}</span>}
          </button>
        ))}
        <span className="spacer" />
        <button onClick={() => api.openAbout().catch(() => {})}>About</button>
        <div className="legal">{COPYRIGHT}</div>
      </nav>
      <main>
        {page === "connections" && <ConnectionsPage onChanged={loadConnections} />}
        {/* Kept mounted so the editor text and live run survive page switches. */}
        <div hidden={page !== "builder"}>
          <JobBuilderPage connections={connections} sessions={sessions} track={track} />
        </div>
        {page === "runs" && <RunsPage connections={connections} sessions={sessions} track={track} />}
        {page === "settings" && <SettingsPage />}
      </main>
    </div>
  );
}

export default function App() {
  const view = new URLSearchParams(window.location.search).get("view");
  return view === "about" ? <AboutPage /> : <MainWindow />;
}
