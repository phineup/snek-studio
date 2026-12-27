// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! Spawns `snek-tune ... --json`, parses its stdout event lines and forwards them to a sink.

use crate::events::{parse_line, EventKind, ParsedLine, RunStatus};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a cancelled run gets to exit after SIGTERM before it is killed.
pub const CANCEL_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Extra environment variables (secrets for remote targets go here, never into files).
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub cancelled: bool,
    /// Final status: the `run.finished` status if one arrived, otherwise derived from the exit.
    pub status: RunStatus,
    pub error: Option<String>,
    /// Exit code 3: the command or target is not implemented in snek-tune yet.
    pub not_implemented: bool,
}

impl ExitInfo {
    pub fn new(code: Option<i32>, cancelled: bool, status: RunStatus, error: Option<String>) -> Self {
        ExitInfo { code, cancelled, status, error, not_implemented: code == Some(exit_code::NOT_IMPLEMENTED) }
    }
}

/// One item forwarded to the UI and the store.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RunnerItem {
    Event { event: crate::events::Event },
    Text { stream: Stream, line: String },
    Invalid { line: String, error: String },
    Exit { exit: ExitInfo },
    /// The session is replayed from its start: drop what is shown. Never stored.
    Reset,
}

pub type Sink = Arc<dyn Fn(RunnerItem) + Send + Sync>;

pub struct RunHandle {
    child: Arc<Mutex<Option<Child>>>,
    pid: u32,
    cancelled: Arc<AtomicBool>,
    waiter: Mutex<Option<JoinHandle<ExitInfo>>>,
}

fn wait_gone(child: &Arc<Mutex<Option<Child>>>, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if child.lock().unwrap().is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.lock().unwrap().is_none()
}

/// Builds the process for a spec: arguments, environment, working directory and no stdin.
fn command(spec: &CommandSpec) -> Command {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).stdin(Stdio::null());
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    if let Some(dir) = &spec.cwd {
        cmd.current_dir(dir);
    }
    cmd
}

