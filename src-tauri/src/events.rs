// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! Parser for the JSON-lines events that `snek-tune ... --json` prints.
//!
//! Contract: `plans/snek-tune.md` "Job contract" and `src/schema/event.schema.json` (copied from
//! `phineup/snek-tune` `schemas/event.schema.json`). Every line is one object with
//! `schema_version: 1`, `run_id` (null for results that belong to no run), `ts` and `type`.
//! Unknown fields are ignored; unknown types are kept as [`EventKind::Other`] and never fail.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The event schema version this build understands.
pub const SCHEMA_VERSION: u64 = 1;

/// Metric names fixed by the contract.
pub mod metric {
    pub const TRAIN_LOSS: &str = "train/loss";
    pub const TRAIN_LR: &str = "train/lr";
    pub const TRAIN_GRAD_NORM: &str = "train/grad_norm";
    pub const TRAIN_TOKENS_PER_SEC: &str = "train/tokens_per_sec";
    pub const EVAL_LOSS: &str = "eval/loss";
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub schema_version: u64,
    /// Null for `validation`, `plan`, `merge` and CLI-error results.
    pub run_id: Option<String>,
    /// UTC ISO 8601 timestamp as sent by the suite (a number is accepted too), kept verbatim.
    pub ts: Value,
    #[serde(flatten)]
    pub kind: EventKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum EventKind {
    #[serde(rename = "run.started")]
    RunStarted { name: Option<String>, target: Option<String>, run_dir: Option<String>, device: Option<String> },
    #[serde(rename = "stage")]
    Stage {
        name: String,
        /// Optimizer steps of the run, when the suite sends it on the train stage.
        #[serde(skip_serializing_if = "Option::is_none")]
        total_steps: Option<u64>,
    },
    #[serde(rename = "log")]
    Log { level: String, message: String },
    #[serde(rename = "metric")]
    Metric { step: u64, name: String, value: f64 },
    #[serde(rename = "checkpoint")]
    Checkpoint { step: u64, path: String },
    #[serde(rename = "eval")]
    Eval { suite: String, metrics: Map<String, Value>, step: Option<u64> },
    #[serde(rename = "artifact")]
    Artifact { kind: String, path: Option<String>, url: Option<String> },
    #[serde(rename = "run.finished")]
    RunFinished { status: RunStatus, error: Option<String> },
    /// Result of `validate` (also sent by `plan`/`run` when the job is invalid).
    #[serde(rename = "validation")]
    Validation { ok: bool, job: Option<String>, errors: Vec<Issue> },
    /// Result of `plan`: memory, time and cost estimate. All fields are kept as sent.
    #[serde(rename = "plan")]
    Plan {
        #[serde(flatten)]
        details: Map<String, Value>,
    },
    /// Result of `status`: one run's state.
    #[serde(rename = "status")]
    Status {
        status: String,
        #[serde(flatten)]
        details: Map<String, Value>,
    },
    /// A type this build does not know; the whole object is kept and otherwise ignored.
    #[serde(rename = "other")]
    Other { event_type: String, data: Map<String, Value> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Succeeded,
    Failed,
    Cancelled,
    /// App-side only, never in an event: the app stopped following and does not know the end.
    #[serde(skip_deserializing)]
    Lost,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Succeeded => "succeeded",
            RunStatus::Failed => "failed",
            RunStatus::Cancelled => "cancelled",
            RunStatus::Lost => "lost",
        }
    }
}

/// One line of CLI output after parsing.
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedLine {
    Event(Event),
    /// Not JSON at all (e.g. a stray print); shown as plain text.
    Text(String),
    /// JSON, but not a valid event (missing fields, wrong types, unsupported version).
    Invalid { line: String, error: String },
}

