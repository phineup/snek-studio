// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// Connections: this machine (hardware detection) and saved SSH, Modal and RunPod connections.
// Only metadata goes to SQLite; secret fields go to the OS keychain through the backend.

import { useCallback, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { ConfirmButton, KeyValues, Muted, Notice, Page, Row, Section, SelectField, StateBadge, TextField } from "../components/common";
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
  if (busy) return <StateBadge state="running">checking…</StateBadge>;
  if (!health) return <StateBadge state="unknown">not checked</StateBadge>;
  return <StateBadge state={health.state}>{health.state.replace("_", " ")}</StateBadge>;
}

/** Backend choice "none": the contract's default applies. */
const DEFAULT = "default";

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
    <Section
      title="This machine"
      extra={
        <>
          <HealthBadge health={health} busy={busy} />
          <span className="flex-1" />
          <Button variant="outline" onClick={check} disabled={busy}>
            Re-check
          </Button>
        </>
      }
    >
      {err && <Notice tone="error">{err}</Notice>}
      {health && <p>{health.message}</p>}
      {info && (
        <KeyValues
          items={[
            ["OS", `${info.os_version || info.os} (${info.arch})${info.hostname ? `, ${info.hostname}` : ""}`],
            ["CPU", `${info.cpu_brand}, ${info.cpu_cores} cores`],
            ["Memory", `${bytes(info.memory_total)} total, ${bytes(info.memory_available)} available`],
            ["Disk", `${bytes(info.disk_free)} free of ${bytes(info.disk_total)} (${info.disk_path})`],
            [
              "Backend",
              `${info.backend.toUpperCase()}${info.backend === "mps" ? " (Apple Silicon, PyTorch MPS)" : info.backend === "cpu" ? " (no CUDA GPU or Apple Silicon found)" : ""}`,
            ],
            [
              "GPU",
              info.gpus.map((g) => `${g.name}${g.memory_mb ? `, ${bytes(g.memory_mb * 1024 * 1024)}` : ""}${g.driver ? `, driver ${g.driver}` : ""}`).join("; ") || "none",
            ],
          ]}
        />
      )}
      {health && health.details.length > 0 && (
        <ul className="list-disc pl-5 text-xs text-muted-foreground">
          {health.details.map((d) => (
            <li key={d}>{d}</li>
          ))}
        </ul>
      )}
    </Section>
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
  const setValue = (key: string, v: string) => setF((o) => ({ ...o, values: { ...o.values, [key]: v } }));
  return (
    <Section title={f.id ? "Edit connection" : `New ${KIND_LABEL[f.kind]} connection`}>
      <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
        <TextField label="Name" value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="my-gpu-box" />
        {defs.map((d) => {
          const stored = d.secret && f.storedSecrets.includes(d.key) && !f.clear.includes(d.key);
          const value = f.values[d.key] ?? "";
          if (d.type === "select")
            return (
              <SelectField
                key={d.key}
                label={d.label}
                value={value || DEFAULT}
                options={[DEFAULT, ...d.options!].map((o) => ({ value: o, label: o }))}
                onChange={(v) => setValue(d.key, v === DEFAULT ? "" : v)}
              />
            );
          return (
            <div key={d.key} className="flex flex-col items-start gap-1">
              <TextField
                label={d.label}
                type={d.secret ? "password" : d.type === "number" ? "number" : "text"}
                autoComplete="off"
                value={value}
                placeholder={stored ? "stored; type to replace" : d.placeholder}
                onChange={(e) => setValue(d.key, e.target.value)}
                description={d.secret ? "Kept in the OS keychain." : d.help}
              />
              {stored && (
                <Button variant="link" size="xs" className="px-0" onClick={() => setF({ ...f, clear: [...f.clear, d.key] })}>
                  Remove stored {d.label.toLowerCase()}
                </Button>
              )}
            </div>
          );
        })}
      </div>
      {err && <Notice tone="error">{err}</Notice>}
      <Row>
        <Button onClick={save} disabled={busy || f.name.trim() === ""}>
          Save
        </Button>
        <Button variant="outline" onClick={onCancel}>
          Cancel
        </Button>
      </Row>
    </Section>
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
    api
      .deleteConnection(c.id)
      .then(() => {
        load();
        onChanged?.();
      })
      .catch((e) => setErr(errorText(e)));
  };

  const TONE = { ok: "ok", warning: "warning", error: "error", not_configured: "warning" } as const;
  return (
    <Page title="Connections">
      <LocalCard />
      {err && <Notice tone="error">{err}</Notice>}
      {list.map((c) => (
        <Section
          key={c.id}
          title={c.name}
          extra={
            <>
              <Muted>{KIND_LABEL[c.kind]}</Muted>
              <HealthBadge health={health[c.id]} busy={busy[c.id]} />
              <span className="flex-1" />
              <Button variant="outline" onClick={() => check(c.id)} disabled={busy[c.id]} aria-label={`Check ${c.name}`}>
                Check
              </Button>
              <Button variant="outline" onClick={() => edit(c)} aria-label={`Edit ${c.name}`}>
                Edit
              </Button>
              <ConfirmButton
                destructive
                aria-label={`Delete ${c.name}`}
                title={`Delete ${c.name}?`}
                description={`This deletes the connection "${c.name}" and its keychain secrets.`}
                action="Delete connection"
                onConfirm={() => remove(c)}
              >
                Delete
              </ConfirmButton>
            </>
          }
        >
          <Muted>
            {Object.entries(c.config)
              .map(([k, v]) => `${k}: ${v}`)
              .join(" · ") || "no settings"}
            {c.secret_keys.length > 0 && ` · keychain: ${c.secret_keys.join(", ")}`}
          </Muted>
          {health[c.id] && (
            <Notice tone={TONE[health[c.id].state]}>
              {health[c.id].message}
              {health[c.id].details.map((d) => (
                <div key={d} className="text-xs text-muted-foreground">
                  {d}
                </div>
              ))}
            </Notice>
          )}
        </Section>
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
        <Row>
          <Button variant="outline" onClick={() => setForm(emptyForm("ssh"))}>
            Add SSH host
          </Button>
          <Button variant="outline" onClick={() => setForm(emptyForm("modal"))}>
            Add Modal
          </Button>
          <Button variant="outline" onClick={() => setForm(emptyForm("runpod"))}>
            Add RunPod
          </Button>
        </Row>
      )}
    </Page>
  );
}