impl RunHandle {
    /// Stops the run. With `graceful` (e.g. `snek-tune cancel <run-id>`), that command runs
    /// first and the process gets `grace` to finish its step and exit; then SIGTERM. It is
    /// repeated until it succeeds, because a run that is still starting is not registered yet.
    /// With `kill`, a process that ignores SIGTERM for [`CANCEL_GRACE`] is killed; remote runs
    /// pass false, since a killed CLI could leave the remote GPU running.
    pub fn cancel_with(&self, graceful: Option<CommandSpec>, grace: Duration, kill: bool) {
        if self.cancelled.swap(true, Ordering::SeqCst) {
            return;
        }
        let child = Arc::clone(&self.child);
        let pid = self.pid;
        std::thread::spawn(move || {
            if let Some(spec) = graceful {
                let deadline = Instant::now() + grace;
                while Instant::now() < deadline {
                    let sent = command(&spec)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success());
                    let left = deadline.saturating_duration_since(Instant::now());
                    if wait_gone(&child, if sent { left } else { left.min(Duration::from_secs(1)) }) {
                        return;
                    }
                }
            }
            terminate(pid, &child);
            if wait_gone(&child, CANCEL_GRACE) || !kill {
                return;
            }
            if let Some(c) = child.lock().unwrap().as_mut() {
                let _ = c.kill();
            }
        });
    }

    /// Stops the run now: SIGTERM on Unix, then a kill after [`CANCEL_GRACE`].
    pub fn cancel(&self) {
        self.cancel_with(None, Duration::ZERO, true);
    }

    /// Sends the stop signal without waiting (used when the app quits).
    pub fn terminate_now(&self) {
        if self.child.lock().unwrap().is_some() {
            terminate(self.pid, &self.child);
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Blocks until the process exits and all output is forwarded. Later calls return `None`.
    pub fn wait(&self) -> Option<ExitInfo> {
        let h = self.waiter.lock().unwrap().take()?;
        h.join().ok()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[cfg(unix)]
fn terminate(pid: u32, _child: &Arc<Mutex<Option<Child>>>) {
    let _ = Command::new("kill").arg("-TERM").arg(pid.to_string()).status();
}

#[cfg(not(unix))]
fn terminate(_pid: u32, child: &Arc<Mutex<Option<Child>>>) {
    if let Some(c) = child.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
}

/// Exit codes fixed by the contract.
pub mod exit_code {
    pub const OK: i32 = 0;
    pub const FAILED: i32 = 1;
    pub const INVALID: i32 = 2;
    pub const NOT_IMPLEMENTED: i32 = 3;
    pub const CANCELLED: i32 = 4;
}

/// What the output said about the end of the command.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    pub finished: Option<(RunStatus, Option<String>)>,
    pub last_error: Option<String>,
}

/// Parses one output line, forwards it and notes `run.finished` and error logs.
pub fn handle_line(line: &str, stream: Stream, sink: &Sink, seen: &Mutex<Seen>) {
    if stream == Stream::Stderr {
        let line = line.trim_end();
        if !line.is_empty() {
            sink(RunnerItem::Text { stream, line: line.to_string() });
        }
        return;
    }
    match parse_line(line) {
        None => {}
        Some(ParsedLine::Event(event)) => {
            match &event.kind {
                EventKind::RunFinished { status, error } => {
                    seen.lock().unwrap().finished = Some((*status, error.clone()));
                }
                EventKind::Log { level, message } if level == "error" => {
                    seen.lock().unwrap().last_error = Some(message.clone());
                }
                _ => {}
            }
            sink(RunnerItem::Event { event });
        }
        Some(ParsedLine::Text(line)) => sink(RunnerItem::Text { stream, line }),
        Some(ParsedLine::Invalid { line, error }) => sink(RunnerItem::Invalid { line, error }),
    }
}

/// Starts a process that outlives the app: its own process group, stdout and stderr to files,
/// no pipes back to the app (a closed pipe would kill a run when the app quits).
pub fn spawn_detached(spec: &CommandSpec, stdout: &Path, stderr: &Path) -> Result<Child, String> {
    let open = |p: &Path| std::fs::File::create(p).map_err(|e| format!("cannot create {}: {e}", p.display()));
    let mut cmd = command(spec);
    cmd.stdout(open(stdout)?).stderr(open(stderr)?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().map_err(|e| format!("cannot start `{}`: {e}", spec.program.display()))
}

/// Reads the complete lines appended to a growing file.
struct LineTail {
    path: PathBuf,
    file: Option<std::fs::File>,
    partial: Vec<u8>,
}

impl LineTail {
    fn new(path: &Path) -> Self {
        LineTail { path: path.to_path_buf(), file: None, partial: Vec::new() }
    }

    /// Lines completed since the last call. With `last`, an unfinished final line is included.
    fn poll(&mut self, last: bool) -> Vec<String> {
        if self.file.is_none() {
            self.file = std::fs::File::open(&self.path).ok();
        }
        if let Some(f) = &mut self.file {
            let _ = f.read_to_end(&mut self.partial);
        }
        let end = if last { self.partial.len() } else { self.partial.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1) };
        let done: Vec<u8> = self.partial.drain(..end).collect();
        done.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| String::from_utf8_lossy(l).into_owned()).collect()
    }
}

/// Forwards what a detached command wrote to its output files (used when the app was closed
/// while the command ended) and returns what the output said about the end.
pub fn replay_files(stdout: &Path, stderr: &Path, sink: &Sink) -> Seen {
    let seen = Mutex::new(Seen::default());
    for (path, stream) in [(stdout, Stream::Stdout), (stderr, Stream::Stderr)] {
        for line in LineTail::new(path).poll(true) {
            handle_line(&line, stream, sink, &seen);
        }
    }
    seen.into_inner().unwrap()
}

/// Runs a command to its end and returns its items; it is stopped after `limit`.
pub fn run_collect(spec: &CommandSpec, limit: Duration) -> Result<(Vec<RunnerItem>, ExitInfo), String> {
    let items = Arc::new(Mutex::new(Vec::new()));
    let i2 = Arc::clone(&items);
    let h = spawn(spec, Arc::new(move |it| i2.lock().unwrap().push(it)))?;
    if !wait_gone(&h.child, limit) {
        h.cancel();
        h.wait();
        return Err(format!("`{}` timed out after {}s", spec.args.join(" "), limit.as_secs()));
    }
    let exit = h.wait().ok_or("the output reader stopped")?;
    let items = std::mem::take(&mut *items.lock().unwrap());
    Ok((items, exit))
}

/// Whether a process id is alive (Unix: `kill -0`).
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// Final status when no `run.finished` event arrived (validate, plan, CLI errors, crashes).
pub fn status_from_exit(code: Option<i32>, cancelled: bool, last_error: Option<String>) -> (RunStatus, Option<String>) {
    let with = |what: String| Some(match &last_error {
        Some(e) => format!("{what}: {e}"),
        None => what,
    });
    match code {
        Some(exit_code::OK) if !cancelled => (RunStatus::Succeeded, None),
        Some(exit_code::CANCELLED) => (RunStatus::Cancelled, None),
        _ if cancelled => (RunStatus::Cancelled, None),
        Some(exit_code::INVALID) => (RunStatus::Failed, with("invalid job or arguments (exit 2)".into())),
        Some(exit_code::NOT_IMPLEMENTED) => (RunStatus::Failed, with("not implemented yet in snek-tune (exit 3)".into())),
        Some(c) => (RunStatus::Failed, with(format!("snek-tune exited with code {c}"))),
        None => (RunStatus::Failed, with("snek-tune was killed by a signal".into())),
    }
}

fn reader_thread<R: Read + Send + 'static>(r: R, stream: Stream, sink: Sink, seen: Arc<Mutex<Seen>>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            handle_line(&String::from_utf8_lossy(&buf), stream, &sink, &seen);
        }
    })
}

