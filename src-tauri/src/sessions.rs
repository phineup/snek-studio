// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! Sessions: every `snek-tune` call the app starts or follows, with its stored output.
//!
//! A training run is detached from the app: its output goes to files under `<data>/runs/` and it
//! lives in the snek-tune run registry. When the app starts again, runs still marked running are
//! reattached with `snek-tune status` and `snek-tune logs --follow`. Other commands (validate,
//! plan, merge, push) are plain child processes and stop with the app.

use crate::core::{new_id, Core, Emit, RunnerPayload, CANCEL_GRACE};
use crate::events::{metric, Event, EventKind, RunStatus};
use crate::runner::{self, exit_code, CommandSpec, ExitInfo, RunHandle, RunnerItem, Sink};
use crate::store::{now_ms, ArtifactRecord, RunRecord};
use crate::target::{self, Kind, Mode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Limit for the short registry commands (`status`, `cancel`).
const QUERY_LIMIT: Duration = Duration::from_secs(60);
/// How often metric updates are written to the run's summary.
const SUMMARY_INTERVAL: Duration = Duration::from_secs(1);

/// What the history shows about a session without replaying its output, plus what is needed to
/// find the run again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub workdir: PathBuf,
    /// The snek-tune run registry (`$SNEK_TUNE_RUNS`) of this run.
    pub runs_dir: PathBuf,
    pub pid: Option<u32>,
    /// snek-tune created the run directory.
    pub registered: bool,
    pub target: Option<String>,
    pub device: Option<String>,
    pub run_dir: Option<String>,
    pub stage: Option<String>,
    pub step: Option<u64>,
    pub total_steps: Option<u64>,
    pub train_loss: Option<f64>,
    pub eval_loss: Option<f64>,
    pub best_eval_loss: Option<f64>,
    pub exit_code: Option<i32>,
    pub not_implemented: bool,
}

impl Summary {
    pub fn of(rec: &RunRecord) -> Summary {
        serde_json::from_value(rec.summary.clone()).unwrap_or_default()
    }

    /// Takes over what an item says. Returns true when it should be saved right away.
    fn apply(&mut self, item: &RunnerItem) -> bool {
        match item {
            RunnerItem::Event { event } => {
                if event.run_id.is_some() {
                    self.registered = true;
                }
                match &event.kind {
                    EventKind::RunStarted { target, run_dir, device, .. } => {
                        self.target = target.clone();
                        self.run_dir = run_dir.clone();
                        self.device = device.clone();
                    }
                    EventKind::Stage { name, total_steps } => {
                        self.stage = Some(name.clone());
                        self.total_steps = total_steps.or(self.total_steps);
                    }
                    EventKind::Status { details, .. } => {
                        let n = |k: &str| details.get(k).and_then(Value::as_u64);
                        self.total_steps = n("total_steps").or(self.total_steps);
                    }
                    EventKind::Metric { step, name, value } => {
                        self.step = Some(*step);
                        if name == metric::TRAIN_LOSS {
                            self.train_loss = Some(*value);
                        } else if name == metric::EVAL_LOSS {
                            self.eval_loss = Some(*value);
                            self.best_eval_loss = Some(self.best_eval_loss.map_or(*value, |b| b.min(*value)));
                        }
                        return false;
                    }
                    EventKind::Log { .. } => return false,
                    _ => {}
                }
                true
            }
            RunnerItem::Exit { exit } => {
                self.exit_code = exit.code;
                self.not_implemented = exit.not_implemented;
                self.pid = None;
                true
            }
            _ => false,
        }
    }
}

pub struct Active {
    pub handle: Arc<RunHandle>,
    /// The process only follows a run (`logs --follow`); stopping it does not stop the run.
    pub follower: bool,
    /// The process survives the app.
    pub detached: bool,
}

struct State {
    seq: u64,
    summary: Summary,
    saved: Instant,
    /// `status` calls made to learn `total_steps`.
    status_tries: u32,
    finished_at: Option<i64>,
    done: bool,
}

struct Session {
    core: Arc<Core>,
    rec: RunRecord,
    emit: Emit,
    state: Mutex<State>,
}

impl Session {
    fn new(core: &Arc<Core>, rec: RunRecord, emit: Emit) -> Arc<Session> {
        let state = State {
            seq: 0,
            summary: Summary::of(&rec),
            saved: Instant::now(),
            status_tries: 0,
            finished_at: None,
            done: false,
        };
        Arc::new(Session { core: Arc::clone(core), rec, emit, state: Mutex::new(state) })
    }

    fn sink(self: &Arc<Self>) -> Sink {
        let s = Arc::clone(self);
        Arc::new(move |item| s.handle(item))
    }

    fn is_run(&self) -> bool {
        is_run(&self.rec)
    }

    fn absolute(&self, summary: &Summary, path: &str) -> String {
        summary.workdir.join(path).display().to_string()
    }

    /// Stores one item, updates the run record and forwards the item to the UI, in order.
    fn handle(self: &Arc<Self>, item: RunnerItem) {
        let mut st = self.state.lock().unwrap();
        // After a shutdown started, exits are caused by the app; the next start reattaches.
        if st.done || self.core.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let seq = st.seq;
        st.seq += 1;
        let id = &self.rec.id;
        let save_now = st.summary.apply(&item);
        {
            let store = self.core.store.lock().unwrap();
            if let Ok(v) = serde_json::to_value(&item) {
                let _ = store.add_item(id, seq, &v);
            }
            if save_now || st.saved.elapsed() >= SUMMARY_INTERVAL {
                st.saved = Instant::now();
                if let Ok(v) = serde_json::to_value(&st.summary) {
                    let _ = store.set_summary(id, &v);
                }
            }
            match &item {
                RunnerItem::Event { event } => {
                    if let (Some(run_id), true) = (&event.run_id, self.is_run()) {
                        let _ = store.set_cli_run_id(id, run_id);
                    }
                    if let EventKind::Artifact { kind, path, url } = &event.kind {
                        let _ = store.add_artifact(&ArtifactRecord {
                            id: 0,
                            session: id.clone(),
                            cli_run_id: event.run_id.clone().or_else(|| self.rec.cli_run_id.clone()),
                            kind: kind.clone(),
                            path: path.as_ref().map(|p| self.absolute(&st.summary, p)),
                            url: url.clone(),
                            created_at: now_ms(),
                        });
                    }
                }
                RunnerItem::Exit { exit } => {
                    let at = st.finished_at.unwrap_or_else(now_ms);
                    let _ = store.finish_run(id, exit.status.as_str(), exit.error.as_deref(), at);
                    if self.is_run() && !st.summary.registered {
                        let _ = store.clear_cli_run_id(id);
                    }
                }
                _ => {}
            }
        }
        let mut ask_total = false;
        match &item {
            RunnerItem::Exit { .. } => {
                st.done = true;
                self.core.runs.lock().unwrap().remove(id);
            }
            RunnerItem::Event { event: Event { kind: EventKind::Metric { .. }, .. } }
                if st.summary.total_steps.is_none() && st.status_tries < 3 && self.is_run() =>
            {
                st.status_tries += 1;
                ask_total = st.status_tries == 1;
            }
            _ => {}
        }
        (self.emit)(RunnerPayload { session: id.clone(), seq, item });
        let summary = ask_total.then(|| st.summary.clone());
        drop(st);

        // The registry knows the step count; ask it once training has begun.
        if let (Some(summary), Some(run_id)) = (summary, self.rec.cli_run_id.clone()) {
            let s = Arc::clone(self);
            std::thread::spawn(move || {
                if let Ok(event) = s.core.query_status(&run_id, &summary) {
                    s.handle(RunnerItem::Event { event });
                }
            });
        }
    }
}

