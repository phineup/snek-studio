// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! SQLite store: settings, connection metadata (never secrets), runs and their output items.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub struct Store {
    db: Connection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionRecord {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// Non-secret settings (host, port, user, workspace...).
    pub config: Value,
    /// Names of the secrets stored in the OS keychain for this connection (names only).
    pub secret_keys: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub mode: String,
    pub job_name: String,
    pub connection_id: Option<String>,
    pub job_yaml: String,
    pub cli_run_id: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

type R<T> = Result<T, String>;

fn e(err: rusqlite::Error) -> String {
    format!("database error: {err}")
}

impl Store {
    pub fn open(path: &Path) -> R<Self> {
        Self::init(Connection::open(path).map_err(e)?)
    }

    pub fn open_in_memory() -> R<Self> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(db: Connection) -> R<Self> {
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS connections (
               id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL,
               config TEXT NOT NULL, secret_keys TEXT NOT NULL,
               created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS runs (
               id TEXT PRIMARY KEY, mode TEXT NOT NULL, job_name TEXT NOT NULL,
               connection_id TEXT, job_yaml TEXT NOT NULL, cli_run_id TEXT,
               status TEXT NOT NULL, error TEXT,
               started_at INTEGER NOT NULL, finished_at INTEGER);
             CREATE TABLE IF NOT EXISTS run_items (
               run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
               seq INTEGER NOT NULL, item TEXT NOT NULL,
               PRIMARY KEY (run_id, seq));",
        )
        .map_err(e)?;
        Ok(Self { db })
    }

    pub fn get_setting(&self, key: &str) -> R<Option<String>> {
        self.db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .map_err(e)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> R<()> {
        self.db
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn upsert_connection(&self, c: &ConnectionRecord) -> R<()> {
        self.db
            .execute(
                "INSERT INTO connections (id, kind, name, config, secret_keys, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, name = excluded.name,
                   config = excluded.config, secret_keys = excluded.secret_keys,
                   updated_at = excluded.updated_at",
                params![
                    c.id,
                    c.kind,
                    c.name,
                    c.config.to_string(),
                    serde_json::to_string(&c.secret_keys).unwrap(),
                    c.created_at,
                    c.updated_at
                ],
            )
            .map(|_| ())
            .map_err(e)
    }

    fn row_to_connection(r: &rusqlite::Row) -> rusqlite::Result<ConnectionRecord> {
        let config: String = r.get(3)?;
        let keys: String = r.get(4)?;
        Ok(ConnectionRecord {
            id: r.get(0)?,
            kind: r.get(1)?,
            name: r.get(2)?,
            config: serde_json::from_str(&config).unwrap_or(Value::Null),
            secret_keys: serde_json::from_str(&keys).unwrap_or_default(),
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        })
    }

    pub fn list_connections(&self) -> R<Vec<ConnectionRecord>> {
        let mut st = self
            .db
            .prepare(
                "SELECT id, kind, name, config, secret_keys, created_at, updated_at
                 FROM connections ORDER BY created_at",
            )
            .map_err(e)?;
        let rows = st.query_map([], Self::row_to_connection).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn get_connection(&self, id: &str) -> R<Option<ConnectionRecord>> {
        self.db
            .query_row(
                "SELECT id, kind, name, config, secret_keys, created_at, updated_at
                 FROM connections WHERE id = ?1",
                [id],
                Self::row_to_connection,
            )
            .optional()
            .map_err(e)
    }

    pub fn delete_connection(&self, id: &str) -> R<bool> {
        self.db.execute("DELETE FROM connections WHERE id = ?1", [id]).map(|n| n > 0).map_err(e)
    }

    pub fn insert_run(&self, r: &RunRecord) -> R<()> {
        self.db
            .execute(
                "INSERT INTO runs (id, mode, job_name, connection_id, job_yaml, cli_run_id, status,
                                   error, started_at, finished_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    r.id,
                    r.mode,
                    r.job_name,
                    r.connection_id,
                    r.job_yaml,
                    r.cli_run_id,
                    r.status,
                    r.error,
                    r.started_at,
                    r.finished_at
                ],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn set_cli_run_id(&self, id: &str, cli_run_id: &str) -> R<()> {
        self.db
            .execute(
                "UPDATE runs SET cli_run_id = ?2 WHERE id = ?1 AND cli_run_id IS NULL",
                params![id, cli_run_id],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn finish_run(&self, id: &str, status: &str, error: Option<&str>) -> R<()> {
        self.db
            .execute(
                "UPDATE runs SET status = ?2, error = ?3, finished_at = ?4 WHERE id = ?1",
                params![id, status, error, now_ms()],
            )
            .map(|_| ())
            .map_err(e)
    }

    /// Runs left "running" by a crash or a closed app are marked as lost on start.
    pub fn mark_stale_runs(&self) -> R<usize> {
        self.db
            .execute(
                "UPDATE runs SET status = 'lost', error = 'app closed while the run was active',
                 finished_at = ?1 WHERE status = 'running'",
                [now_ms()],
            )
            .map_err(e)
    }

    fn row_to_run(r: &rusqlite::Row) -> rusqlite::Result<RunRecord> {
        Ok(RunRecord {
            id: r.get(0)?,
            mode: r.get(1)?,
            job_name: r.get(2)?,
            connection_id: r.get(3)?,
            job_yaml: r.get(4)?,
            cli_run_id: r.get(5)?,
            status: r.get(6)?,
            error: r.get(7)?,
            started_at: r.get(8)?,
            finished_at: r.get(9)?,
        })
    }

    pub fn list_runs(&self, limit: u32) -> R<Vec<RunRecord>> {
        let mut st = self
            .db
            .prepare(
                "SELECT id, mode, job_name, connection_id, job_yaml, cli_run_id, status, error,
                        started_at, finished_at
                 FROM runs ORDER BY started_at DESC LIMIT ?1",
            )
            .map_err(e)?;
        let rows = st.query_map([limit], Self::row_to_run).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn get_run(&self, id: &str) -> R<Option<RunRecord>> {
        self.db
            .query_row(
                "SELECT id, mode, job_name, connection_id, job_yaml, cli_run_id, status, error,
                        started_at, finished_at FROM runs WHERE id = ?1",
                [id],
                Self::row_to_run,
            )
            .optional()
            .map_err(e)
    }

    pub fn add_item(&self, run_id: &str, seq: u64, item: &Value) -> R<()> {
        self.db
            .execute(
                "INSERT INTO run_items (run_id, seq, item) VALUES (?1, ?2, ?3)",
                params![run_id, seq as i64, item.to_string()],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn run_items(&self, run_id: &str) -> R<Vec<Value>> {
        let mut st = self
            .db
            .prepare("SELECT item FROM run_items WHERE run_id = ?1 ORDER BY seq")
            .map_err(e)?;
        let rows = st
            .query_map([run_id], |r| r.get::<_, String>(0))
            .map_err(e)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(e)?;
        Ok(rows.iter().filter_map(|s| serde_json::from_str(s).ok()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn(id: &str) -> ConnectionRecord {
        ConnectionRecord {
            id: id.into(),
            kind: "ssh".into(),
            name: "box".into(),
            config: json!({"host": "gpu.example", "port": 22}),
            secret_keys: vec!["passphrase".into()],
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn settings_roundtrip() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.get_setting("cli").unwrap(), None);
        s.set_setting("cli", "a").unwrap();
        s.set_setting("cli", "b").unwrap();
        assert_eq!(s.get_setting("cli").unwrap().as_deref(), Some("b"));
    }

    #[test]
    fn connections_crud() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_connection(&conn("c1")).unwrap();
        let mut c = conn("c1");
        c.name = "renamed".into();
        c.updated_at = 2;
        s.upsert_connection(&c).unwrap();
        let all = s.list_connections().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "renamed");
        assert_eq!(all[0].config["host"], "gpu.example");
        assert_eq!(s.get_connection("c1").unwrap().unwrap().secret_keys, vec!["passphrase"]);
        assert!(s.delete_connection("c1").unwrap());
        assert!(s.get_connection("c1").unwrap().is_none());
    }

    #[test]
    fn runs_and_items() {
        let s = Store::open_in_memory().unwrap();
        let r = RunRecord {
            id: "s1".into(),
            mode: "run".into(),
            job_name: "j".into(),
            connection_id: None,
            job_yaml: "name: j".into(),
            cli_run_id: None,
            status: "running".into(),
            error: None,
            started_at: now_ms(),
            finished_at: None,
        };
        s.insert_run(&r).unwrap();
        s.add_item("s1", 0, &json!({"kind": "text", "line": "a"})).unwrap();
        s.add_item("s1", 1, &json!({"kind": "text", "line": "b"})).unwrap();
        s.set_cli_run_id("s1", "cli-1").unwrap();
        s.set_cli_run_id("s1", "cli-2").unwrap();
        assert_eq!(s.run_items("s1").unwrap().len(), 2);
        assert_eq!(s.get_run("s1").unwrap().unwrap().cli_run_id.as_deref(), Some("cli-1"));
        assert_eq!(s.mark_stale_runs().unwrap(), 1);
        s.finish_run("s1", "succeeded", None).unwrap();
        let got = s.list_runs(10).unwrap();
        assert_eq!(got[0].status, "succeeded");
        assert!(got[0].finished_at.is_some());
    }
}