/// Starts the command. Output items go to `sink`; the last item is always [`RunnerItem::Exit`].
pub fn spawn(spec: &CommandSpec, sink: Sink) -> Result<RunHandle, String> {
    let mut child = command(spec)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start `{}`: {e}", spec.program.display()))?;
    let pid = child.id();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let seen = Arc::new(Mutex::new(Seen::default()));
    let out_t = reader_thread(stdout, Stream::Stdout, Arc::clone(&sink), Arc::clone(&seen));
    let err_t = reader_thread(stderr, Stream::Stderr, Arc::clone(&sink), Arc::clone(&seen));

    let child = Arc::new(Mutex::new(Some(child)));
    let cancelled = Arc::new(AtomicBool::new(false));
    let waiter = {
        let child = Arc::clone(&child);
        let cancelled = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            let code = loop {
                match poll_exit(&child) {
                    Some(code) => break code,
                    None => std::thread::sleep(Duration::from_millis(25)),
                }
            };
            let _ = out_t.join();
            let _ = err_t.join();
            finish(code, &cancelled, &seen, &sink)
        })
    };

    Ok(RunHandle { child, pid, cancelled, waiter: Mutex::new(Some(waiter)) })
}

/// The exit code once the process has ended (`Some(None)`: ended by a signal).
fn poll_exit(child: &Mutex<Option<Child>>) -> Option<Option<i32>> {
    let mut guard = child.lock().unwrap();
    let code = match guard.as_mut().expect("child present until exit").try_wait() {
        Ok(None) => return None,
        Ok(Some(st)) => st.code(),
        Err(_) => None,
    };
    *guard = None;
    Some(code)
}

fn finish(code: Option<i32>, cancelled: &AtomicBool, seen: &Mutex<Seen>, sink: &Sink) -> ExitInfo {
    let was_cancelled = cancelled.load(Ordering::SeqCst);
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    let (status, error) = match seen.finished {
        Some((s, e)) => (s, e),
        None => status_from_exit(code, was_cancelled, seen.last_error),
    };
    let exit = ExitInfo::new(code, was_cancelled, status, error);
    sink(RunnerItem::Exit { exit: exit.clone() });
    exit
}

