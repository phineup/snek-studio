// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! App core without Tauri types, so it can be unit tested: settings, connections and health
//! checks. Launching and following `snek-tune` is in [`crate::sessions`].

use crate::runner::RunnerItem;
use crate::secrets::{account, SecretStore};
use crate::sessions::Active;
use crate::store::{now_ms, ConnectionRecord, RunRecord, Store};
use crate::target::{self, Health, Kind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const SETTING_CLI: &str = "snek_tune_path";
/// Working directory for `snek-tune`; relative job paths (data, output, runs) resolve against it.
pub const SETTING_WORKDIR: &str = "workdir";
/// Whether a Hugging Face token is in the keychain (the token itself is never in SQLite). Kept so
/// that showing the settings does not open the keychain.
pub const SETTING_HF_TOKEN: &str = "hf_token_set";
const HF_ACCOUNT: &str = "huggingface:token";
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
    pub(crate) runs: Mutex<HashMap<String, Arc<Active>>>,
    /// Runs that were active when the app last closed, until they are reattached.
    pub(crate) pending: Mutex<Vec<RunRecord>>,
    pub(crate) shutting_down: AtomicBool,
    pub(crate) counter: AtomicU64,
}

pub(crate) fn new_id(prefix: &str, counter: &AtomicU64) -> String {
    format!("{prefix}-{}-{}", now_ms(), counter.fetch_add(1, Ordering::SeqCst))
}

impl Core {
    pub fn new(store: Store, secrets: Box<dyn SecretStore>, data_dir: PathBuf) -> Self {
        let pending = store.mark_stale_runs().unwrap_or_default();
        Core {
            store: Mutex::new(store),
            secrets,
            data_dir,
            extra_env: Mutex::new(Vec::new()),
            runs: Mutex::new(HashMap::new()),
            pending: Mutex::new(pending),
            shutting_down: AtomicBool::new(false),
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

    /// Stores the Hugging Face token in the keychain; an empty value deletes it.
    pub fn set_hf_token(&self, token: &str) -> Result<(), String> {
        let token = token.trim();
        if token.is_empty() {
            self.secrets.delete(HF_ACCOUNT)?;
        } else {
            self.secrets.set(HF_ACCOUNT, token)?;
        }
        self.store.lock().unwrap().set_setting(SETTING_HF_TOKEN, if token.is_empty() { "" } else { "1" })
    }

    pub fn hf_token_set(&self) -> bool {
        self.store.lock().unwrap().get_setting(SETTING_HF_TOKEN).ok().flatten().is_some_and(|v| v == "1")
    }

    /// `HF_TOKEN` for snek-tune (gated bases, pushes), when one is stored.
    pub(crate) fn hf_env(&self) -> Result<Option<(String, String)>, String> {
        if !self.hf_token_set() {
            return Ok(None);
        }
        Ok(self.secrets.get(HF_ACCOUNT)?.map(|t| ("HF_TOKEN".into(), t)))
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

    pub(crate) fn connection(&self, id: Option<&str>) -> Result<Option<ConnectionRecord>, String> {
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

    #[test]
    fn hf_token_is_kept_in_the_keychain() {
        let (c, _d) = core();
        assert_eq!(c.hf_env().unwrap(), None);
        c.set_hf_token(" hf_x ").unwrap();
        assert!(c.hf_token_set());
        assert_eq!(c.hf_env().unwrap(), Some(("HF_TOKEN".into(), "hf_x".into())));
        assert_eq!(c.store.lock().unwrap().get_setting(SETTING_HF_TOKEN).unwrap().as_deref(), Some("1"));
        c.set_hf_token("").unwrap();
        assert!(!c.hf_token_set());
        assert_eq!(c.secrets.get(HF_ACCOUNT).unwrap(), None);
    }

    #[test]
    fn workdir_must_exist() {
        let (c, dir) = core();
        assert_eq!(c.workdir(), dir.path());
        assert!(c.set_workdir("/nonexistent/dir").is_err());
        c.set_workdir("/").unwrap();
        assert_eq!(c.workdir(), PathBuf::from("/"));
    }
}
