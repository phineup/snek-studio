// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Merges a LoRA adapter into its base with `snek-tune merge`.

import { useState } from "react";
import { api, errorText } from "../lib/api";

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
    <section className="card">
      <h3>Merge adapter</h3>
      <div className="small muted">
        <code>{adapter}</code>
      </div>
      <div className="form-grid">
        <label>
          Output directory
          <input aria-label="Output directory" value={out} placeholder="merged/ in the run directory" onChange={(e) => setOut(e.target.value)} />
        </label>
        <label>
          Base model
          <input aria-label="Base model" value={base} placeholder="the adapter's own base" onChange={(e) => setBase(e.target.value)} />
        </label>
      </div>
      <div className="small muted">The merged model is a full copy of the base in 32-bit floats; make sure the disk has room for it.</div>
      {err && <div className="alert alert-error">{err}</div>}
      <div className="row">
        <button className="primary" onClick={start} disabled={busy}>
          Start merge
        </button>
        <button onClick={onClose}>Close</button>
      </div>
    </section>
  );
}
