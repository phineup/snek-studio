// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { Badge } from "@/components/ui/badge";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
} from "@/components/ui/sidebar";
import { api, type Connection } from "./lib/api";
import { useRuns } from "./lib/useRuns";
import { AboutPage, COPYRIGHT } from "./pages/About";
import { ArtifactsPage } from "./pages/Artifacts";
import { ComparePage } from "./pages/Compare";
import { ConnectionsPage } from "./pages/Connections";
import { JobBuilderPage } from "./pages/JobBuilder";
import { RunsPage } from "./pages/Runs";
import { SettingsPage } from "./pages/Settings";

type Page = "connections" | "builder" | "runs" | "compare" | "artifacts" | "settings";

const NAV: [Page, string][] = [
  ["connections", "Connections"],
  ["builder", "Job builder"],
  ["runs", "Runs"],
  ["compare", "Compare"],
  ["artifacts", "Artifacts"],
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
    <SidebarProvider style={{ "--sidebar-width": "12.5rem" } as CSSProperties}>
      <Sidebar collapsible="none" className="sticky top-0 h-svh shrink-0 border-r">
        <SidebarHeader className="px-4 pt-4 text-base font-semibold">snek-studio</SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarMenu aria-label="Pages">
              {NAV.map(([id, label]) => (
                <SidebarMenuItem key={id}>
                  <SidebarMenuButton isActive={page === id} aria-current={page === id ? "page" : undefined} onClick={() => setPage(id)}>
                    {label}
                    {id === "runs" && running > 0 && (
                      <Badge className="ml-auto" aria-label={`${running} running`}>
                        {running}
                      </Badge>
                    )}
                  </SidebarMenuButton>
                </SidebarMenuItem>
              ))}
            </SidebarMenu>
          </SidebarGroup>
        </SidebarContent>
        <SidebarFooter>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton onClick={() => api.openAbout().catch(() => {})}>About</SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
          <div className="px-2 text-[10.5px] text-muted-foreground">{COPYRIGHT}</div>
        </SidebarFooter>
      </Sidebar>
      <SidebarInset className="min-w-0 px-6 pt-5 pb-10">
        {page === "connections" && <ConnectionsPage onChanged={loadConnections} />}
        {/* Kept mounted so the editor text and live run survive page switches. */}
        <div hidden={page !== "builder"}>
          <JobBuilderPage connections={connections} sessions={sessions} track={track} />
        </div>
        {page === "runs" && <RunsPage connections={connections} sessions={sessions} track={track} />}
        {page === "compare" && <ComparePage sessions={sessions} />}
        {page === "artifacts" && <ArtifactsPage sessions={sessions} track={track} />}
        {page === "settings" && <SettingsPage />}
      </SidebarInset>
    </SidebarProvider>
  );
}

export default function App() {
  const view = new URLSearchParams(window.location.search).get("view");
  return view === "about" ? <AboutPage /> : <MainWindow />;
}
