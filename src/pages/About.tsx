// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// About window: shows the proprietary notice (NOTICE) and the license text (LICENSE).

import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Muted, Notice } from "../components/common";
import { api, errorText, type About } from "../lib/api";

export const COPYRIGHT = "Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.";

const TEXT = "rounded-lg border bg-card p-3 font-mono text-xs whitespace-pre-wrap";

export function AboutPage() {
  const [about, setAbout] = useState<About>();
  const [err, setErr] = useState<string>();
  useEffect(() => {
    api
      .about()
      .then(setAbout)
      .catch((e) => setErr(errorText(e)));
  }, []);
  return (
    <main className="flex max-w-[640px] flex-col gap-3 p-6 text-sm">
      <h1 className="text-xl font-semibold">
        snek-studio <Muted>{about?.version}</Muted>
      </h1>
      <p>
        <b>{COPYRIGHT}</b>
      </p>
      <p>This application is proprietary to Phineup. It is not open source.</p>
      {err && <Notice tone="error">{err}</Notice>}
      {about && (
        <>
          <h2 className="font-semibold">Notice</h2>
          <pre className={TEXT}>{about.notice}</pre>
          <Collapsible className="flex flex-col items-start gap-2">
            <CollapsibleTrigger render={<Button variant="outline" />}>License</CollapsibleTrigger>
            <CollapsibleContent>
              <pre className={TEXT}>{about.license}</pre>
            </CollapsibleContent>
          </Collapsible>
        </>
      )}
    </main>
  );
}
