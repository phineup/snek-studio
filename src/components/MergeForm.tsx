// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Merges a LoRA adapter into its base with `snek-tune merge`.

import { useState } from "react";
import { Button } from "@/components/ui/button";
import { api, errorText } from "../lib/api";
import { Muted, Notice, Row, Section, TextField } from "./common";

interface Props {
  session: string;
  adapter: string;
  onStarted: (session: string) => void;
  onClose: () => void;
}

export function MergeForm({ session, adapter, onStarted, onClose }: Props) {
  const [out, setOut] = useState("");
  const [base, setBase] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const start = () => {
    setBusy(true);
    setErr(undefined);
    api
      .merge({ session, adapter, out: out.trim() || undefined, base: base.trim() || undefined })
      .then(onStarted)
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  };
  return (
    <Section title="Merge adapter">
      <code className="text-xs break-all">{adapter}</code>
      <div className="grid gap-3 md:grid-cols-2">
        <TextField label="Output directory" value={out} placeholder="merged/ in the run directory" onChange={(e) => setOut(e.target.value)} />
        <TextField label="Base model" value={base} placeholder="the adapter's own base" onChange={(e) => setBase(e.target.value)} />
      </div>
      <Muted>The merged model is a full copy of the base in 32-bit floats; make sure the disk has room for it.</Muted>
      {err && <Notice tone="error">{err}</Notice>}
      <Row>
        <Button onClick={start} disabled={busy}>
          Start merge
        </Button>
        <Button variant="outline" onClick={onClose}>
          Close
        </Button>
      </Row>
    </Section>
  );
}
