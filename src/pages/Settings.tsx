// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { useEffect, useState } from "react";
import { api, errorText, type Settings } from "../lib/api";

export function SettingsPage() {
  const [s, setS] = useState<Settings>();
  const [cli, setCli] = useState("");
  const [workdir, setWorkdir] = useState("");
  const [msg, setMsg] = useState<{ ok: boolean; text: string }>();

  const load = () =>
    api
      .settings()
      .then((v) => {
        setS(v);
        setCli(v.snek_tune_path);
        setWorkdir(v.workdir);
      })
      .catch((e) => setMsg({ ok: false, text: errorText(e) }));
  useEffect(() => {
    load();
  }, []);

  const save = async () => {
    try {
      await api.setCliPath(cli);
      await api.setWorkdir(workdir);
      setMsg({ ok: true, text: "Saved." });
      load();
    } catch (e) {
      setMsg({ ok: false, text: errorText(e) });
    }
  };

  return (
    <div className="page">
      <h1>Settings</h1>
      <section className="card form-grid">
        <label>
          snek-tune program
          <input aria-label="snek-tune program" value={cli} placeholder="snek-tune (from PATH, or $SNEK_TUNE_BIN)" onChange={(e) => setCli(e.target.value)} />
          <span className="muted small">
            In use: <code>{s?.resolved_cli}</code>. For the real suite use its venv binary, e.g.{" "}
            <code>…/snek-tune/.venv/bin/snek-tune</code>; for the fake suite, <code>fixtures/fake-snek-tune</code>.
          </span>
        </label>
        <label>
          Working directory
          <input aria-label="Working directory" value={workdir} placeholder={s?.data_dir} onChange={(e) => setWorkdir(e.target.value)} />
          <span className="muted small">
            snek-tune runs here; relative data and output paths and <code>runs/tune</code> resolve against it. In use:{" "}
            <code>{s?.resolved_workdir}</code>.
          </span>
        </label>
        <div className="row">
          <button className="primary" onClick={save}>
            Save
          </button>
          {msg && <span className={msg.ok ? "muted" : "error-text"}>{msg.text}</span>}
        </div>
      </section>
      <section className="card small muted">
        App data (SQLite database and job files): <code>{s?.data_dir}</code>. Secrets are kept only in the OS keychain.
      </section>
    </div>
  );
}
