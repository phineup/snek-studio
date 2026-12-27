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
    /// The session this one was started from (a merge or push of a run).
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Last metric values, best eval loss, step, device... (see `core::Summary`).
    #[serde(default)]
    pub summary: Value,
}

/// An adapter, model, merged model, model card or checkpoint reported by an `artifact` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub id: i64,
    pub session: String,
    pub cli_run_id: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub url: Option<String>,
    pub created_at: i64,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

type R<T> = Result<T, String>;

const RUN_COLS: &str = "id, mode, job_name, connection_id, job_yaml, cli_run_id, status, error, \
                        started_at, finished_at, parent_id, summary";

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
             PRAGMA synchronous=NORMAL;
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
               PRIMARY KEY (run_id, seq));
             CREATE TABLE IF NOT EXISTS artifacts (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               session TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
               cli_run_id TEXT, kind TEXT NOT NULL,
               path TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               UNIQUE (session, kind, path, url));",
        )
        .map_err(e)?;
        // Columns added after the first release of the schema.
        let cols: Vec<String> = db
            .prepare("PRAGMA table_info(runs)")
            .map_err(e)?
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?;
        for (col, ty) in [("parent_id", "TEXT"), ("summary", "TEXT")] {
            if !cols.iter().any(|c| c == col) {
                db.execute_batch(&format!("ALTER TABLE runs ADD COLUMN {col} {ty}")).map_err(e)?;
            }
        }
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
                                   error, started_at, finished_at, parent_id, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
                    r.finished_at,
                    r.parent_id,
                    if r.summary.is_null() { None } else { Some(r.summary.to_string()) }
                ],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn set_summary(&self, id: &str, summary: &Value) -> R<()> {
        self.db
            .execute("UPDATE runs SET summary = ?2 WHERE id = ?1", params![id, summary.to_string()])
            .map(|_| ())
            .map_err(e)
    }

    /// Marks a finished run as running again (it is being reattached).
    pub fn reopen_run(&self, id: &str) -> R<()> {
        self.db
            .execute("UPDATE runs SET status = 'running', error = NULL, finished_at = NULL WHERE id = ?1", [id])
            .map(|_| ())
            .map_err(e)
    }

    pub fn delete_run(&self, id: &str) -> R<bool> {
        self.db.execute("DELETE FROM runs WHERE id = ?1", [id]).map(|n| n > 0).map_err(e)
    }

    /// Drops the stored output of a session (before a reattach replays it from the start).
    pub fn clear_items(&self, id: &str) -> R<()> {
        self.db.execute("DELETE FROM run_items WHERE run_id = ?1", [id]).map(|_| ()).map_err(e)
    }

    pub fn find_by_cli_run_id(&self, cli_run_id: &str) -> R<Option<RunRecord>> {
        self.db
            .query_row(
                &format!("SELECT {RUN_COLS} FROM runs WHERE cli_run_id = ?1 AND mode IN ('run', 'attach')
                          ORDER BY started_at DESC LIMIT 1"),
                [cli_run_id],
                Self::row_to_run,
            )
            .optional()
            .map_err(e)
    }

    pub fn add_artifact(&self, a: &ArtifactRecord) -> R<()> {
        self.db
            .execute(
                "INSERT OR IGNORE INTO artifacts (session, cli_run_id, kind, path, url, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    a.session,
                    a.cli_run_id,
                    a.kind,
                    a.path.clone().unwrap_or_default(),
                    a.url.clone().unwrap_or_default(),
                    a.created_at
                ],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn list_artifacts(&self) -> R<Vec<ArtifactRecord>> {
        let mut st = self
            .db
            .prepare(
                "SELECT id, session, cli_run_id, kind, path, url, created_at FROM artifacts
                 ORDER BY created_at DESC, id DESC",
            )
            .map_err(e)?;
        let opt = |s: String| if s.is_empty() { None } else { Some(s) };
        let rows = st
            .query_map([], |r| {
                Ok(ArtifactRecord {
                    id: r.get(0)?,
                    session: r.get(1)?,
                    cli_run_id: r.get(2)?,
                    kind: r.get(3)?,
                    path: opt(r.get(4)?),
                    url: opt(r.get(5)?),
                    created_at: r.get(6)?,
                })
            })
            .map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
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

    /// Forgets the CLI run id of a run that snek-tune never registered.
    pub fn clear_cli_run_id(&self, id: &str) -> R<()> {
        self.db.execute("UPDATE runs SET cli_run_id = NULL WHERE id = ?1", [id]).map(|_| ()).map_err(e)
    }

    pub fn finish_run(&self, id: &str, status: &str, error: Option<&str>, at: i64) -> R<()> {
        self.db
            .execute(
                "UPDATE runs SET status = ?2, error = ?3, finished_at = ?4 WHERE id = ?1",
                params![id, status, error, at],
            )
            .map(|_| ())
            .map_err(e)
    }

    /// On start: commands left "running" by a closed app are marked as lost, except training
    /// runs registered with snek-tune (they run on without the app). Returns those, to reattach.
    pub fn mark_stale_runs(&self) -> R<Vec<RunRecord>> {
        self.db
            .execute(
                "UPDATE runs SET status = 'lost', error = 'app closed while the command was active',
                 finished_at = ?1
                 WHERE status = 'running' AND NOT (mode IN ('run', 'attach') AND cli_run_id IS NOT NULL)",
                [now_ms()],
            )
            .map_err(e)?;
        let mut st = self
            .db
            .prepare(&format!("SELECT {RUN_COLS} FROM runs WHERE status = 'running' ORDER BY started_at"))
            .map_err(e)?;
        let rows = st.query_map([], Self::row_to_run).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    fn row_to_run(r: &rusqlite::Row) -> rusqlite::Result<RunRecord> {
        let summary: Option<String> = r.get(11)?;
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
            parent_id: r.get(10)?,
            summary: summary.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null),
        })
    }

    pub fn list_runs(&self, limit: u32) -> R<Vec<RunRecord>> {
        let mut st = self
            .db
            .prepare(&format!("SELECT {RUN_COLS} FROM runs ORDER BY started_at DESC LIMIT ?1"))
            .map_err(e)?;
        let rows = st.query_map([limit], Self::row_to_run).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    pub fn get_run(&self, id: &str) -> R<Option<RunRecord>> {
        self.db
            .query_row(&format!("SELECT {RUN_COLS} FROM runs WHERE id = ?1"), [id], Self::row_to_run)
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
            parent_id: None,
            summary: Value::Null,
        };
        s.insert_run(&r).unwrap();
        s.insert_run(&RunRecord { id: "s2".into(), mode: "plan".into(), ..r.clone() }).unwrap();
        s.add_item("s1", 0, &json!({"kind": "text", "line": "a"})).unwrap();
        s.add_item("s1", 1, &json!({"kind": "text", "line": "b"})).unwrap();
        s.set_cli_run_id("s1", "cli-1").unwrap();
        s.set_cli_run_id("s1", "cli-2").unwrap();
        assert_eq!(s.run_items("s1").unwrap().len(), 2);
        assert_eq!(s.get_run("s1").unwrap().unwrap().cli_run_id.as_deref(), Some("cli-1"));
        assert_eq!(s.find_by_cli_run_id("cli-1").unwrap().unwrap().id, "s1");

        // A registered training run survives an app restart; a plan call does not.
        let keep = s.mark_stale_runs().unwrap();
        assert_eq!(keep.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["s1"]);
        assert_eq!(s.get_run("s2").unwrap().unwrap().status, "lost");

        s.set_summary("s1", &json!({"step": 3})).unwrap();
        s.finish_run("s1", "succeeded", None, 7).unwrap();
        let got = s.list_runs(10).unwrap();
        let s1 = got.iter().find(|r| r.id == "s1").unwrap();
        assert_eq!(s1.status, "succeeded");
        assert_eq!(s1.summary["step"], 3);
        assert_eq!(s1.finished_at, Some(7));

        let art = ArtifactRecord {
            id: 0,
            session: "s1".into(),
            cli_run_id: Some("cli-1".into()),
            kind: "adapter".into(),
            path: Some("/runs/a".into()),
            url: None,
            created_at: 1,
        };
        s.add_artifact(&art).unwrap();
        s.add_artifact(&art).unwrap();
        let arts = s.list_artifacts().unwrap();
        assert_eq!(arts.len(), 1, "duplicates from a replay are ignored");
        assert_eq!(arts[0].url, None);

        s.reopen_run("s1").unwrap();
        assert_eq!(s.get_run("s1").unwrap().unwrap().status, "running");
        s.clear_items("s1").unwrap();
        assert!(s.run_items("s1").unwrap().is_empty());
        assert!(s.delete_run("s1").unwrap());
        assert!(s.list_artifacts().unwrap().is_empty());
    }
}