#[derive(Deserialize)]
struct RunStartedBody {
    name: Option<String>,
    target: Option<Value>,
    run_dir: Option<String>,
    device: Option<String>,
}
#[derive(Deserialize)]
struct StageBody {
    name: String,
    total_steps: Option<u64>,
}
#[derive(Deserialize)]
struct LogBody {
    #[serde(default = "default_level")]
    level: String,
    message: String,
}
fn default_level() -> String {
    "info".into()
}
#[derive(Deserialize)]
struct MetricBody {
    step: u64,
    name: String,
    value: f64,
}
#[derive(Deserialize)]
struct CheckpointBody {
    step: u64,
    path: String,
}
#[derive(Deserialize)]
struct EvalBody {
    suite: String,
    metrics: Map<String, Value>,
    step: Option<u64>,
}
#[derive(Deserialize)]
struct ArtifactBody {
    kind: String,
    path: Option<String>,
    url: Option<String>,
}
#[derive(Deserialize)]
struct FinishedBody {
    status: RunStatus,
    error: Option<String>,
}
#[derive(Deserialize)]
struct ValidationBody {
    ok: bool,
    job: Option<String>,
    #[serde(default)]
    errors: Vec<Issue>,
}
#[derive(Deserialize)]
struct StatusBody {
    status: String,
}

const ENVELOPE: [&str; 4] = ["type", "run_id", "ts", "schema_version"];

fn body<T: for<'de> Deserialize<'de>>(obj: &Map<String, Value>, ty: &str) -> Result<T, String> {
    serde_json::from_value(Value::Object(obj.clone())).map_err(|e| format!("bad `{ty}` event: {e}"))
}

fn without_envelope(obj: &Map<String, Value>) -> Map<String, Value> {
    let mut data = obj.clone();
    for k in ENVELOPE {
        data.remove(k);
    }
    data
}

/// Parses one event from a JSON object value.
pub fn parse_event(value: Value) -> Result<Event, String> {
    let Value::Object(obj) = value else {
        return Err("event is not a JSON object".into());
    };
    let schema_version = match obj.get("schema_version") {
        None => SCHEMA_VERSION,
        Some(v) => v.as_u64().ok_or("schema_version is not an integer")?,
    };
    if schema_version != SCHEMA_VERSION {
        return Err(format!(
            "unsupported schema_version {schema_version} (this build understands {SCHEMA_VERSION})"
        ));
    }
    let ty = obj.get("type").and_then(Value::as_str).ok_or("missing string field `type`")?.to_string();
    let run_id = match obj.get("run_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("`run_id` must be a string or null".into()),
    };
    let ts = match obj.get("ts") {
        Some(v @ (Value::String(_) | Value::Number(_))) => v.clone(),
        Some(_) => return Err("`ts` must be a string or a number".into()),
        None => return Err("missing field `ts`".into()),
    };

    let kind = match ty.as_str() {
        "run.started" => {
            let b: RunStartedBody = body(&obj, &ty)?;
            // The contract sends the target kind as a string; tolerate an object with `kind`.
            let target = b.target.map(|t| match t {
                Value::String(s) => s,
                Value::Object(ref o) => o.get("kind").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| t.to_string()),
                other => other.to_string(),
            });
            EventKind::RunStarted { name: b.name, target, run_dir: b.run_dir, device: b.device }
        }
        "stage" => {
            let b: StageBody = body(&obj, &ty)?;
            EventKind::Stage { name: b.name, total_steps: b.total_steps }
        }
        "log" => {
            let b: LogBody = body(&obj, &ty)?;
            EventKind::Log { level: b.level, message: b.message }
        }
        "metric" => {
            let b: MetricBody = body(&obj, &ty)?;
            if !b.value.is_finite() {
                return Err(format!("metric `{}` has a non-finite value", b.name));
            }
            EventKind::Metric { step: b.step, name: b.name, value: b.value }
        }
        "checkpoint" => {
            let b: CheckpointBody = body(&obj, &ty)?;
            EventKind::Checkpoint { step: b.step, path: b.path }
        }
        "eval" => {
            let b: EvalBody = body(&obj, &ty)?;
            EventKind::Eval { suite: b.suite, metrics: b.metrics, step: b.step }
        }
        "artifact" => {
            let b: ArtifactBody = body(&obj, &ty)?;
            if b.path.is_none() && b.url.is_none() {
                return Err("`artifact` event needs `path` or `url`".into());
            }
            EventKind::Artifact { kind: b.kind, path: b.path, url: b.url }
        }
        "run.finished" => {
            let b: FinishedBody = body(&obj, &ty)?;
            EventKind::RunFinished { status: b.status, error: b.error }
        }
        "validation" => {
            let b: ValidationBody = body(&obj, &ty)?;
            EventKind::Validation { ok: b.ok, job: b.job, errors: b.errors }
        }
        "plan" => EventKind::Plan { details: without_envelope(&obj) },
        "status" => {
            let b: StatusBody = body(&obj, &ty)?;
            let mut details = without_envelope(&obj);
            details.remove("status");
            EventKind::Status { status: b.status, details }
        }
        _ => EventKind::Other { event_type: ty, data: without_envelope(&obj) },
    };
    Ok(Event { schema_version, run_id, ts, kind })
}

