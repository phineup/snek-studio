// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! App core without Tauri types, so it can be unit tested: connections, health checks, job
//! launches and run bookkeeping.

use crate::runner::{self, RunHandle, RunnerItem, Sink};
use std::time::Duration;
use crate::secrets::{account, SecretStore};
use crate::store::{now_ms, ConnectionRecord, RunRecord, Store};
use crate::target::{self, Health, Kind, Mode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const SETTING_CLI: &str = "snek_tune_path";
/// Working directory for `snek-tune`; relative job paths (data, output, runs) resolve against it.
pub const SETTING_WORKDIR: &str = "workdir";
/// Time a run gets to stop after `snek-tune cancel` before it is signalled.
pub const CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectionInput {
    pub id: Option<String>,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub config: Value,
    /// Secret values to store; an empty string leaves a stored secret unchanged.
    #[serde(default)]
    pub secrets: HashMap<String, String>,
    /// Secret fields to delete from the keychain.
    #[serde(default)]
    pub clear_secrets: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartInput {
    pub mode: Mode,
    pub yaml: String,
    pub job_name: String,
    pub connection_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunnerPayload {
    pub session: String,
    pub seq: u64,
    pub item: RunnerItem,
}

pub type Emit = Arc<dyn Fn(RunnerPayload) + Send + Sync>;

pub struct Core {
    pub store: Mutex<Store>,
    pub secrets: Box<dyn SecretStore>,
    pub data_dir: PathBuf,
    /// Extra environment for every `snek-tune` call (tests and the fake suite use it).
    pub extra_env: Mutex<Vec<(String, String)>>,
    runs: Mutex<HashMap<String, Arc<RunHandle>>>,
    counter: AtomicU64,
}

fn new_id(prefix: &str, counter: &AtomicU64) -> String {
    format!("{prefix}-{}-{}", now_ms(), counter.fetch_add(1, Ordering::SeqCst))
}

impl Core {
    pub fn new(store: Store, secrets: Box<dyn SecretStore>, data_dir: PathBuf) -> Self {
        let _ = store.mark_stale_runs();
        Core {
            store: Mutex::new(store),
            secrets,
            data_dir,
            extra_env: Mutex::new(Vec::new()),
            runs: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        }
    }

    pub fn cli(&self) -> PathBuf {
        let setting = self.store.lock().unwrap().get_setting(SETTING_CLI).ok().flatten();
        target::resolve_cli(setting.as_deref())
    }

    pub fn set_cli(&self, path: &str) -> Result<(), String> {
        self.store.lock().unwrap().set_setting(SETTING_CLI, path.trim())
    }

    /// The `snek-tune` working directory: the setting, else the app data directory.
    pub fn workdir(&self) -> PathBuf {
        match self.store.lock().unwrap().get_setting(SETTING_WORKDIR).ok().flatten() {
            Some(s) if !s.trim().is_empty() => PathBuf::from(s.trim()),
            _ => self.data_dir.clone(),
        }
    }

    pub fn set_workdir(&self, path: &str) -> Result<(), String> {
        let p = path.trim();
        if !p.is_empty() && !std::path::Path::new(p).is_dir() {
            return Err(format!("`{p}` is not a directory"));
        }
        self.store.lock().unwrap().set_setting(SETTING_WORKDIR, p)
    }

    pub fn save_connection(&self, input: ConnectionInput) -> Result<ConnectionRecord, String> {
        let kind = Kind::parse(&input.kind)?;
        if kind == Kind::Local {
            return Err("the local connection is built in".into());
        }
        let name = input.name.trim();
        if name.is_empty() {
            return Err("name is required".into());
        }
        let config = match input.config {
            Value::Null => Value::Object(Default::default()),
            Value::Object(m) => {
                for k in m.keys() {
                    if kind.secret_fields().contains(&k.as_str()) {
                        return Err(format!("`{k}` is a secret and cannot be stored as metadata"));
                    }
                    if !kind.config_fields().contains(&k.as_str()) {
                        return Err(format!("unknown {} field `{k}`", kind.as_str()));
                    }
                }
                Value::Object(m)
            }
            _ => return Err("config must be an object".into()),
        };
        for k in input.secrets.keys().chain(input.clear_secrets.iter()) {
            if !kind.secret_fields().contains(&k.as_str()) {
                return Err(format!("unknown {} secret `{k}`", kind.as_str()));
            }
        }

        let store = self.store.lock().unwrap();
        let existing = match &input.id {
            Some(id) => Some(store.get_connection(id)?.ok_or_else(|| format!("no connection `{id}`"))?),
            None => None,
        };
        let id = existing.as_ref().map(|c| c.id.clone()).unwrap_or_else(|| new_id(kind.as_str(), &self.counter));
        let mut keys: BTreeSet<String> = existing.as_ref().map(|c| c.secret_keys.iter().cloned().collect()).unwrap_or_default();
        for (k, v) in &input.secrets {
            if !v.is_empty() {
                self.secrets.set(&account(&id, k), v)?;
                keys.insert(k.clone());
            }
        }
        for k in &input.clear_secrets {
            self.secrets.delete(&account(&id, k))?;
            keys.remove(k);
        }
        let now = now_ms();
        let rec = ConnectionRecord {
            id,
            kind: kind.as_str().into(),
            name: name.into(),
            config,
            secret_keys: keys.into_iter().collect(),
            created_at: existing.as_ref().map_or(now, |c| c.created_at),
            updated_at: now,
        };
        store.upsert_connection(&rec)?;
        Ok(rec)
    }

    pub fn delete_connection(&self, id: &str) -> Result<(), String> {
        let store = self.store.lock().unwrap();
        let rec = store.get_connection(id)?.ok_or_else(|| format!("no connection `{id}`"))?;
        if let Ok(kind) = Kind::parse(&rec.kind) {
            for f in kind.secret_fields() {
                self.secrets.delete(&account(id, f))?;
            }
        }
        store.delete_connection(id)?;
        Ok(())
    }

    fn connection(&self, id: Option<&str>) -> Result<Option<ConnectionRecord>, String> {
        match id.filter(|s| !s.is_empty() && *s != "local") {
            None => Ok(None),
            Some(id) => self
                .store
                .lock()
                .unwrap()
                .get_connection(id)?
                .map(Some)
                .ok_or_else(|| format!("no connection `{id}`")),
        }
    }

    /// Health of a connection; `None` or `"local"` checks this machine.
    pub fn check(&self, id: Option<&str>) -> Result<Health, String> {
        let conn = self.connection(id)?;
        let t = target::for_connection(conn.as_ref(), self.cli(), self.data_dir.clone(), self.secrets.as_ref())?;
        Ok(t.health())
    }

    /// Writes the job file, starts `snek-tune <mode> <job> --json` and returns the session id.
    pub fn start(self: &Arc<Self>, input: StartInput, emit: Emit) -> Result<String, String> {
        let conn = self.connection(input.connection_id.as_deref())?;
        let session = new_id("s", &self.counter);
        let jobs = self.data_dir.join("jobs");
        std::fs::create_dir_all(&jobs).map_err(|e| format!("cannot create {}: {e}", jobs.display()))?;
        let job_path = jobs.join(format!("{session}.yaml"));
        std::fs::write(&job_path, &input.yaml).map_err(|e| format!("cannot write job file: {e}"))?;

        let name = if input.job_name.trim().is_empty() { "unnamed".to_string() } else { input.job_name.trim().to_string() };
        self.store.lock().unwrap().insert_run(&RunRecord {
            id: session.clone(),
            mode: input.mode.as_str().into(),
            job_name: name,
            connection_id: conn.as_ref().map(|c| c.id.clone()),
            job_yaml: input.yaml.clone(),
            cli_run_id: None,
            status: "running".into(),
            error: None,
            started_at: now_ms(),
            finished_at: None,
        })?;

        let seq = Arc::new(AtomicU64::new(0));
        let core = Arc::clone(self);
        let sess = session.clone();
        let sink: Sink = Arc::new(move |item: RunnerItem| {
            let n = seq.fetch_add(1, Ordering::SeqCst);
            {
                let store = core.store.lock().unwrap();
                if let Ok(v) = serde_json::to_value(&item) {
                    let _ = store.add_item(&sess, n, &v);
                }
                match &item {
                    RunnerItem::Event { event } => {
                        if let Some(id) = &event.run_id {
                            let _ = store.set_cli_run_id(&sess, id);
                        }
                    }
                    RunnerItem::Exit { exit } => {
                        let _ = store.finish_run(&sess, exit.status.as_str(), exit.error.as_deref());
                    }
                    _ => {}
                }
            }
            if matches!(item, RunnerItem::Exit { .. }) {
                core.runs.lock().unwrap().remove(&sess);
            }
            emit(RunnerPayload { session: sess.clone(), seq: n, item });
        });

        // Hold the map lock across launch so a very fast Exit cannot remove the entry before
        // it is inserted.
        let workdir = self.workdir();
        let mut runs = self.runs.lock().unwrap();
        let launched = target::for_connection(conn.as_ref(), self.cli(), self.data_dir.clone(), self.secrets.as_ref())
            .and_then(|t| t.command(input.mode, &job_path))
            .and_then(|mut spec| {
                spec.cwd = Some(workdir);
                spec.env.extend(self.extra_env.lock().unwrap().iter().cloned());
                runner::spawn(&spec, sink)
            });
        match launched {
            Ok(h) => {
                runs.insert(session.clone(), Arc::new(h));
                Ok(session)
            }
            Err(e) => {
                drop(runs);
                let _ = self.store.lock().unwrap().finish_run(&session, "failed", Some(&e));
                Err(e)
            }
        }
    }

    /// Cancels a run the way the suite expects: `snek-tune cancel <run-id>` first (the run
    /// stops after its current step and reports `cancelled`), a signal only if that does not
    /// end it within [`CANCEL_GRACE`]. Validate/plan calls are signalled right away.
    pub fn cancel(&self, session: &str) -> Result<(), String> {
        let h = self
            .runs
            .lock()
            .unwrap()
            .get(session)
            .cloned()
            .ok_or_else(|| format!("run `{session}` is not active"))?;
        let rec = self.store.lock().unwrap().get_run(session)?;
        let graceful = match rec {
            Some(r) if r.mode == "run" && r.cli_run_id.is_some() => {
                let conn = self.connection(r.connection_id.as_deref()).ok().flatten();
                target::for_connection(conn.as_ref(), self.cli(), self.data_dir.clone(), self.secrets.as_ref())
                    .and_then(|t| t.cancel_command(r.cli_run_id.as_deref().unwrap_or_default()))
                    .ok()
                    .map(|mut spec| {
                        spec.cwd = Some(self.workdir());
                        spec.env.extend(self.extra_env.lock().unwrap().iter().cloned());
                        spec
                    })
            }
            _ => None,
        };
        let grace = if graceful.is_some() { CANCEL_GRACE } else { Duration::ZERO };
        h.cancel_with(graceful, grace);
        Ok(())
    }

    pub fn active_sessions(&self) -> Vec<String> {
        self.runs.lock().unwrap().keys().cloned().collect()
    }

    /// Blocks until the run ends (tests and shutdown).
    pub fn wait(&self, session: &str) {
        let h = self.runs.lock().unwrap().get(session).cloned();
        if let Some(h) = h {
            h.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecrets;
    use serde_json::json;

    fn core() -> (Arc<Core>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let c = Core::new(Store::open_in_memory().unwrap(), Box::new(MemorySecrets::default()), dir.path().to_path_buf());
        (Arc::new(c), dir)
    }

    fn input(kind: &str, config: Value, secrets: &[(&str, &str)]) -> ConnectionInput {
        ConnectionInput {
            id: None,
            kind: kind.into(),
            name: "x".into(),
            config,
            secrets: secrets.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            clear_secrets: vec![],
        }
    }

    #[test]
    fn secrets_never_reach_sqlite() {
        let (c, _d) = core();
        assert!(c.save_connection(input("runpod", json!({"api_key": "k"}), &[])).is_err());
        assert!(c.save_connection(input("runpod", json!({"bogus": 1}), &[])).is_err());
        assert!(c.save_connection(input("local", json!({}), &[])).is_err());
        let rec = c.save_connection(input("runpod", json!({"gpu_type": "A40"}), &[("api_key", "rp-123")])).unwrap();
        assert_eq!(rec.secret_keys, vec!["api_key"]);
        assert!(!serde_json::to_string(&rec).unwrap().contains("rp-123"));
        assert_eq!(c.secrets.get(&account(&rec.id, "api_key")).unwrap().as_deref(), Some("rp-123"));

        // Update without a new value keeps the secret; clearing removes it.
        let mut up = input("runpod", json!({"gpu_type": "A100"}), &[("api_key", "")]);
        up.id = Some(rec.id.clone());
        let rec2 = c.save_connection(up).unwrap();
        assert_eq!(rec2.secret_keys, vec!["api_key"]);
        let mut clr = input("runpod", json!({}), &[]);
        clr.id = Some(rec.id.clone());
        clr.clear_secrets = vec!["api_key".into()];
        assert!(c.save_connection(clr).unwrap().secret_keys.is_empty());
        assert_eq!(c.check(Some(&rec.id)).unwrap().state, target::HealthState::NotConfigured);

        c.delete_connection(&rec.id).unwrap();
        assert!(c.store.lock().unwrap().list_connections().unwrap().is_empty());
    }

    fn fake() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/fake-snek-tune").display().to_string()
    }

    fn collect() -> (Emit, Arc<Mutex<Vec<RunnerPayload>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g2 = Arc::clone(&got);
        (Arc::new(move |p| g2.lock().unwrap().push(p)), got)
    }

    #[cfg(unix)]
    #[test]
    fn start_records_run_and_items() {
        let (c, dir) = core();
        *c.extra_env.lock().unwrap() = vec![("FAKE_SNEK_TUNE_DELAY".into(), "0".into())];
        c.set_cli(&fake()).unwrap();
        for (mode, cli_run_id) in [(Mode::Plan, false), (Mode::Run, true)] {
            let (emit, got) = collect();
            let s = c
                .start(StartInput { mode, yaml: "name: t\n".into(), job_name: "t".into(), connection_id: None }, emit)
                .unwrap();
            c.wait(&s);
            let got = got.lock().unwrap();
            assert!(matches!(got.last().unwrap().item, RunnerItem::Exit { .. }));
            assert!(got.iter().enumerate().all(|(i, p)| p.seq == i as u64 && p.session == s));
            let store = c.store.lock().unwrap();
            let run = store.get_run(&s).unwrap().unwrap();
            assert_eq!(run.status, "succeeded");
            assert_eq!(run.cli_run_id.is_some(), cli_run_id, "plan results carry run_id null");
            assert_eq!(store.run_items(&s).unwrap().len(), got.len());
            assert!(dir.path().join("jobs").join(format!("{s}.yaml")).exists());
            drop(store);
            assert!(c.active_sessions().is_empty());
            assert!(c.cancel(&s).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn cancel_goes_through_snek_tune_cancel() {
        let (c, dir) = core();
        c.set_cli(&fake()).unwrap();
        c.set_workdir(dir.path().to_str().unwrap()).unwrap();
        assert!(c.set_workdir("/nonexistent/dir").is_err());
        // The fake reads its delay and state dir from the environment of both calls.
        *c.extra_env.lock().unwrap() = vec![
            ("FAKE_SNEK_TUNE_STATE".into(), dir.path().display().to_string()),
            ("FAKE_SNEK_TUNE_DELAY".into(), "0.1".into()),
        ];
        let (emit, got) = collect();
        let s = c
            .start(StartInput { mode: Mode::Run, yaml: "name: t\n".into(), job_name: "t".into(), connection_id: None }, emit)
            .unwrap();
        // Wait until the CLI run id is known, then cancel.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while c.store.lock().unwrap().get_run(&s).unwrap().unwrap().cli_run_id.is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        c.cancel(&s).unwrap();
        c.wait(&s);
        let run = c.store.lock().unwrap().get_run(&s).unwrap().unwrap();
        assert_eq!(run.status, "cancelled");
        let got = got.lock().unwrap();
        match &got.last().unwrap().item {
            RunnerItem::Exit { exit } => assert_eq!(exit.code, Some(4), "stopped via the cancel marker"),
            other => panic!("{other:?}"),
        }
    }

    /// Runs the real suite when `SNEK_TUNE_REAL` names its binary, e.g.
    /// `SNEK_TUNE_REAL=../../snek-tune/.venv/bin/snek-tune cargo test real_snek_tune -- --nocapture`.
    /// Skipped (passes) otherwise. Uses `params` so `plan` needs no network.
    #[test]
    fn real_snek_tune_validate_and_plan() {
        let Ok(bin) = std::env::var("SNEK_TUNE_REAL") else {
            eprintln!("SNEK_TUNE_REAL not set; skipping");
            return;
        };
        let (c, dir) = core();
        c.set_cli(&bin).unwrap();
        c.set_workdir(dir.path().to_str().unwrap()).unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(
            dir.path().join("data/train.jsonl"),
            "{\"messages\":[{\"role\":\"user\",\"content\":\"hi\"},{\"role\":\"assistant\",\"content\":\"hello\"}]}\n",
        )
        .unwrap();
        *c.extra_env.lock().unwrap() = vec![("HF_HUB_OFFLINE".into(), "1".into())];
        let yaml = "schema_version: 1\nname: studio-it\n\
            base: {source: hf, id: Qwen/Qwen2.5-Coder-1.5B-Instruct, params: 1540000000}\n\
            method: {kind: lora, rank: 16}\ndata: {train: [{path: data/train.jsonl}]}\n\
            train: {max_steps: 10, seq_len: 512}\ntarget: {kind: local}\n";
        for (mode, ty) in [(Mode::Validate, "validation"), (Mode::Plan, "plan")] {
            let (emit, got) = collect();
            let s = c.start(StartInput { mode, yaml: yaml.into(), job_name: "studio-it".into(), connection_id: None }, emit).unwrap();
            c.wait(&s);
            let got = got.lock().unwrap();
            let event = got.iter().find_map(|p| match &p.item {
                RunnerItem::Event { event } => serde_json::to_value(event).ok().filter(|v| v["type"] == ty),
                _ => None,
            });
            let event = event.unwrap_or_else(|| panic!("no {ty} event in {got:?}"));
            assert!(event["run_id"].is_null());
            if ty == "validation" {
                assert_eq!(event["ok"], true, "{event}");
            } else {
                assert!(event["memory"].is_object(), "{event}");
            }
            match &got.last().unwrap().item {
                RunnerItem::Exit { exit } => assert_eq!(exit.code, Some(0), "{got:?}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn start_with_missing_cli_fails_cleanly() {
        let (c, _d) = core();
        c.set_cli("/nonexistent/snek-tune").unwrap();
        let emit: Emit = Arc::new(|_| {});
        let err = c
            .start(StartInput { mode: Mode::Run, yaml: "x".into(), job_name: "".into(), connection_id: None }, emit)
            .unwrap_err();
        assert!(err.contains("cannot start"));
        let runs = c.store.lock().unwrap().list_runs(5).unwrap();
        assert_eq!(runs[0].status, "failed");
        assert_eq!(runs[0].job_name, "unnamed");
    }
}