pub fn is_run(rec: &RunRecord) -> bool {
    matches!(rec.mode.as_str(), "run" | "attach")
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartInput {
    pub mode: Mode,
    pub yaml: String,
    pub job_name: String,
    pub connection_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MergeInput {
    /// The session that produced the adapter.
    pub session: String,
    pub adapter: String,
    /// Default: `merged/` in the run directory.
    pub out: Option<String>,
    /// Default: the base named in the adapter's config.
    pub base: Option<String>,
}

/// One run of the snek-tune registry, as `snek-tune status` reports it.
#[derive(Debug, Clone, Serialize)]
pub struct RegistryRun {
    pub status: Event,
    /// The app session that already has this run.
    pub session: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtifactInfo {
    #[serde(flatten)]
    pub record: ArtifactRecord,
    pub job_name: String,
    /// The session of the training run this artifact comes from (itself, or a merge's parent).
    pub run_session: String,
    pub exists: bool,
    pub size: Option<u64>,
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    y.div_euclid(400) * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Milliseconds since the epoch of a contract timestamp (`2026-12-28T10:00:00.000Z`).
fn parse_ts(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let secs = days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?;
    Some(secs * 1000 + n(20, 23).unwrap_or(0))
}

/// A run id in the suite's format, `<name>-<YYYYMMDD-HHMMSS>-<4 hex>`. The app picks it before
/// the launch so that a run can be found again even if the app closes right away.
fn new_run_id(name: &str, now: i64, salt: u64) -> String {
    let mut clean: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).take(150).collect();
    if !clean.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        clean.insert_str(0, "run");
    }
    let secs = now / 1000;
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    let hex = ((now as u64 % 1000) * 61 + salt) & 0xffff;
    format!("{clean}-{y:04}{m:02}{d:02}-{:02}{:02}{:02}-{hex:04x}", t / 3600, t / 60 % 60, t % 60)
}

fn size_of(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).map(|d| d.flatten().map(|e| size_of(&e.path())).sum()).unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

impl Core {
    /// The registry directory snek-tune uses in a working directory.
    fn runs_dir(&self, workdir: &Path) -> PathBuf {
        let extra = self.extra_env.lock().unwrap().iter().rev().find(|(k, _)| k == "SNEK_TUNE_RUNS").map(|(_, v)| v.clone());
        let dir = extra.or_else(|| std::env::var("SNEK_TUNE_RUNS").ok()).filter(|s| !s.is_empty());
        workdir.join(dir.unwrap_or_else(|| "runs/tune".into()))
    }

    fn new_summary(&self) -> Summary {
        let workdir = self.workdir();
        Summary { runs_dir: self.runs_dir(&workdir), workdir, ..Default::default() }
    }

    /// Adds the working directory, the registry and the test environment to a command.
    fn prepare(&self, mut spec: CommandSpec, summary: &Summary) -> CommandSpec {
        // Records from before the summary existed have no directories.
        let workdir = if summary.workdir.as_os_str().is_empty() { self.workdir() } else { summary.workdir.clone() };
        let runs = if summary.runs_dir.as_os_str().is_empty() { self.runs_dir(&workdir) } else { summary.runs_dir.clone() };
        spec.env.extend(self.extra_env.lock().unwrap().iter().cloned());
        spec.env.push(("SNEK_TUNE_RUNS".into(), runs.display().to_string()));
        spec.cwd = Some(workdir);
        spec
    }

    fn cli_spec(&self, args: &[&str], summary: &Summary) -> CommandSpec {
        self.prepare(target::cli_command(&self.cli(), args), summary)
    }

    fn output_files(&self, session: &str) -> (PathBuf, PathBuf) {
        let dir = self.data_dir.join("runs");
        (dir.join(format!("{session}.stdout")), dir.join(format!("{session}.stderr")))
    }

    fn record(&self, session: &str) -> Result<RunRecord, String> {
        self.store.lock().unwrap().get_run(session)?.ok_or_else(|| format!("no run `{session}`"))
    }

    /// `snek-tune status <run-id>`.
    fn query_status(&self, run_id: &str, summary: &Summary) -> Result<Event, String> {
        let (items, exit) = runner::run_collect(&self.cli_spec(&["status", run_id, "--json"], summary), QUERY_LIMIT)?;
        items
            .into_iter()
            .find_map(|i| match i {
                RunnerItem::Event { event } if matches!(event.kind, EventKind::Status { .. }) => Some(event),
                _ => None,
            })
            .ok_or_else(|| exit.error.unwrap_or_else(|| "snek-tune status gave no answer".into()))
    }

    /// Writes the job file, starts `snek-tune <mode> <job> --json` and returns the session id.
    pub fn start(self: &Arc<Self>, input: StartInput, emit: Emit) -> Result<String, String> {
        let conn = self.connection(input.connection_id.as_deref())?;
        let session = new_id("s", &self.counter);
        let jobs = self.data_dir.join("jobs");
        let (out, err) = self.output_files(&session);
        for dir in [&jobs, &self.data_dir.join("runs")] {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let job_path = jobs.join(format!("{session}.yaml"));
        std::fs::write(&job_path, &input.yaml).map_err(|e| format!("cannot write job file: {e}"))?;

        let name = if input.job_name.trim().is_empty() { "unnamed" } else { input.job_name.trim() };
        let is_run = input.mode == Mode::Run;
        let summary = Summary {
            target: Some(conn.as_ref().map_or("local", |c| c.kind.as_str()).to_string()),
            ..self.new_summary()
        };
        let rec = RunRecord {
            id: session.clone(),
            mode: input.mode.as_str().into(),
            job_name: name.into(),
            connection_id: conn.as_ref().map(|c| c.id.clone()),
            job_yaml: input.yaml.clone(),
            cli_run_id: is_run.then(|| new_run_id(name, now_ms(), self.counter.fetch_add(1, Ordering::SeqCst))),
            status: "running".into(),
            error: None,
            started_at: now_ms(),
            finished_at: None,
            parent_id: None,
            summary: serde_json::to_value(&summary).unwrap_or_default(),
        };
        self.store.lock().unwrap().insert_run(&rec)?;

        let launch = || -> Result<CommandSpec, String> {
            let t = target::for_connection(conn.as_ref(), self.cli(), self.data_dir.clone(), self.secrets.as_ref())?;
            let mut spec = t.command(input.mode, &job_path)?;
            if let Some(id) = &rec.cli_run_id {
                spec.args.extend(["--run-id".into(), id.clone()]);
            }
            spec.env.extend(self.hf_env()?);
            Ok(self.prepare(spec, &summary))
        };
        let spec = launch();
        let sess = Session::new(self, rec, emit);
        // Hold the map lock across launch so a very fast Exit cannot remove the entry before
        // it is inserted.
        let mut runs = self.runs.lock().unwrap();
        let launched = spec.and_then(|spec| {
            if is_run {
                runner::spawn_tailed(&spec, &out, &err, sess.sink())
            } else {
                runner::spawn(&spec, sess.sink())
            }
        });
        let result = self.register(&mut runs, &session, launched, is_run);
        drop(runs);
        if let (Ok(pid), true) = (&result, is_run) {
            let mut st = sess.state.lock().unwrap();
            if !st.done {
                st.summary.pid = Some(*pid);
                let v = serde_json::to_value(&st.summary).unwrap_or_default();
                let _ = self.store.lock().unwrap().set_summary(&session, &v);
            }
        }
        result.map(|_| session)
    }

    fn register(
        &self,
        runs: &mut std::collections::HashMap<String, Arc<Active>>,
        session: &str,
        launched: Result<RunHandle, String>,
        detached: bool,
    ) -> Result<u32, String> {
        match launched {
            Ok(h) => {
                let pid = h.pid();
                runs.insert(session.into(), Arc::new(Active { handle: Arc::new(h), follower: false, detached }));
                Ok(pid)
            }
            Err(e) => {
                let store = self.store.lock().unwrap();
                let _ = store.finish_run(session, "failed", Some(&e), now_ms());
                let _ = store.clear_cli_run_id(session);
                Err(e)
            }
        }
    }

    /// Starts `merge` or `push` for a run; the new session points to it with `parent_id`.
    fn start_command(self: &Arc<Self>, mode: &str, parent: &RunRecord, args: &[&str], emit: Emit) -> Result<String, String> {
        let from = Summary::of(parent);
        let summary = Summary { workdir: from.workdir, runs_dir: from.runs_dir, ..Default::default() };
        let mut spec = self.cli_spec(args, &summary);
        spec.env.extend(self.hf_env()?);
        let rec = RunRecord {
            id: new_id("s", &self.counter),
            mode: mode.into(),
            status: "running".into(),
            error: None,
            started_at: now_ms(),
            finished_at: None,
            parent_id: Some(parent.id.clone()),
            summary: serde_json::to_value(&summary).unwrap_or_default(),
            ..parent.clone()
        };
        let session = rec.id.clone();
        self.store.lock().unwrap().insert_run(&rec)?;
        let sess = Session::new(self, rec, emit);
        let mut runs = self.runs.lock().unwrap();
        let launched = runner::spawn(&spec, sess.sink());
        self.register(&mut runs, &session, launched, false).map(|_| session)
    }

    /// `snek-tune merge <adapter> --out <dir>`.
    pub fn merge(self: &Arc<Self>, input: MergeInput, emit: Emit) -> Result<String, String> {
        let parent = self.record(&input.session)?;
        let s = Summary::of(&parent);
        let text = |o: &Option<String>| o.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let out = match (text(&input.out), &parent.cli_run_id) {
            (Some(o), _) => s.workdir.join(o),
            (None, Some(id)) if is_run(&parent) => s.runs_dir.join(id).join("merged"),
            _ => PathBuf::from(format!("{}-merged", input.adapter.trim_end_matches('/'))),
        };
        if std::fs::read_dir(&out).is_ok_and(|mut d| d.next().is_some()) {
            return Err(format!("{} already exists and is not empty; choose another output directory", out.display()));
        }
        let out = out.display().to_string();
        let base = text(&input.base);
        let mut args = vec!["merge", input.adapter.as_str(), "--out", &out, "--json"];
        if let Some(b) = &base {
            args.extend(["--base", b]);
        }
        self.start_command("merge", &parent, &args, emit)
    }

    /// `snek-tune push <run-id>`: uploads to the Hugging Face repo named in the run's job.
    pub fn push(self: &Arc<Self>, session: &str, emit: Emit) -> Result<String, String> {
        let parent = self.record(session)?;
        let run_id = parent.cli_run_id.clone().filter(|_| is_run(&parent)).ok_or("only a registered run can be pushed")?;
        self.start_command("push", &parent, &["push", &run_id, "--json"], emit)
    }

    /// Follows a registered run with `snek-tune logs --follow`, replaying it from its start.
    fn follow(self: &Arc<Self>, rec: &RunRecord, emit: Emit) -> Result<(), String> {
        let run_id = rec.cli_run_id.clone().ok_or("the run has no snek-tune run id")?;
        let mut runs = self.runs.lock().unwrap();
        if runs.contains_key(&rec.id) {
            return Err("the run is already being followed".into());
        }
        {
            let store = self.store.lock().unwrap();
            store.reopen_run(&rec.id)?;
            store.clear_items(&rec.id)?;
        }
        emit(RunnerPayload { session: rec.id.clone(), seq: 0, item: RunnerItem::Reset });

        let spec = self.cli_spec(&["logs", &run_id, "--follow", "--json"], &Summary::of(rec));
        let sess = Session::new(self, rec.clone(), emit);
        let s = Arc::clone(&sess);
        let finished = Mutex::new(false);
        let sink: Sink = Arc::new(move |item| {
            let item = match item {
                RunnerItem::Exit { exit } => {
                    let known = finished.lock().unwrap().then_some(exit);
                    RunnerItem::Exit { exit: s.followed_exit(&run_id, known) }
                }
                other => {
                    if matches!(&other, RunnerItem::Event { event } if matches!(event.kind, EventKind::RunFinished { .. })) {
                        *finished.lock().unwrap() = true;
                    }
                    other
                }
            };
            s.handle(item);
        });
        match runner::spawn(&spec, sink) {
            Ok(h) => {
                let active = Active { handle: Arc::new(h), follower: true, detached: false };
                runs.insert(rec.id.clone(), Arc::new(active));
                Ok(())
            }
            Err(e) => {
                let _ = self.store.lock().unwrap().finish_run(&rec.id, "lost", Some(&e), now_ms());
                Err(e)
            }
        }
    }

    /// Reattaches a run of the history to its registry entry.
    pub fn reattach(self: &Arc<Self>, session: &str, emit: Emit) -> Result<(), String> {
        let rec = self.record(session)?;
        let run_id = rec.cli_run_id.clone().filter(|_| is_run(&rec)).ok_or("only a registered run can be reattached")?;
        if self.runs.lock().unwrap().contains_key(session) {
            return Err("the run is already being followed".into());
        }
        self.query_status(&run_id, &Summary::of(&rec))?;
        self.follow(&rec, emit)
    }

    /// At app start: reattaches every run that was active when the app closed, in background
    /// threads. Runs the registry does not know get the output they left behind.
    pub fn reattach_pending(self: &Arc<Self>, emit: Emit) -> Vec<std::thread::JoinHandle<()>> {
        let pending = std::mem::take(&mut *self.pending.lock().unwrap());
        pending
            .into_iter()
            .map(|rec| {
                let (core, emit) = (Arc::clone(self), Arc::clone(&emit));
                std::thread::spawn(move || {
                    let pid = Summary::of(&rec).pid;
                    let deadline = Instant::now() + QUERY_LIMIT;
                    let err = loop {
                        match core.reattach(&rec.id, Arc::clone(&emit)) {
                            Ok(()) => return,
                            Err(e) => {
                                // It may still be starting: the registry entry comes after imports.
                                let starting = pid.is_some_and(runner::pid_alive) && Instant::now() < deadline;
                                if !starting {
                                    break e;
                                }
                                std::thread::sleep(Duration::from_secs(1));
                            }
                        }
                    };
                    core.close_orphan(rec, err, emit);
                })
            })
            .collect()
    }

    fn close_orphan(self: &Arc<Self>, rec: RunRecord, why: String, emit: Emit) {
        let (out, err) = self.output_files(&rec.id);
        let _ = self.store.lock().unwrap().clear_items(&rec.id);
        emit(RunnerPayload { session: rec.id.clone(), seq: 0, item: RunnerItem::Reset });
        let sess = Session::new(self, rec, emit);
        let seen = runner::replay_files(&out, &err, &sess.sink());
        let (status, error) = match (seen.finished, seen.last_error) {
            (Some(f), _) => f,
            (None, Some(e)) => (RunStatus::Failed, Some(e)),
            (None, None) => (RunStatus::Lost, Some(format!("the run could not be reattached: {why}"))),
        };
        sess.handle(RunnerItem::Exit { exit: ExitInfo::new(None, false, status, error) });
    }

    /// Runs in the registry of the current working directory (`snek-tune status`), newest first.
    pub fn registry(&self) -> Result<Vec<RegistryRun>, String> {
        let (items, exit) = runner::run_collect(&self.cli_spec(&["status", "--json"], &self.new_summary()), QUERY_LIMIT)?;
        if exit.code != Some(exit_code::OK) {
            return Err(exit.error.unwrap_or_else(|| "snek-tune status failed".into()));
        }
        let created = |e: &Event| match &e.kind {
            EventKind::Status { details, .. } => details.get("created").and_then(Value::as_str).unwrap_or("").to_string(),
            _ => String::new(),
        };
        let store = self.store.lock().unwrap();
        let mut runs = Vec::new();
        for item in items {
            if let RunnerItem::Event { event } = item {
                if let (EventKind::Status { .. }, Some(id)) = (&event.kind, &event.run_id) {
                    let session = store.find_by_cli_run_id(id)?.map(|r| r.id);
                    runs.push(RegistryRun { status: event, session });
                }
            }
        }
        runs.sort_by_key(|r| std::cmp::Reverse(created(&r.status)));
        Ok(runs)
    }

    /// Adds a registry run that the app did not start (e.g. from a terminal) and follows it.
    pub fn attach(self: &Arc<Self>, run_id: &str, emit: Emit) -> Result<String, String> {
        if self.store.lock().unwrap().find_by_cli_run_id(run_id)?.is_some() {
            return Err(format!("`{run_id}` is already in the history"));
        }
        let mut summary = self.new_summary();
        let event = self.query_status(run_id, &summary)?;
        let EventKind::Status { details, .. } = &event.kind else {
            return Err("unexpected status answer".into());
        };
        let text = |k: &str| details.get(k).and_then(Value::as_str).map(str::to_string);
        summary.registered = true;
        summary.target = text("target");
        let run_dir = summary.runs_dir.join(run_id);
        let rec = RunRecord {
            id: new_id("s", &self.counter),
            mode: "attach".into(),
            job_name: text("name").unwrap_or_else(|| run_id.into()),
            connection_id: None,
            job_yaml: std::fs::read_to_string(run_dir.join("job.yaml")).unwrap_or_default(),
            cli_run_id: Some(run_id.into()),
            status: "running".into(),
            error: None,
            started_at: text("started").or(text("created")).and_then(|t| parse_ts(&t)).unwrap_or_else(now_ms),
            finished_at: None,
            parent_id: None,
            summary: serde_json::to_value(&summary).unwrap_or_default(),
        };
        self.store.lock().unwrap().insert_run(&rec)?;
        self.follow(&rec, emit)?;
        Ok(rec.id)
    }

    /// Cancels a run the way the suite expects: `snek-tune cancel <run-id>` first (the run
    /// stops after its current step and reports `cancelled`), a signal only if that does not
    /// end it within [`CANCEL_GRACE`]. Other commands are signalled right away. A run that is
    /// only followed gets the cancel command and is followed to its end.
    pub fn cancel(&self, session: &str) -> Result<(), String> {
        let active =
            self.runs.lock().unwrap().get(session).cloned().ok_or_else(|| format!("run `{session}` is not active"))?;
        let rec = self.record(session)?;
        let summary = Summary::of(&rec);
        let Some(run_id) = rec.cli_run_id.as_deref().filter(|_| is_run(&rec)) else {
            active.handle.cancel();
            return Ok(());
        };
        let spec = self.cli_spec(&["cancel", run_id, "--json"], &summary);
        if active.follower {
            let (_, exit) = runner::run_collect(&spec, QUERY_LIMIT)?;
            return match exit.code {
                Some(exit_code::OK) => Ok(()),
                _ => Err(exit.error.unwrap_or_else(|| "snek-tune cancel failed".into())),
            };
        }
        let local = summary.target.as_deref().is_none_or(|t| t == Kind::Local.as_str());
        active.handle.cancel_with(Some(spec), CANCEL_GRACE, local);
        Ok(())
    }

    /// Removes a session from the history. The snek-tune run directory is not touched.
    pub fn delete_run(&self, session: &str) -> Result<(), String> {
        if self.runs.lock().unwrap().contains_key(session) {
            return Err("the run is still active".into());
        }
        if !self.store.lock().unwrap().delete_run(session)? {
            return Err(format!("no run `{session}`"));
        }
        let (out, err) = self.output_files(session);
        for f in [out, err, self.data_dir.join("jobs").join(format!("{session}.yaml"))] {
            let _ = std::fs::remove_file(f);
        }
        Ok(())
    }

    pub fn artifacts(&self) -> Result<Vec<ArtifactInfo>, String> {
        let rows = {
            let store = self.store.lock().unwrap();
            let mut rows = Vec::new();
            for a in store.list_artifacts()? {
                if let Some(run) = store.get_run(&a.session)? {
                    rows.push((a, run));
                }
            }
            rows
        };
        Ok(rows
            .into_iter()
            .map(|(record, run)| {
                let path = record.path.as_ref().map(PathBuf::from);
                let exists = path.as_ref().map_or(record.url.is_some(), |p| p.exists());
                let size = path.filter(|_| exists).map(|p| size_of(&p));
                let run_session = run.parent_id.unwrap_or(run.id);
                ArtifactInfo { record, job_name: run.job_name, run_session, exists, size }
            })
            .collect())
    }

    pub fn active_sessions(&self) -> Vec<String> {
        self.runs.lock().unwrap().keys().cloned().collect()
    }

    /// Stops what must not outlive the app; training runs go on.
    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        for a in self.runs.lock().unwrap().values().filter(|a| !a.detached) {
            a.handle.terminate_now();
        }
    }

    /// Blocks until the session ends (tests).
    pub fn wait(&self, session: &str) {
        let a = self.runs.lock().unwrap().get(session).cloned();
        if let Some(a) = a {
            a.handle.wait();
        }
    }
}

impl Session {
    /// How a followed run ended. The registry has the final word; `known` is the exit built from
    /// a `run.finished` event, if one was read.
    fn followed_exit(&self, run_id: &str, known: Option<ExitInfo>) -> ExitInfo {
        let summary = self.state.lock().unwrap().summary.clone();
        let done = |status, error| {
            let code = match status {
                RunStatus::Succeeded => Some(exit_code::OK),
                RunStatus::Failed => Some(exit_code::FAILED),
                RunStatus::Cancelled => Some(exit_code::CANCELLED),
                RunStatus::Lost => None,
            };
            ExitInfo::new(code, status == RunStatus::Cancelled, status, error)
        };
        let lost = |why: String| match known.clone() {
            Some(k) => done(k.status, k.error),
            None => done(RunStatus::Lost, Some(why)),
        };
        match self.core.query_status(run_id, &summary) {
            Ok(Event { kind: EventKind::Status { status, details }, .. }) => {
                let text = |k: &str| details.get(k).and_then(Value::as_str);
                self.state.lock().unwrap().finished_at = text("finished").and_then(parse_ts);
                let error = text("error").map(str::to_string);
                match status.as_str() {
                    "succeeded" => done(RunStatus::Succeeded, error),
                    "failed" => done(RunStatus::Failed, error),
                    "cancelled" => done(RunStatus::Cancelled, error),
                    _ => lost("the log stream ended while the run goes on; reattach to follow it".into()),
                }
            }
            Ok(_) => lost("unexpected status answer".into()),
            Err(e) => lost(format!("the log stream ended and the run's status is unknown: {e}")),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::core::ConnectionInput;
    use crate::secrets::MemorySecrets;
    use crate::store::Store;
    use serde_json::json;

    fn open(dir: &Path) -> Arc<Core> {
        let store = Store::open(&dir.join("t.sqlite3")).unwrap();
        let c = Core::new(store, Box::new(MemorySecrets::default()), dir.to_path_buf());
        c.set_cli(&fake()).unwrap();
        Arc::new(c)
    }

    fn core(delay: &str) -> (Arc<Core>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let c = open(dir.path());
        set_env(&c, &[("FAKE_SNEK_TUNE_DELAY", delay)]);
        (c, dir)
    }

    fn set_env(c: &Core, env: &[(&str, &str)]) {
        *c.extra_env.lock().unwrap() = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    }

    fn fake() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/fake-snek-tune").display().to_string()
    }

    type Got = Arc<Mutex<Vec<RunnerPayload>>>;

    fn collect() -> (Emit, Got) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g2 = Arc::clone(&got);
        (Arc::new(move |p| g2.lock().unwrap().push(p)), got)
    }

    fn job(mode: Mode, yaml: &str, connection_id: Option<String>) -> StartInput {
        StartInput { mode, yaml: yaml.into(), job_name: "t".into(), connection_id }
    }

    fn run(c: &Arc<Core>, yaml: &str, conn: Option<String>) -> (String, Got) {
        let (emit, got) = collect();
        (c.start(job(Mode::Run, yaml, conn), emit).unwrap(), got)
    }

    fn rec(c: &Core, s: &str) -> RunRecord {
        c.record(s).unwrap()
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !f() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn exit_of(got: &Got) -> ExitInfo {
        match &got.lock().unwrap().last().unwrap().item {
            RunnerItem::Exit { exit } => exit.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn run_ids_and_timestamps() {
        let ms = parse_ts("2026-12-28T10:05:09.250Z").unwrap();
        assert_eq!(ms, 1_798_452_309_250);
        assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_ts("soon"), None);
        assert!(new_run_id("a b/ç", ms, 1).starts_with("a-b---20261228-100509-"));
        assert!(new_run_id("-x", ms, 1).starts_with("run-x-"));
        assert!(new_run_id("feb", parse_ts("2028-02-29T00:00:00Z").unwrap(), 0).starts_with("feb-20280229-000000-"));
    }

    #[test]
    fn start_records_run_and_items() {
        let (c, dir) = core("0");
        for (mode, registered) in [(Mode::Plan, false), (Mode::Run, true)] {
            let (emit, got) = collect();
            let s = c.start(job(mode, "name: t\n", None), emit).unwrap();
            c.wait(&s);
            assert_eq!(exit_of(&got).code, Some(0));
            let got = got.lock().unwrap();
            assert!(got.iter().enumerate().all(|(i, p)| p.seq == i as u64 && p.session == s));
            let run = rec(&c, &s);
            assert_eq!(run.status, "succeeded");
            assert_eq!(run.cli_run_id.is_some(), registered, "plan results carry run_id null");
            assert_eq!(c.store.lock().unwrap().run_items(&s).unwrap().len(), got.len());
            assert!(dir.path().join("jobs").join(format!("{s}.yaml")).exists());
            assert!(c.active_sessions().is_empty());
            assert!(c.cancel(&s).is_err());
            if registered {
                let sum = Summary::of(&run);
                assert_eq!((sum.step, sum.eval_loss, sum.best_eval_loss), (Some(240), Some(2.0981), Some(2.0981)));
                assert_eq!((sum.device.as_deref(), sum.exit_code, sum.pid), (Some("mps"), Some(0), None));
                assert!(dir.path().join("runs/tune").join(run.cli_run_id.unwrap()).join("status.json").exists());
            }
        }
        let (s, _) = run(&c, "name: t\n", None);
        c.wait(&s);
        c.delete_run(&s).unwrap();
        assert!(c.record(&s).is_err());
        assert!(c.delete_run(&s).is_err());
    }

    #[test]
    fn total_steps_come_from_status() {
        let (c, _dir) = core("0.03");
        let (s, got) = run(&c, "name: t\n", None);
        c.wait(&s);
        assert_eq!(Summary::of(&rec(&c, &s)).total_steps, Some(240));
        let got = got.lock().unwrap();
        assert!(got.iter().any(|p| matches!(&p.item, RunnerItem::Event { event } if matches!(event.kind, EventKind::Status { .. }))));
    }

    #[test]
    fn cancel_goes_through_snek_tune_cancel() {
        let (c, _dir) = core("0.1");
        let (s, got) = run(&c, "name: t\n", None);
        // Right away: the cancel is repeated until the run is registered.
        c.cancel(&s).unwrap();
        c.wait(&s);
        assert_eq!(rec(&c, &s).status, "cancelled");
        assert_eq!(exit_of(&got).code, Some(4), "stopped via the cancel marker");
    }

    #[test]
    fn a_restarted_app_reattaches_a_running_run() {
        let (first, dir) = core("0.05");
        let (s, got) = run(&first, "name: t\n", None);
        until("first metric", || Summary::of(&rec(&first, &s)).train_loss.is_some() || got.lock().unwrap().len() > 9);
        first.shutdown();

        let second = open(dir.path());
        assert_eq!(rec(&second, &s).status, "running");
        let (emit, got) = collect();
        for t in second.reattach_pending(emit) {
            t.join().unwrap();
        }
        assert_eq!(second.active_sessions(), [s.clone()]);
        let (again, _) = collect();
        assert!(second.reattach(&s, again).is_err(), "already followed");
        second.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded);
        let got = got.lock().unwrap();
        assert!(matches!(got[0].item, RunnerItem::Reset));
        assert!(matches!(&got[1].item, RunnerItem::Event { event } if matches!(event.kind, EventKind::RunStarted { .. })));
        assert_eq!(got[1].seq, 0);
        let losses = got
            .iter()
            .filter(|p| matches!(&p.item, RunnerItem::Event { event } if matches!(&event.kind, EventKind::Metric { name, .. } if name == "train/loss")))
            .count();
        assert_eq!(losses, 24, "the whole run is replayed");
        let run = rec(&second, &s);
        assert_eq!((run.status.as_str(), Summary::of(&run).step), ("succeeded", Some(240)));
        assert_eq!(second.artifacts().unwrap().len(), 2, "no duplicates from the replay");
    }

    #[test]
    fn a_followed_run_can_be_cancelled() {
        let (first, dir) = core("0.1");
        let (s, got) = run(&first, "name: t\n", None);
        until("started", || !got.lock().unwrap().is_empty());
        first.shutdown();
        let second = open(dir.path());
        let (emit, got) = collect();
        for t in second.reattach_pending(emit) {
            t.join().unwrap();
        }
        second.cancel(&s).unwrap();
        second.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Cancelled);
    }

    #[test]
    fn a_run_that_ended_or_died_while_the_app_was_closed() {
        let (first, dir) = core("0.1");
        let (dead, got) = run(&first, "name: dead\n", None);
        until("started", || !got.lock().unwrap().is_empty());
        let pid = Summary::of(&rec(&first, &dead)).pid.expect("pid is stored");
        // A run that ended before snek-tune registered it.
        let mut gone = rec(&first, &dead);
        gone.id = "s-gone".into();
        gone.cli_run_id = Some("never-registered".into());
        gone.summary["pid"] = Value::Null;
        gone.summary["registered"] = json!(false);
        first.shutdown();
        first.store.lock().unwrap().insert_run(&gone).unwrap();
        std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status().unwrap();
        first.wait(&dead);

        let second = open(dir.path());
        let (emit, _got) = collect();
        for t in second.reattach_pending(emit) {
            t.join().unwrap();
        }
        second.wait(&dead);
        let run = rec(&second, &dead);
        assert_eq!((run.status.as_str(), run.error.as_deref()), ("failed", Some("process exited without finishing")));
        let run = rec(&second, "s-gone");
        assert_eq!(run.status, "lost");
        assert!(run.error.unwrap().contains("never-registered"));
        assert_eq!(run.cli_run_id, None);
    }

    #[test]
    fn registry_runs_from_outside_can_be_attached() {
        let (c, dir) = core("0");
        let ok = std::process::Command::new(fake())
            .args(["run", "missing.yaml", "--run-id", "outside-1", "--json"])
            .env("FAKE_SNEK_TUNE_DELAY", "0")
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(ok.status.success());
        let list = c.registry().unwrap();
        assert_eq!((list.len(), list[0].status.run_id.as_deref(), &list[0].session), (1, Some("outside-1"), &None));
        let (emit, got) = collect();
        let s = c.attach("outside-1", emit).unwrap();
        c.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded);
        assert_eq!(rec(&c, &s).mode, "attach");
        assert_eq!(c.registry().unwrap()[0].session.as_deref(), Some(s.as_str()));
        let (emit, _) = collect();
        assert!(c.attach("outside-1", Arc::clone(&emit)).is_err());
        assert!(c.attach("nope", emit).unwrap_err().contains("no run 'nope'"));
    }

    #[test]
    fn merge_and_push_belong_to_their_run() {
        let (c, dir) = core("0");
        let (s, _) = run(&c, "name: t\n", None);
        c.wait(&s);
        let arts = c.artifacts().unwrap();
        let adapter = arts.iter().find(|a| a.record.kind == "adapter").unwrap();
        assert!(adapter.exists, "{adapter:?}");
        assert!(adapter.size.unwrap() > 0);
        let input = MergeInput { session: s.clone(), adapter: adapter.record.path.clone().unwrap(), out: None, base: None };
        let (emit, got) = collect();
        let m = c.merge(input.clone(), emit).unwrap();
        c.wait(&m);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded);
        assert_eq!(rec(&c, &m).parent_id.as_deref(), Some(s.as_str()));
        let arts = c.artifacts().unwrap();
        let merged = arts.iter().find(|a| a.record.kind == "merged-model").unwrap();
        assert_eq!(merged.run_session, s);
        let want = dir.path().join("runs/tune").join(rec(&c, &s).cli_run_id.unwrap()).join("merged").canonicalize().unwrap();
        assert_eq!(PathBuf::from(merged.record.path.clone().unwrap()).canonicalize().unwrap(), want);
        let (emit, _) = collect();
        assert!(c.merge(input, emit).unwrap_err().contains("not empty"));

        // Not in snek-tune yet: exit 3 is kept apart from a failure.
        let (emit, got) = collect();
        let p = c.push(&s, Arc::clone(&emit)).unwrap();
        c.wait(&p);
        assert!(exit_of(&got).not_implemented);
        assert!(Summary::of(&rec(&c, &p)).not_implemented);
        assert!(c.push(&p, emit).is_err(), "a push is not a run");

        // Once it lands, the token goes through the environment and the repo URL comes back.
        c.set_hf_token("hf_secret").unwrap();
        set_env(&c, &[("FAKE_SNEK_TUNE_PUSH", "1")]);
        let (emit, got) = collect();
        let p = c.push(&s, emit).unwrap();
        c.wait(&p);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded, "{:?}", exit_of(&got));
        assert!(c.artifacts().unwrap().iter().any(|a| a.record.url.is_some() && a.run_session == s));
        assert!(!serde_json::to_string(&c.store.lock().unwrap().run_items(&p).unwrap()).unwrap().contains("hf_secret"));
    }

    #[test]
    fn remote_targets_run_or_say_not_implemented() {
        let (c, _dir) = core("0");
        let cases = [
            ("ssh", json!({"host": "gpu.lan"}), vec![]),
            ("modal", json!({"gpu": "A100"}), vec![("token_id", "ak-1"), ("token_secret", "as-1")]),
            ("runpod", json!({}), vec![("api_key", "rp-1")]),
        ];
        for (kind, config, secrets) in cases {
            let conn = c
                .save_connection(ConnectionInput {
                    id: None,
                    kind: kind.into(),
                    name: kind.into(),
                    config,
                    secrets: secrets.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
                    clear_secrets: vec![],
                })
                .unwrap();
            let yaml = format!("name: t\ntarget: {{kind: {kind}}}\n");
            set_env(&c, &[("FAKE_SNEK_TUNE_DELAY", "0")]);
            let (s, got) = run(&c, &yaml, Some(conn.id.clone()));
            c.wait(&s);
            let exit = exit_of(&got);
            assert!(exit.not_implemented && exit.code == Some(3), "{kind}: {exit:?}");
            let r = rec(&c, &s);
            assert_eq!(r.cli_run_id, None, "nothing was registered");
            assert_eq!(Summary::of(&r).target.as_deref(), Some(kind));

            // With the target in place (the fake checks that the provider keys arrived).
            set_env(&c, &[("FAKE_SNEK_TUNE_DELAY", "0"), ("FAKE_SNEK_TUNE_REMOTE", "1")]);
            let (s, got) = run(&c, &yaml, Some(conn.id));
            c.wait(&s);
            assert_eq!(exit_of(&got).status, RunStatus::Succeeded, "{kind}: {:?}", exit_of(&got));
            assert_eq!(Summary::of(&rec(&c, &s)).target.as_deref(), Some(kind));
        }
    }

    #[test]
    fn start_with_missing_cli_fails_cleanly() {
        let (c, _d) = core("0");
        c.set_cli("/nonexistent/snek-tune").unwrap();
        let (emit, _) = collect();
        let err = c.start(StartInput { job_name: "".into(), ..job(Mode::Run, "x", None) }, emit).unwrap_err();
        assert!(err.contains("cannot start"));
        let runs = c.store.lock().unwrap().list_runs(5).unwrap();
        assert_eq!((runs[0].status.as_str(), runs[0].job_name.as_str()), ("failed", "unnamed"));
        assert_eq!(runs[0].cli_run_id, None);
    }

    /// Runs the real suite when `SNEK_TUNE_REAL` names its binary (see README); otherwise it
    /// passes without a check. `params` lets `plan` work without network.
    #[test]
    fn real_snek_tune_validate_and_plan() {
        let Ok(bin) = std::env::var("SNEK_TUNE_REAL") else {
            eprintln!("SNEK_TUNE_REAL not set; skipping");
            return;
        };
        let (c, dir) = core("0");
        c.set_cli(&bin).unwrap();
        write_data(dir.path());
        set_env(&c, &[("HF_HUB_OFFLINE", "1")]);
        let yaml = "schema_version: 1\nname: studio-it\n\
            base: {source: hf, id: Qwen/Qwen2.5-Coder-1.5B-Instruct, params: 1540000000}\n\
            method: {kind: lora, rank: 16}\ndata: {train: [{path: data/train.jsonl}]}\n\
            train: {max_steps: 10, seq_len: 512}\ntarget: {kind: local}\n";
        for (mode, ty) in [(Mode::Validate, "validation"), (Mode::Plan, "plan")] {
            let (emit, got) = collect();
            let s = c.start(job(mode, yaml, None), emit).unwrap();
            c.wait(&s);
            assert_eq!(exit_of(&got).code, Some(0), "{got:?}");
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
        }
    }

    fn write_data(dir: &Path) {
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let line = "{\"messages\":[{\"role\":\"user\",\"content\":\"hi\"},{\"role\":\"assistant\",\"content\":\"hello there\"}]}\n";
        std::fs::write(dir.join("data/train.jsonl"), line.repeat(8)).unwrap();
        let eval = "{\"messages\":[{\"role\":\"user\",\"content\":\"bye\"},{\"role\":\"assistant\",\"content\":\"good bye\"}]}\n";
        std::fs::write(dir.join("data/eval.jsonl"), eval).unwrap();
    }

    /// Trains a tiny model with the real suite: run, app restart during the run, merge, cancel.
    /// Needs `SNEK_TUNE_REAL` and `SNEK_TUNE_REAL_BASE` (a small base; id or local path).
    #[test]
    fn real_snek_tune_run_restart_merge_cancel() {
        let (Ok(bin), Ok(base)) = (std::env::var("SNEK_TUNE_REAL"), std::env::var("SNEK_TUNE_REAL_BASE")) else {
            eprintln!("SNEK_TUNE_REAL and SNEK_TUNE_REAL_BASE not set; skipping");
            return;
        };
        let (first, dir) = core("0");
        first.set_cli(&bin).unwrap();
        write_data(dir.path());
        let yaml = |steps: u32| {
            format!(
                "name: studio-real\nbase: {{source: hf, id: \"{base}\"}}\nmethod: {{kind: lora, rank: 4}}\n\
                 data: {{train: [{{path: data/train.jsonl}}], eval: [{{path: data/eval.jsonl}}]}}\n\
                 train: {{max_steps: {steps}, seq_len: 64, batch_tokens: 128, log_every: 1}}\n\
                 target: {{kind: local, device: cpu}}\n"
            )
        };
        let has_loss = |got: &Got| {
            got.lock().unwrap().iter().any(|p| matches!(&p.item, RunnerItem::Event { event } if matches!(event.kind, EventKind::Metric { .. })))
        };
        let wait_loss = |got: &Got, s: &str, c: &Core| {
            let deadline = Instant::now() + Duration::from_secs(120);
            while !has_loss(got) {
                assert!(Instant::now() < deadline && c.active_sessions().contains(&s.to_string()), "{got:?}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };

        let (s, got) = run(&first, &yaml(400), None);
        wait_loss(&got, &s, &first);
        first.shutdown();
        let c = open(dir.path());
        c.set_cli(&bin).unwrap();
        let (emit, got) = collect();
        for t in c.reattach_pending(emit) {
            t.join().unwrap();
        }
        c.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded, "{:?}", exit_of(&got));
        let sum = Summary::of(&rec(&c, &s));
        assert_eq!((sum.step, sum.total_steps), (Some(400), Some(400)));
        assert!(sum.eval_loss.is_some());

        let adapter = c.artifacts().unwrap().into_iter().find(|a| a.record.kind == "adapter").unwrap().record.path.unwrap();
        let (emit, got) = collect();
        let m = c.merge(MergeInput { session: s, adapter, out: None, base: None }, emit).unwrap();
        c.wait(&m);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded, "{got:?}");
        assert!(c.artifacts().unwrap().iter().any(|a| a.record.kind == "merged-model" && a.exists));

        let (s, got) = run(&c, &yaml(100_000), None);
        wait_loss(&got, &s, &c);
        c.cancel(&s).unwrap();
        c.wait(&s);
        assert_eq!((exit_of(&got).status, exit_of(&got).code), (RunStatus::Cancelled, Some(4)));
    }

    /// The real SSH target, with a fake `ssh` (`$SNEK_TUNE_SSH`) that runs commands on this machine.
    /// `SNEK_TUNE_REAL_PYTHON` names a python that can import snek_tune.
    #[test]
    fn real_snek_tune_ssh_run_and_cancel() {
        use std::os::unix::fs::PermissionsExt;
        let var = |k: &str| std::env::var(k);
        let (Ok(bin), Ok(base), Ok(python)) = (var("SNEK_TUNE_REAL"), var("SNEK_TUNE_REAL_BASE"), var("SNEK_TUNE_REAL_PYTHON")) else {
            eprintln!("SNEK_TUNE_REAL, SNEK_TUNE_REAL_BASE and SNEK_TUNE_REAL_PYTHON not set; skipping");
            return;
        };
        let (c, dir) = core("0");
        c.set_cli(&bin).unwrap();
        write_data(dir.path());
        let ssh = dir.path().join("fake-ssh");
        let script = "#!/bin/bash\nwhile [ $# -gt 0 ]; do case \"$1\" in -o|-p|-i|-l) shift 2;; -*) shift;; *) break;; esac; done\nshift\nexec /bin/bash -c \"$*\"\n";
        std::fs::write(&ssh, script).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        set_env(&c, &[("SNEK_TUNE_SSH", ssh.to_str().unwrap()), ("SNEK_TUNE_NO_KEYCHAIN", "1"), ("HF_HUB_OFFLINE", "1")]);
        let workdir = dir.path().join("remote");
        let conn = c
            .save_connection(ConnectionInput {
                id: None,
                kind: "ssh".into(),
                name: "box".into(),
                config: json!({"host": "gpu.box"}),
                secrets: Default::default(),
                clear_secrets: vec![],
            })
            .unwrap();
        let yaml = |steps: u32| {
            format!(
                "name: studio-ssh\nbase: {{source: hf, id: \"{base}\"}}\nmethod: {{kind: lora, rank: 4}}\n\
                 data: {{train: [{{path: data/train.jsonl}}]}}\n\
                 train: {{max_steps: {steps}, seq_len: 64, batch_tokens: 128, log_every: 1}}\n\
                 target: {{kind: ssh, host: gpu.box, workdir: \"{}\", python: \"{python}\"}}\n",
                workdir.display()
            )
        };
        let (s, got) = run(&c, &yaml(5), Some(conn.id.clone()));
        c.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Succeeded, "{got:?}");
        let sum = Summary::of(&rec(&c, &s));
        assert_eq!((sum.target.as_deref(), sum.step), (Some("ssh"), Some(5)));
        assert!(c.artifacts().unwrap().iter().any(|a| a.record.kind == "adapter" && a.exists), "adapter was downloaded");

        let (s, got) = run(&c, &yaml(100_000), Some(conn.id));
        let deadline = Instant::now() + Duration::from_secs(60);
        while Summary::of(&rec(&c, &s)).step.is_none() {
            assert!(Instant::now() < deadline, "{got:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
        c.cancel(&s).unwrap();
        c.wait(&s);
        assert_eq!(exit_of(&got).status, RunStatus::Cancelled, "{:?}", exit_of(&got));
    }
}
