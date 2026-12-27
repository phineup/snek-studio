// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Muted, Notice, Page, Row, Section, TextField } from "../components/common";
import { api, errorText, type Settings } from "../lib/api";

function HfToken({ stored, onChanged }: { stored: boolean; onChanged: () => void }) {
  const [token, setToken] = useState("");
  const [err, setErr] = useState<string>();
  const save = (value: string) => {
    setErr(undefined);
    api
      .setHfToken(value)
      .then(() => {
        setToken("");
        onChanged();
      })
      .catch((e) => setErr(errorText(e)));
  };
  return (
    <Section>
      <TextField
        label="Hugging Face token (OS keychain)"
        type="password"
        autoComplete="off"
        value={token}
        placeholder={stored ? "stored; type to replace" : "hf_..."}
        onChange={(e) => setToken(e.target.value)}
        description={
          <>
            Given to snek-tune as <code>HF_TOKEN</code> for gated base models and for pushes.
          </>
        }
      />
      <Row>
        <Button variant="outline" onClick={() => save(token)} disabled={token.trim() === ""}>
          Save token
        </Button>
        {stored && (
          <Button variant="destructive" onClick={() => save("")}>
            Remove token
          </Button>
        )}
      </Row>
      {err && <Notice tone="error">{err}</Notice>}
    </Section>
  );
}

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
    <Page title="Settings">
      <Section>
        <TextField
          label="snek-tune program"
          value={cli}
          placeholder="snek-tune (from PATH, or $SNEK_TUNE_BIN)"
          onChange={(e) => setCli(e.target.value)}
          description={
            <>
              In use: <code>{s?.resolved_cli}</code>. For the real suite use its venv binary, e.g.{" "}
              <code>…/snek-tune/.venv/bin/snek-tune</code>; for the fake suite, <code>fixtures/fake-snek-tune</code>.
            </>
          }
        />
        <TextField
          label="Working directory"
          value={workdir}
          placeholder={s?.data_dir}
          onChange={(e) => setWorkdir(e.target.value)}
          description={
            <>
              snek-tune runs here; relative data and output paths and <code>runs/tune</code> resolve against it. In use:{" "}
              <code>{s?.resolved_workdir}</code>.
            </>
          }
        />
        <Row>
          <Button onClick={save}>Save</Button>
        </Row>
        {msg && <Notice tone={msg.ok ? "ok" : "error"}>{msg.text}</Notice>}
      </Section>
      <HfToken stored={s?.hf_token_set ?? false} onChanged={load} />
      <Muted>
        App data (SQLite database and job files): <code>{s?.data_dir}</code>. Secrets are kept only in the OS keychain.
      </Muted>
    </Page>
  );
}
