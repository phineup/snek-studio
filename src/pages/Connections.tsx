// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Connections: this machine (hardware detection) and saved SSH, Modal and RunPod connections.
// Only metadata goes to SQLite; secret fields go to the OS keychain through the backend.

import { useCallback, useEffect, useState } from "react";
import { api, bytes, errorText, type Connection, type Health, type Kind } from "../lib/api";

interface FieldDef {
  key: string;
  label: string;
  secret?: boolean;
  type?: "text" | "number" | "select";
  options?: string[];
  placeholder?: string;
  help?: string;
}

/** Fields per kind; non-secret keys match the job contract's `target.<kind>` fields. */
export const FIELDS: Record<Exclude<Kind, "local">, FieldDef[]> = {
  ssh: [
    { key: "host", label: "Host", placeholder: "gpu.example.com" },
    { key: "user", label: "User", placeholder: "ubuntu" },
    { key: "port", label: "Port", type: "number", placeholder: "22" },
    { key: "workdir", label: "Remote workdir", placeholder: "~/snek-tune" },
    { key: "python", label: "Remote python command", placeholder: "empty: sync and use uv" },
    {
      key: "identity_file",
      label: "Identity file",
      placeholder: "~/.ssh/id_ed25519",
      help: "Private key for ssh -i; empty uses the ssh config and agent. Passphrases stay in ssh-agent; the app never stores SSH passwords.",
    },
  ],
  modal: [
    { key: "gpu", label: "GPU", placeholder: "A100" },
    { key: "app", label: "App name", placeholder: "snek-tune" },
    { key: "timeout_minutes", label: "Timeout (minutes)", type: "number", placeholder: "60" },
    { key: "token_id", label: "Token ID", secret: true, placeholder: "ak-..." },
    { key: "token_secret", label: "Token secret", secret: true, placeholder: "as-..." },
  ],
  runpod: [
    { key: "gpu_type", label: "GPU type", placeholder: "NVIDIA A100 80GB PCIe" },
    { key: "cloud", label: "Cloud", type: "select", options: ["community", "secure"] },
    { key: "volume_gb", label: "Volume (GB)", type: "number", placeholder: "50" },
    { key: "api_key", label: "API key", secret: true, placeholder: "rpa_..." },
  ],
};

const KIND_LABEL: Record<Kind, string> = { local: "This machine", ssh: "SSH host", modal: "Modal", runpod: "RunPod" };

export function HealthBadge({ health, busy }: { health?: Health; busy?: boolean }) {
  if (busy) return <span className="badge badge-running">checking…</span>;
  if (!health) return <span className="badge">not checked</span>;
  const label = { ok: "ok", warning: "warning", error: "error", not_configured: "not configured" }[health.state];
  return <span className={`badge health-${health.state}`}>{label}</span>;
}