/// Parses one stdout line. Blank lines return `None`.
pub fn parse_line(line: &str) -> Option<ParsedLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.starts_with('{') {
        return Some(ParsedLine::Text(trimmed.to_string()));
    }
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => return Some(ParsedLine::Invalid { line: trimmed.to_string(), error: e.to_string() }),
    };
    Some(match parse_event(value) {
        Ok(ev) => ParsedLine::Event(ev),
        Err(error) => ParsedLine::Invalid { line: trimmed.to_string(), error },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn ev(line: &str) -> Event {
        match parse_line(line) {
            Some(ParsedLine::Event(e)) => e,
            other => panic!("expected event, got {other:?}"),
        }
    }

    #[test]
    fn parses_run_events() {
        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"2026-12-28T10:00:00.000Z","type":"run.started","name":"j","target":"local","run_dir":"runs/tune/r1","device":"mps"}"#);
        assert_eq!(
            e.kind,
            EventKind::RunStarted { name: Some("j".into()), target: Some("local".into()), run_dir: Some("runs/tune/r1".into()), device: Some("mps".into()) }
        );
        assert_eq!(e.run_id.as_deref(), Some("r1"));

        let e = ev(r#"{"run_id":"r1","ts":1.5,"type":"stage","name":"train","total_steps":9}"#);
        assert_eq!(e.kind, EventKind::Stage { name: "train".into(), total_steps: Some(9) });
        assert_eq!(e.schema_version, 1, "missing schema_version defaults to 1");

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"log","level":"warning","message":"hi"}"#);
        assert_eq!(e.kind, EventKind::Log { level: "warning".into(), message: "hi".into() });

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"metric","step":10,"name":"train/loss","value":2.5}"#);
        assert_eq!(e.kind, EventKind::Metric { step: 10, name: metric::TRAIN_LOSS.into(), value: 2.5 });

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"checkpoint","step":100,"path":"runs/x/checkpoints/step-100"}"#);
        assert_eq!(e.kind, EventKind::Checkpoint { step: 100, path: "runs/x/checkpoints/step-100".into() });

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"eval","suite":"eval-loss","metrics":{"loss":0.5},"step":7}"#);
        match e.kind {
            EventKind::Eval { suite, metrics, step } => {
                assert_eq!(suite, "eval-loss");
                assert_eq!(metrics["loss"], 0.5);
                assert_eq!(step, Some(7));
            }
            k => panic!("{k:?}"),
        }

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"artifact","kind":"adapter","path":"runs/x/adapter","url":null}"#);
        assert_eq!(e.kind, EventKind::Artifact { kind: "adapter".into(), path: Some("runs/x/adapter".into()), url: None });

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"run.finished","status":"failed","error":"OOM"}"#);
        assert_eq!(e.kind, EventKind::RunFinished { status: RunStatus::Failed, error: Some("OOM".into()) });
    }

    #[test]
    fn parses_command_results() {
        let e = ev(r#"{"schema_version":1,"run_id":null,"ts":"t","type":"validation","ok":false,"job":"j.yaml","errors":[{"path":"data.train.0.path","message":"file not found"}]}"#);
        assert_eq!(e.run_id, None);
        assert_eq!(
            e.kind,
            EventKind::Validation {
                ok: false,
                job: Some("j.yaml".into()),
                errors: vec![Issue { path: "data.train.0.path".into(), message: "file not found".into() }]
            }
        );

        let e = ev(r#"{"schema_version":1,"run_id":null,"ts":"t","type":"plan","target":"local","device":"mps","memory":{"total":10},"fits":true,"seconds":60.6,"cost_usd":null}"#);
        match e.kind {
            EventKind::Plan { details } => {
                assert_eq!(details["fits"], true);
                assert_eq!(details["memory"]["total"], 10);
                assert!(!details.contains_key("run_id"));
            }
            k => panic!("{k:?}"),
        }

        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"status","name":"j","status":"running","step":3,"total_steps":10}"#);
        match e.kind {
            EventKind::Status { status, details } => {
                assert_eq!(status, "running");
                assert_eq!(details["total_steps"], 10);
            }
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn ignores_unknown_fields_and_keeps_unknown_types() {
        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"stage","name":"x","new_field":[1,2]}"#);
        assert_eq!(e.kind, EventKind::Stage { name: "x".into(), total_steps: None });
        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"merge.progress","pct":3}"#);
        match e.kind {
            EventKind::Other { event_type, data } => {
                assert_eq!(event_type, "merge.progress");
                assert_eq!(data["pct"], 3);
                assert!(!data.contains_key("run_id"));
            }
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn rejects_bad_lines() {
        assert_eq!(parse_line("   "), None);
        assert_eq!(parse_line("Downloading model..."), Some(ParsedLine::Text("Downloading model...".into())));
        for bad in [
            r#"{"run_id":"r1","ts":"t","type":"metric","step":1,"name":"train/loss"}"#,
            r#"{"run_id":"r1","type":"stage","name":"x"}"#,
            r#"{"run_id":7,"ts":"t","type":"stage","name":"x"}"#,
            r#"{"schema_version":2,"run_id":"r1","ts":"t","type":"stage","name":"x"}"#,
            r#"{"run_id":"r1","ts":"t","type":"run.finished","status":"exploded"}"#,
            r#"{"run_id":"r1","ts":"t","type":"artifact","kind":"adapter"}"#,
            r#"{"run_id":"r1","ts":"t","type":"metric","step":-1,"name":"train/loss","value":1}"#,
            r#"{"run_id":null,"ts":"t","type":"validation","errors":[]}"#,
            r#"{"run_id": "r1", "ts": "t", "type": "#,
        ] {
            assert!(matches!(parse_line(bad), Some(ParsedLine::Invalid { .. })), "{bad}");
        }
    }

    #[test]
    fn serializes_flat_for_the_ui() {
        let e = ev(r#"{"schema_version":1,"run_id":"r1","ts":"t","type":"metric","step":3,"name":"train/loss","value":1.0}"#);
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "metric");
        assert_eq!(v["run_id"], "r1");
        assert_eq!(v["step"], 3);
        assert_eq!(v["schema_version"], 1);
        let e = ev(r#"{"schema_version":1,"run_id":null,"ts":"t","type":"plan","fits":false}"#);
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "plan");
        assert_eq!(v["fits"], false);
        assert!(v["run_id"].is_null());
    }

    #[test]
    fn all_fixture_lines_are_valid_events() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/events");
        let mut files = 0;
        for entry in std::fs::read_dir(&dir).expect("fixtures/events exists") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            files += 1;
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let text = std::fs::read_to_string(&path).unwrap();
            let mut finished = 0;
            for (i, line) in text.lines().enumerate() {
                match parse_line(line) {
                    None => {}
                    Some(ParsedLine::Event(e)) => {
                        assert_eq!(e.schema_version, 1);
                        if let EventKind::Metric { name, .. } = &e.kind {
                            assert!(
                                [metric::TRAIN_LOSS, metric::TRAIN_LR, metric::TRAIN_GRAD_NORM, metric::TRAIN_TOKENS_PER_SEC, metric::EVAL_LOSS]
                                    .contains(&name.as_str()),
                                "{name:?} is not a contract metric name"
                            );
                        }
                        if matches!(e.kind, EventKind::RunFinished { .. }) {
                            finished += 1;
                        }
                        assert!(!matches!(e.kind, EventKind::Other { .. }), "{name}:{} uses an unknown type", i + 1);
                    }
                    Some(other) => panic!("{name}:{}: {other:?}", i + 1),
                }
            }
            if name.starts_with("run-") {
                assert_eq!(finished, 1, "{name} must have one run.finished");
            }
        }
        assert!(files >= 4);
    }
}