/// Like [`spawn`], but the process is detached (see [`spawn_detached`]) and its output is read
/// from the two files, so it keeps running when the app quits.
pub fn spawn_tailed(spec: &CommandSpec, stdout: &Path, stderr: &Path, sink: Sink) -> Result<RunHandle, String> {
    let child = spawn_detached(spec, stdout, stderr)?;
    let pid = child.id();
    let child = Arc::new(Mutex::new(Some(child)));
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut tails = [(LineTail::new(stdout), Stream::Stdout), (LineTail::new(stderr), Stream::Stderr)];
    let waiter = {
        let child = Arc::clone(&child);
        let cancelled = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            let seen = Mutex::new(Seen::default());
            loop {
                // The exit is checked before the files are read, so the last lines are not lost.
                let exited = poll_exit(&child);
                for (tail, stream) in &mut tails {
                    for line in tail.poll(exited.is_some()) {
                        handle_line(&line, *stream, &sink, &seen);
                    }
                }
                if let Some(code) = exited {
                    return finish(code, &cancelled, &seen, &sink);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    };
    Ok(RunHandle { child, pid, cancelled, waiter: Mutex::new(Some(waiter)) })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn collect() -> (Sink, Arc<Mutex<Vec<RunnerItem>>>) {
        let items = Arc::new(Mutex::new(Vec::new()));
        let i2 = Arc::clone(&items);
        (Arc::new(move |it| i2.lock().unwrap().push(it)), items)
    }

    fn script(dir: &tempfile::TempDir, body: &str) -> PathBuf {
        let p = dir.path().join("tool.sh");
        // Written by a child process: a write handle in this process can leak into a program that
        // another test starts at that moment, and Linux then refuses to run the script (ETXTBSY).
        let ok = std::process::Command::new("/bin/sh")
            .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
            .arg(&p)
            .arg(format!("#!/bin/sh\n{body}\n"))
            .status()
            .unwrap();
        assert!(ok.success());
        p
    }

    fn fake() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/fake-snek-tune")
    }

    #[test]
    fn forwards_events_text_stderr_and_exit() {
        let dir = tempfile::tempdir().unwrap();
        let p = script(
            &dir,
            r#"echo '{"schema_version":1,"run_id":"r","ts":"t","type":"metric","step":1,"name":"train/loss","value":3.0}'
echo 'plain text'
echo '{"run_id":"r","ts":"t","type":"metric"}'
echo 'warning on stderr' >&2
echo '{"schema_version":1,"run_id":"r","ts":"t","type":"run.finished","status":"succeeded"}'"#,
        );
        let (sink, items) = collect();
        let h = spawn(&CommandSpec { program: p, ..Default::default() }, sink).unwrap();
        let exit = h.wait().unwrap();
        assert_eq!(exit.status, RunStatus::Succeeded);
        assert_eq!(exit.code, Some(0));
        let items = items.lock().unwrap();
        assert!(matches!(items.last(), Some(RunnerItem::Exit { .. })));
        let events = items.iter().filter(|i| matches!(i, RunnerItem::Event { .. })).count();
        assert_eq!(events, 2);
        assert!(items.iter().any(|i| matches!(i, RunnerItem::Invalid { .. })));
        assert!(items.contains(&RunnerItem::Text { stream: Stream::Stdout, line: "plain text".into() }));
        assert!(items.contains(&RunnerItem::Text { stream: Stream::Stderr, line: "warning on stderr".into() }));
    }

    #[test]
    fn nonzero_exit_without_finished_is_failed() {
        let dir = tempfile::tempdir().unwrap();
        let p = script(&dir, "echo boom >&2\nexit 5");
        let (sink, _items) = collect();
        let exit = spawn(&CommandSpec { program: p, ..Default::default() }, sink).unwrap().wait().unwrap();
        assert_eq!(exit.status, RunStatus::Failed);
        assert_eq!(exit.code, Some(5));
        assert!(exit.error.unwrap().contains("code 5"));
    }

    #[test]
    fn exit_codes_follow_the_contract() {
        assert_eq!(status_from_exit(Some(0), false, None), (RunStatus::Succeeded, None));
        assert_eq!(status_from_exit(Some(4), false, None).0, RunStatus::Cancelled);
        assert_eq!(status_from_exit(Some(0), true, None).0, RunStatus::Cancelled);
        assert_eq!(status_from_exit(None, true, None).0, RunStatus::Cancelled);
        let (s, e) = status_from_exit(Some(2), false, Some("bad yaml".into()));
        assert_eq!(s, RunStatus::Failed);
        assert_eq!(e.unwrap(), "invalid job or arguments (exit 2): bad yaml");
        assert!(status_from_exit(Some(3), false, None).1.unwrap().contains("not implemented"));
        assert!(status_from_exit(None, false, None).1.unwrap().contains("signal"));
    }

    #[test]
    fn last_error_log_explains_failure() {
        let (sink, _) = collect();
        let spec = CommandSpec {
            program: fake(),
            args: vec!["run".into(), "job.yaml".into(), "--target".into(), "modal".into(), "--json".into()],
            ..Default::default()
        };
        let exit = spawn(&spec, sink).unwrap().wait().unwrap();
        assert_eq!(exit.code, Some(3));
        assert_eq!(exit.status, RunStatus::Failed);
        assert!(exit.error.unwrap().contains("target modal is not implemented yet"));
    }

    #[test]
    fn env_is_passed_to_child() {
        let dir = tempfile::tempdir().unwrap();
        let p = script(&dir, r#"echo "{\"run_id\":\"r\",\"ts\":\"t\",\"type\":\"log\",\"message\":\"$MY_SECRET\"}""#);
        let (sink, items) = collect();
        let spec = CommandSpec { program: p, env: vec![("MY_SECRET".into(), "s3".into())], ..Default::default() };
        spawn(&spec, sink).unwrap().wait().unwrap();
        let items = items.lock().unwrap();
        match &items[0] {
            RunnerItem::Event { event } => {
                assert_eq!(event.kind, EventKind::Log { level: "info".into(), message: "s3".into() })
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn missing_program_is_an_error() {
        let (sink, _) = collect();
        let err = spawn(&CommandSpec { program: "/nonexistent/snek-tune".into(), ..Default::default() }, sink)
            .err()
            .unwrap();
        assert!(err.contains("cannot start"));
    }

    #[test]
    fn replays_fake_suite_run() {
        let (sink, items) = collect();
        let tmp = tempfile::tempdir().unwrap();
        let spec = CommandSpec {
            program: fake(),
            args: vec!["run".into(), "job.yaml".into(), "--json".into()],
            env: vec![("FAKE_SNEK_TUNE_DELAY".into(), "0".into())],
            cwd: Some(tmp.path().into()),
        };
        let exit = spawn(&spec, sink).unwrap().wait().unwrap();
        assert_eq!(exit.status, RunStatus::Succeeded);
        let items = items.lock().unwrap();
        let metrics = items
            .iter()
            .filter(|i| matches!(i, RunnerItem::Event { event } if matches!(event.kind, EventKind::Metric { .. })))
            .count();
        assert!(metrics > 10, "metrics: {metrics}");
        assert!(!items.iter().any(|i| matches!(i, RunnerItem::Invalid { .. })));
    }

    #[test]
    fn fake_suite_failure_scenario() {
        let (sink, _) = collect();
        let tmp = tempfile::tempdir().unwrap();
        let spec = CommandSpec {
            program: fake(),
            args: vec!["run".into(), "job.yaml".into(), "--json".into()],
            env: vec![
                ("FAKE_SNEK_TUNE_DELAY".into(), "0".into()),
                ("FAKE_SNEK_TUNE_SCENARIO".into(), "fail".into()),
            ],
            cwd: Some(tmp.path().into()),
        };
        let exit = spawn(&spec, sink).unwrap().wait().unwrap();
        assert_eq!(exit.status, RunStatus::Failed);
        assert!(exit.error.is_some());
    }

    #[test]
    fn cancel_stops_a_slow_run() {
        let (sink, items) = collect();
        let tmp = tempfile::tempdir().unwrap();
        let spec = CommandSpec {
            program: fake(),
            args: vec!["run".into(), "job.yaml".into(), "--json".into()],
            env: vec![("FAKE_SNEK_TUNE_DELAY".into(), "0.2".into())],
            cwd: Some(tmp.path().into()),
        };
        let h = spawn(&spec, sink).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let started = Instant::now();
        h.cancel();
        let exit = h.wait().unwrap();
        assert!(started.elapsed() < CANCEL_GRACE + Duration::from_secs(2));
        assert!(exit.cancelled);
        assert_eq!(exit.status, RunStatus::Cancelled);
        let items = items.lock().unwrap();
        assert!(matches!(items.last(), Some(RunnerItem::Exit { .. })));
    }

    #[test]
    fn tailed_run_reads_files_and_keeps_the_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let p = script(&dir, "echo one\nsleep 0.3\necho err >&2\nprintf 'no newline'\nexit 3");
        let (sink, items) = collect();
        let (out, err) = (dir.path().join("o"), dir.path().join("e"));
        let exit = spawn_tailed(&CommandSpec { program: p, ..Default::default() }, &out, &err, sink).unwrap().wait().unwrap();
        assert_eq!(exit.code, Some(3));
        assert!(exit.not_implemented);
        let items = items.lock().unwrap();
        for (stream, line) in [(Stream::Stdout, "one"), (Stream::Stderr, "err"), (Stream::Stdout, "no newline")] {
            assert!(items.contains(&RunnerItem::Text { stream, line: line.into() }), "{line}");
        }
        assert_eq!(items.len(), 4);
        assert_eq!(std::fs::read_to_string(out).unwrap(), "one\nno newline");
    }

    #[test]
    fn collects_large_output_and_times_out() {
        let dir = tempfile::tempdir().unwrap();
        // More than a pipe buffer.
        let p = script(&dir, "i=0; while [ $i -lt 3000 ]; do echo 'a line that is long enough to fill the pipe buffer'; i=$((i+1)); done");
        let spec = CommandSpec { program: p, ..Default::default() };
        let (items, exit) = run_collect(&spec, Duration::from_secs(20)).unwrap();
        assert_eq!((items.len(), exit.code), (3001, Some(0)));
        let p = script(&dir, "exec sleep 30");
        let spec = CommandSpec { program: p, ..Default::default() };
        assert!(run_collect(&spec, Duration::from_millis(200)).unwrap_err().contains("timed out"));
    }

    #[test]
    fn graceful_cancel_uses_cancel_command() {
        let state = tempfile::tempdir().unwrap();
        let env = vec![
            ("FAKE_SNEK_TUNE_DELAY".to_string(), "0.1".to_string()),
            ("SNEK_TUNE_RUNS".to_string(), state.path().display().to_string()),
        ];
        let (sink, items) = collect();
        let spec = CommandSpec {
            program: fake(),
            args: ["run", "job.yaml", "--run-id", "r-grace", "--json"].map(String::from).to_vec(),
            env: env.clone(),
            ..Default::default()
        };
        let h = spawn(&spec, sink).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let cancel = CommandSpec {
            program: fake(),
            args: ["cancel", "r-grace", "--json"].map(String::from).to_vec(),
            env,
            ..Default::default()
        };
        h.cancel_with(Some(cancel), Duration::from_secs(20), true);
        let exit = h.wait().unwrap();
        assert_eq!(exit.code, Some(4), "exited through the cancel marker, not a signal");
        assert_eq!(exit.status, RunStatus::Cancelled);
        let items = items.lock().unwrap();
        assert!(items.iter().any(|i| matches!(i, RunnerItem::Event { event }
            if event.kind == EventKind::RunFinished { status: RunStatus::Cancelled, error: None })));
    }
}