function LocalCard() {
  const [health, setHealth] = useState<Health>();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const check = useCallback(() => {
    setBusy(true);
    setErr(undefined);
    api
      .check(null)
      .then(setHealth)
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  }, []);
  useEffect(check, [check]);
  const info = health?.local;
  return (
    <section className="card">
      <div className="row">
        <h3>This machine</h3>
        <HealthBadge health={health} busy={busy} />
        <span className="spacer" />
        <button onClick={check} disabled={busy}>
          Re-check
        </button>
      </div>
      {err && <div className="alert alert-error">{err}</div>}
      {health && <p>{health.message}</p>}
      {info && (
        <dl className="kv">
          <dt>OS</dt>
          <dd>
            {info.os_version || info.os} ({info.arch}){info.hostname ? `, ${info.hostname}` : ""}
          </dd>
          <dt>CPU</dt>
          <dd>
            {info.cpu_brand}, {info.cpu_cores} cores
          </dd>
          <dt>Memory</dt>
          <dd>
            {bytes(info.memory_total)} total, {bytes(info.memory_available)} available
          </dd>
          <dt>Disk</dt>
          <dd>
            {bytes(info.disk_free)} free of {bytes(info.disk_total)} ({info.disk_path})
          </dd>
          <dt>Backend</dt>
          <dd>
            <b>{info.backend.toUpperCase()}</b>
            {info.backend === "mps" && " (Apple Silicon, PyTorch MPS)"}
            {info.backend === "cpu" && " (no CUDA GPU or Apple Silicon found)"}
          </dd>
          <dt>GPU</dt>
          <dd>
            {info.gpus.length === 0
              ? "none"
              : info.gpus.map((g) => `${g.name}${g.memory_mb ? `, ${bytes(g.memory_mb * 1024 * 1024)}` : ""}${g.driver ? `, driver ${g.driver}` : ""}`).join("; ")}
          </dd>
        </dl>
      )}
      {health && health.details.length > 0 && (
        <ul className="small muted">
          {health.details.map((d) => (
            <li key={d}>{d}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

interface FormState {
  id?: string;
  kind: Exclude<Kind, "local">;
  name: string;
  values: Record<string, string>;
  storedSecrets: string[];
  clear: string[];
}

function emptyForm(kind: FormState["kind"]): FormState {
  return { kind, name: "", values: {}, storedSecrets: [], clear: [] };
}

function ConnectionForm({ initial, onSaved, onCancel }: { initial: FormState; onSaved: (c: Connection) => void; onCancel: () => void }) {
  const [f, setF] = useState<FormState>(initial);
  const [err, setErr] = useState<string>();
  const [busy, setBusy] = useState(false);
  const defs = FIELDS[f.kind];
  const save = () => {
    setBusy(true);
    setErr(undefined);
    const config: Record<string, unknown> = {};
    const secrets: Record<string, string> = {};
    for (const d of defs) {
      const v = (f.values[d.key] ?? "").trim();
      if (d.secret) secrets[d.key] = v;
      else if (v !== "") config[d.key] = d.type === "number" ? Number(v) : v;
    }
    api
      .saveConnection({ id: f.id, kind: f.kind, name: f.name, config, secrets, clear_secrets: f.clear })
      .then(onSaved)
      .catch((e) => setErr(errorText(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section className="card">
      <h3>{f.id ? "Edit connection" : "New connection"}</h3>
      <div className="form-grid">
        <label>
          Kind
          <select
            value={f.kind}
            disabled={!!f.id}
            onChange={(e) => setF(emptyForm(e.target.value as FormState["kind"]))}
            aria-label="Kind"
          >
            <option value="ssh">SSH host</option>
            <option value="modal">Modal</option>
            <option value="runpod">RunPod</option>
          </select>
        </label>
        <label>
          Name
          <input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="my-gpu-box" aria-label="Name" />
        </label>
        {defs.map((d) => {
          const stored = d.secret && f.storedSecrets.includes(d.key) && !f.clear.includes(d.key);
          return (
            <label key={d.key}>
              {d.label}
              {d.secret && <span className="muted small"> (OS keychain)</span>}
              {d.type === "select" ? (
                <select value={f.values[d.key] ?? ""} onChange={(e) => setF({ ...f, values: { ...f.values, [d.key]: e.target.value } })}>
                  <option value="">default</option>
                  {d.options!.map((o) => (
                    <option key={o}>{o}</option>
                  ))}
                </select>
              ) : (
                <input
                  aria-label={d.label}
                  type={d.secret ? "password" : d.type === "number" ? "number" : "text"}
                  autoComplete="off"
                  value={f.values[d.key] ?? ""}
                  placeholder={stored ? "stored; type to replace" : d.placeholder}
                  onChange={(e) => setF({ ...f, values: { ...f.values, [d.key]: e.target.value } })}
                />
              )}
              {stored && (
                <button type="button" className="link small" onClick={() => setF({ ...f, clear: [...f.clear, d.key] })}>
                  remove stored {d.label.toLowerCase()}
                </button>
              )}
              {d.help && <span className="muted small">{d.help}</span>}
            </label>
          );
        })}
      </div>
      {err && <div className="alert alert-error">{err}</div>}
      <div className="row">
        <button className="primary" onClick={save} disabled={busy || f.name.trim() === ""}>
          Save
        </button>
        <button onClick={onCancel}>Cancel</button>
      </div>
    </section>
  );
}

export function ConnectionsPage({ onChanged }: { onChanged?: () => void }) {
  const [list, setList] = useState<Connection[]>([]);
  const [health, setHealth] = useState<Record<string, Health>>({});
  const [busy, setBusy] = useState<Record<string, boolean>>({});
  const [form, setForm] = useState<FormState | null>(null);
  const [err, setErr] = useState<string>();

  const load = useCallback(() => {
    api
      .connections()
      .then(setList)
      .catch((e) => setErr(errorText(e)));
  }, []);
  useEffect(load, [load]);

  const check = (id: string) => {
    setBusy((b) => ({ ...b, [id]: true }));
    api
      .check(id)
      .then((h) => setHealth((m) => ({ ...m, [id]: h })))
      .catch((e) => setHealth((m) => ({ ...m, [id]: { state: "error", message: errorText(e), details: [], checked_at: Date.now() } })))
      .finally(() => setBusy((b) => ({ ...b, [id]: false })));
  };

  const edit = (c: Connection) =>
    setForm({
      id: c.id,
      kind: c.kind as FormState["kind"],
      name: c.name,
      values: Object.fromEntries(Object.entries(c.config).map(([k, v]) => [k, String(v ?? "")])),
      storedSecrets: c.secret_keys,
      clear: [],
    });

  const remove = (c: Connection) => {
    if (!window.confirm(`Delete connection "${c.name}" and its keychain secrets?`)) return;
    api
      .deleteConnection(c.id)
      .then(() => {
        load();
        onChanged?.();
      })
      .catch((e) => setErr(errorText(e)));
  };

  return (
    <div className="page">
      <h1>Connections</h1>
      <LocalCard />
      {err && <div className="alert alert-error">{err}</div>}
      {list.map((c) => (
        <section className="card" key={c.id}>
          <div className="row">
            <h3>{c.name}</h3>
            <span className="muted">{KIND_LABEL[c.kind]}</span>
            <HealthBadge health={health[c.id]} busy={busy[c.id]} />
            <span className="spacer" />
            <button onClick={() => check(c.id)} disabled={busy[c.id]}>
              Check
            </button>
            <button onClick={() => edit(c)}>Edit</button>
            <button className="danger" onClick={() => remove(c)}>
              Delete
            </button>
          </div>
          <div className="small muted">
            {Object.entries(c.config)
              .map(([k, v]) => `${k}: ${v}`)
              .join(" · ") || "no settings"}
            {c.secret_keys.length > 0 && ` · keychain: ${c.secret_keys.join(", ")}`}
          </div>
          {health[c.id] && (
            <div className={`alert health-alert-${health[c.id].state}`}>
              {health[c.id].message}
              {health[c.id].details.map((d) => (
                <div key={d} className="small">
                  {d}
                </div>
              ))}
            </div>
          )}
        </section>
      ))}
      {form ? (
        <ConnectionForm
          key={form.id ?? form.kind}
          initial={form}
          onCancel={() => setForm(null)}
          onSaved={() => {
            setForm(null);
            load();
            onChanged?.();
          }}
        />
      ) : (
        <div className="row">
          <button onClick={() => setForm(emptyForm("ssh"))}>Add SSH host</button>
          <button onClick={() => setForm(emptyForm("modal"))}>Add Modal</button>
          <button onClick={() => setForm(emptyForm("runpod"))}>Add RunPod</button>
        </div>
      )}
    </div>
  );
}
