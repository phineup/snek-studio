// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! Compute targets. Every target runs the local `snek-tune` CLI (`--target <kind>` for remote
//! kinds, as in the suite contract); targets differ in health checks and in the secrets they pass
//! to the CLI through environment variables.

use crate::hardware;
use crate::runner::{self, CommandSpec, RunHandle, Sink};
use crate::secrets::{account, SecretStore};
use crate::store::{now_ms, ConnectionRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Local,
    Ssh,
    Modal,
    Runpod,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind, String> {
        match s {
            "local" => Ok(Kind::Local),
            "ssh" => Ok(Kind::Ssh),
            "modal" => Ok(Kind::Modal),
            "runpod" => Ok(Kind::Runpod),
            _ => Err(format!("unknown connection kind `{s}`")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Local => "local",
            Kind::Ssh => "ssh",
            Kind::Modal => "modal",
            Kind::Runpod => "runpod",
        }
    }
    /// Secret fields kept in the keychain, never in SQLite.
    pub fn secret_fields(self) -> &'static [&'static str] {
        match self {
            Kind::Local | Kind::Ssh => &[],
            Kind::Modal => &["token_id", "token_secret"],
            Kind::Runpod => &["api_key"],
        }
    }
    /// Non-secret config fields stored as metadata. They match the job contract's
    /// `target.<kind>` fields; `identity_file` is the contract's `identity`.
    pub fn config_fields(self) -> &'static [&'static str] {
        match self {
            Kind::Local => &[],
            Kind::Ssh => &["host", "user", "port", "workdir", "python", "identity_file"],
            Kind::Modal => &["gpu", "app", "timeout_minutes"],
            Kind::Runpod => &["gpu_type", "cloud", "volume_gb"],
        }
    }
    /// Environment variable that carries each secret to the CLI.
    pub fn secret_env(self, field: &str) -> Option<&'static str> {
        match (self, field) {
            (Kind::Modal, "token_id") => Some("MODAL_TOKEN_ID"),
            (Kind::Modal, "token_secret") => Some("MODAL_TOKEN_SECRET"),
            (Kind::Runpod, "api_key") => Some("RUNPOD_API_KEY"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    Ok,
    Warning,
    Error,
    NotConfigured,
}

#[derive(Debug, Clone, Serialize)]
pub struct Health {
    pub state: HealthState,
    pub message: String,
    pub details: Vec<String>,
    pub checked_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<hardware::LocalInfo>,
}

impl Health {
    fn new(state: HealthState, message: impl Into<String>) -> Self {
        Health { state, message: message.into(), details: Vec::new(), checked_at: now_ms(), local: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Validate,
    Plan,
    Run,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Validate => "validate",
            Mode::Plan => "plan",
            Mode::Run => "run",
        }
    }
}

/// The `snek-tune` program to run: the Settings value, else `$SNEK_TUNE_BIN`, else `snek-tune`.
pub fn resolve_cli(setting: Option<&str>) -> PathBuf {
    if let Some(s) = setting.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(s);
    }
    if let Ok(s) = std::env::var("SNEK_TUNE_BIN") {
        if !s.trim().is_empty() {
            return PathBuf::from(s.trim());
        }
    }
    PathBuf::from("snek-tune")
}

/// Runs a command with a time limit and returns its output.
pub fn run_with_timeout(cmd: &mut Command, limit: Duration, stdin: Option<&str>) -> Result<Output, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(input.as_bytes());
    }
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_end(&mut stdout);
                }
                if let Some(mut o) = child.stderr.take() {
                    let _ = o.read_to_end(&mut stderr);
                }
                return Ok(Output { status, stdout, stderr });
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {}s", limit.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

/// Checks the CLI answers `--version`.
pub fn cli_version(cli: &Path) -> Result<String, String> {
    let out = run_with_timeout(Command::new(cli).arg("--version"), Duration::from_secs(10), None)
        .map_err(|e| format!("`{}` could not run: {e}", cli.display()))?;
    if !out.status.success() {
        return Err(format!("`{} --version` exited with {}", cli.display(), out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub trait Target: Send + Sync {
    fn kind(&self) -> Kind;
    fn health(&self) -> Health;
    /// The CLI command for a job. Secrets are added as environment variables.
    /// The target kind comes from the job's `target` block (the app writes it from the
    /// connection), so no `--target` flag is passed. The caller sets the working directory.
    fn command(&self, mode: Mode, job_path: &Path) -> Result<CommandSpec, String>;
    fn launch(&self, mode: Mode, job_path: &Path, sink: Sink) -> Result<RunHandle, String> {
        runner::spawn(&self.command(mode, job_path)?, sink)
    }
}

/// `snek-tune <args...>` with the app marker in the environment. Registry commands (`status`,
/// `logs`, `cancel`) and `merge`/`push` run on this machine whatever the run's target is: the
/// run registry is local in the contract.
pub fn cli_command(cli: &Path, args: &[&str]) -> CommandSpec {
    CommandSpec {
        program: cli.to_path_buf(),
        args: args.iter().map(|s| s.to_string()).collect(),
        env: vec![("SNEK_STUDIO".into(), "1".into())],
        cwd: None,
    }
}

fn base_command(cli: &Path, mode: Mode, job_path: &Path) -> CommandSpec {
    let job = job_path.display().to_string();
    cli_command(cli, &[mode.as_str(), &job, "--json"])
}

pub struct LocalTarget {
    pub cli: PathBuf,
    pub data_dir: PathBuf,
}

impl Target for LocalTarget {
    fn kind(&self) -> Kind {
        Kind::Local
    }

    fn health(&self) -> Health {
        let info = hardware::detect(&self.data_dir);
        let mut h = match cli_version(&self.cli) {
            Ok(v) => {
                let mut h = Health::new(HealthState::Ok, format!("Ready: {v}"));
                h.details.push(format!("snek-tune: {}", self.cli.display()));
                h
            }
            Err(e) => Health::new(
                HealthState::Warning,
                format!("Hardware detected, but snek-tune is not available ({e}). Set its path in Settings."),
            ),
        };
        if !info.warnings.is_empty() && h.state == HealthState::Ok {
            h.state = HealthState::Warning;
        }
        h.details.extend(info.warnings.iter().cloned());
        h.local = Some(info);
        h
    }

    fn command(&self, mode: Mode, job_path: &Path) -> Result<CommandSpec, String> {
        Ok(base_command(&self.cli, mode, job_path))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: String,
    pub workdir: String,
    pub python: String,
}

/// Quotes a word for a POSIX shell.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

impl SshConfig {
    pub fn from_value(v: &Value) -> SshConfig {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let port = match v.get("port") {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(22) as u16,
            Some(Value::String(s)) => s.trim().parse().unwrap_or(22),
            _ => 22,
        };
        SshConfig {
            host: s("host"),
            port,
            user: s("user"),
            identity_file: s("identity_file"),
            workdir: s("workdir"),
            python: s("python"),
        }
    }

    /// Remote shell command that reports the suite version or what is missing, and
    /// `workdir-missing` when the configured workdir does not exist.
    pub fn probe_command(&self) -> String {
        // Without a python setting snek-tune syncs itself and runs with uv, so the host needs only
        // Python or uv. The setting is a command (`uv run python`), so it is not quoted.
        let suite = if self.python.is_empty() {
            "{ command -v uv || command -v python3; } >/dev/null || echo python-missing".to_string()
        } else {
            format!("{} -m snek_tune --version 2>/dev/null || echo snek-tune-missing", self.python)
        };
        let suite = format!("{suite}; command -v rsync >/dev/null || echo rsync-missing");
        if self.workdir.is_empty() {
            suite
        } else {
            // `~` must stay unquoted to expand on the remote side.
            let wd = match self.workdir.strip_prefix("~/") {
                Some(rest) => format!("~/{}", sh_quote(rest)),
                None => sh_quote(&self.workdir),
            };
            format!("{suite}; test -d {wd} || echo workdir-missing")
        }
    }

    /// `ssh` arguments for a non-interactive check: never prompts, fails fast.
    pub fn ssh_args(&self, remote_cmd: &str) -> Vec<String> {
        let mut a: Vec<String> = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=5", "-o", "StrictHostKeyChecking=accept-new"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        a.push("-p".into());
        a.push(self.port.to_string());
        if !self.identity_file.is_empty() {
            a.push("-i".into());
            a.push(self.identity_file.clone());
        }
        a.push(if self.user.is_empty() { self.host.clone() } else { format!("{}@{}", self.user, self.host) });
        a.push(remote_cmd.into());
        a
    }
}

pub struct SshTarget {
    pub cli: PathBuf,
    pub config: SshConfig,
}

impl Target for SshTarget {
    fn kind(&self) -> Kind {
        Kind::Ssh
    }

    fn health(&self) -> Health {
        let c = &self.config;
        if c.host.is_empty() {
            return Health::new(HealthState::NotConfigured, "Not configured: set a host.");
        }
        let addr = match (c.host.as_str(), c.port).to_socket_addrs().map(|mut a| a.next()) {
            Ok(Some(a)) => a,
            Ok(None) | Err(_) => {
                return Health::new(HealthState::Error, format!("Cannot resolve host `{}`.", c.host))
            }
        };
        if let Err(e) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
            return Health::new(HealthState::Error, format!("Port {} on {} is not reachable: {e}", c.port, c.host));
        }
        let mut h = Health::new(HealthState::Ok, "");
        h.details.push(format!("TCP {}:{} reachable", c.host, c.port));
        let args = c.ssh_args(&c.probe_command());
        match run_with_timeout(Command::new("ssh").args(&args), Duration::from_secs(15), None) {
            Err(e) => {
                h.state = HealthState::Error;
                h.message = format!("ssh could not run: {e}");
            }
            Ok(out) if !out.status.success() => {
                h.state = HealthState::Error;
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                h.message = format!("SSH login failed (key or agent needed; no password prompts): {err}");
            }
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let mut problems = Vec::new();
                if text.contains("rsync-missing") {
                    problems.push("rsync is not installed on the host".to_string());
                }
                if text.contains("python-missing") {
                    problems.push("the host has neither uv nor python3".to_string());
                }
                if text.contains("snek-tune-missing") {
                    problems.push(format!("`{} -m snek_tune` does not run on the host", c.python));
                } else if let Some(v) = text.lines().find(|l| l.contains("snek-tune")) {
                    h.details.push(format!("remote {}", v.trim()));
                }
                if text.contains("workdir-missing") {
                    problems.push(format!("workdir `{}` does not exist (snek-tune can create it)", c.workdir));
                }
                if problems.is_empty() {
                    h.message = "SSH login works.".into();
                } else {
                    h.state = HealthState::Warning;
                    h.message = format!("SSH login works; {}.", problems.join("; "));
                }
            }
        }
        h
    }

    fn command(&self, mode: Mode, job_path: &Path) -> Result<CommandSpec, String> {
        if self.config.host.is_empty() {
            return Err("SSH connection is not configured (no host).".into());
        }
        Ok(base_command(&self.cli, mode, job_path))
    }
}

/// Modal or RunPod: the local CLI talks to the provider with keys from the keychain.
pub struct ProviderTarget<'a> {
    pub kind: Kind,
    pub cli: PathBuf,
    pub connection_id: String,
    pub secrets: &'a dyn SecretStore,
}

impl ProviderTarget<'_> {
    fn secret(&self, field: &str) -> Result<Option<String>, String> {
        self.secrets.get(&account(&self.connection_id, field))
    }

    fn missing_secrets(&self) -> Result<Vec<&'static str>, String> {
        let mut missing = Vec::new();
        for f in self.kind.secret_fields() {
            if self.secret(f)?.map_or(true, |v| v.is_empty()) {
                missing.push(*f);
            }
        }
        Ok(missing)
    }
}

/// Parses the RunPod GraphQL answer to `query { myself { id } }`.
pub fn parse_runpod_myself(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| format!("unexpected answer: {}", body.chars().take(200).collect::<String>()))?;
    if let Some(id) = v.pointer("/data/myself/id").and_then(Value::as_str) {
        return Ok(id.to_string());
    }
    if let Some(msg) = v.pointer("/errors/0/message").and_then(Value::as_str) {
        return Err(msg.to_string());
    }
    Err("answer has no account id".into())
}

fn runpod_check(api_key: &str) -> Result<String, String> {
    // The key goes to curl through stdin (`-K -`), so it never shows in the process list.
    let config = format!(
        "header = \"Authorization: Bearer {}\"\nheader = \"Content-Type: application/json\"\n",
        api_key.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let out = run_with_timeout(
        Command::new("curl").args([
            "-sS",
            "--max-time",
            "10",
            "-K",
            "-",
            "-d",
            r#"{"query":"query { myself { id } }"}"#,
            "https://api.runpod.io/graphql",
        ]),
        Duration::from_secs(15),
        Some(&config),
    )?;
    if !out.status.success() {
        return Err(format!("curl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    parse_runpod_myself(&String::from_utf8_lossy(&out.stdout))
}

impl Target for ProviderTarget<'_> {
    fn kind(&self) -> Kind {
        self.kind
    }

    fn health(&self) -> Health {
        let missing = match self.missing_secrets() {
            Ok(m) => m,
            Err(e) => return Health::new(HealthState::Error, e),
        };
        if !missing.is_empty() {
            return Health::new(
                HealthState::NotConfigured,
                format!("Not configured: missing {} (stored in the OS keychain).", missing.join(", ")),
            );
        }
        match self.kind {
            Kind::Runpod => {
                let key = self.secret("api_key").ok().flatten().unwrap_or_default();
                match runpod_check(&key) {
                    Ok(id) => {
                        let mut h = Health::new(HealthState::Ok, "RunPod API key works.");
                        h.details.push(format!("account: {id}"));
                        h
                    }
                    Err(e) => Health::new(HealthState::Error, format!("RunPod API check failed: {e}")),
                }
            }
            _ => {
                let mut h = Health::new(
                    HealthState::Warning,
                    "Token stored in the keychain; snek-tune checks it with Modal at launch.",
                );
                if let Err(e) = cli_version(&self.cli) {
                    h.details.push(e);
                }
                h
            }
        }
    }

    fn command(&self, mode: Mode, job_path: &Path) -> Result<CommandSpec, String> {
        let missing = self.missing_secrets()?;
        if !missing.is_empty() {
            return Err(format!("{} connection is missing {}", self.kind.as_str(), missing.join(", ")));
        }
        let mut spec = base_command(&self.cli, mode, job_path);
        for f in self.kind.secret_fields() {
            if let (Some(env), Some(v)) = (self.kind.secret_env(f), self.secret(f)?) {
                spec.env.push((env.into(), v));
            }
        }
        Ok(spec)
    }
}

/// Builds the target for a stored connection (or the implicit local one when `None`).
pub fn for_connection<'a>(
    conn: Option<&ConnectionRecord>,
    cli: PathBuf,
    data_dir: PathBuf,
    secrets: &'a dyn SecretStore,
) -> Result<Box<dyn Target + 'a>, String> {
    let Some(c) = conn else {
        return Ok(Box::new(LocalTarget { cli, data_dir }));
    };
    Ok(match Kind::parse(&c.kind)? {
        Kind::Local => Box::new(LocalTarget { cli, data_dir }),
        Kind::Ssh => Box::new(SshTarget { cli, config: SshConfig::from_value(&c.config) }),
        k @ (Kind::Modal | Kind::Runpod) => {
            Box::new(ProviderTarget { kind: k, cli, connection_id: c.id.clone(), secrets })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecrets;
    use serde_json::json;

    fn rec(kind: &str, config: Value) -> ConnectionRecord {
        ConnectionRecord {
            id: "c1".into(),
            kind: kind.into(),
            name: "n".into(),
            config,
            secret_keys: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }

    fn fake() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/fake-snek-tune")
    }

    #[test]
    fn resolves_cli_from_setting_first() {
        assert_eq!(resolve_cli(Some("/x/snek-tune")), PathBuf::from("/x/snek-tune"));
        let p = resolve_cli(Some("  "));
        assert!(p == PathBuf::from("snek-tune") || std::env::var("SNEK_TUNE_BIN").is_ok());
    }

    #[test]
    fn local_command_line() {
        let t = LocalTarget { cli: "/bin/snek-tune".into(), data_dir: "/tmp".into() };
        let spec = t.command(Mode::Plan, Path::new("/jobs/a.yaml")).unwrap();
        assert_eq!(spec.args, ["plan", "/jobs/a.yaml", "--json"]);
        let spec = t.command(Mode::Run, Path::new("/jobs/a.yaml")).unwrap();
        assert_eq!(spec.args, ["run", "/jobs/a.yaml", "--json"]);
        assert_eq!(spec.cwd, None);
        assert_eq!(cli_command(Path::new("/bin/snek-tune"), &["cancel", "r1", "--json"]).args, ["cancel", "r1", "--json"]);
    }

    #[test]
    fn provider_passes_secrets_as_env_only() {
        let secrets = MemorySecrets::default();
        let t = ProviderTarget { kind: Kind::Runpod, cli: "snek-tune".into(), connection_id: "c1".into(), secrets: &secrets };
        assert!(t.command(Mode::Run, Path::new("/j.yaml")).is_err());
        assert_eq!(t.health().state, HealthState::NotConfigured);
        secrets.set(&account("c1", "api_key"), "rp_secret").unwrap();
        let spec = t.command(Mode::Run, Path::new("/j.yaml")).unwrap();
        assert_eq!(spec.args, ["run", "/j.yaml", "--json"]);
        assert!(spec.env.contains(&("RUNPOD_API_KEY".into(), "rp_secret".into())));
        assert!(!spec.args.iter().any(|a| a.contains("rp_secret")));
    }

    #[test]
    fn modal_needs_both_tokens() {
        let secrets = MemorySecrets::default();
        secrets.set(&account("c1", "token_id"), "ak-1").unwrap();
        let t = ProviderTarget { kind: Kind::Modal, cli: fake(), connection_id: "c1".into(), secrets: &secrets };
        let h = t.health();
        assert_eq!(h.state, HealthState::NotConfigured);
        assert!(h.message.contains("token_secret"));
        secrets.set(&account("c1", "token_secret"), "as-1").unwrap();
        assert_eq!(t.health().state, HealthState::Warning);
    }

    #[test]
    fn ssh_config_and_health_without_host() {
        let c = SshConfig::from_value(&json!({"host": "gpu.lan", "port": "2222", "user": "me", "identity_file": "~/.ssh/id"}));
        assert_eq!(c.port, 2222);
        let a = c.ssh_args("true");
        assert!(a.contains(&"BatchMode=yes".to_string()));
        assert_eq!(&a[a.len() - 2..], ["me@gpu.lan", "true"]);
        assert_eq!(
            c.probe_command(),
            "{ command -v uv || command -v python3; } >/dev/null || echo python-missing; command -v rsync >/dev/null || echo rsync-missing"
        );
        let c = SshConfig::from_value(&json!({"host": "h", "python": "uv run python", "workdir": "~/snek's"}));
        assert_eq!(
            c.probe_command(),
            r"uv run python -m snek_tune --version 2>/dev/null || echo snek-tune-missing; command -v rsync >/dev/null || echo rsync-missing; test -d ~/'snek'\''s' || echo workdir-missing"
        );
        let t = SshTarget { cli: "snek-tune".into(), config: SshConfig::from_value(&json!({})) };
        assert_eq!(t.config.port, 22);
        assert_eq!(t.health().state, HealthState::NotConfigured);
        assert!(t.command(Mode::Run, Path::new("/j.yaml")).is_err());
    }

    #[test]
    fn ssh_unreachable_port_is_error() {
        // Port 1 on localhost is closed on any normal machine.
        let t = SshTarget { cli: "snek-tune".into(), config: SshConfig::from_value(&json!({"host": "127.0.0.1", "port": 1})) };
        assert_eq!(t.health().state, HealthState::Error);
    }

    #[test]
    fn runpod_answer_parsing() {
        assert_eq!(parse_runpod_myself(r#"{"data":{"myself":{"id":"u1"}}}"#).unwrap(), "u1");
        assert_eq!(parse_runpod_myself(r#"{"errors":[{"message":"Unauthorized"}]}"#).unwrap_err(), "Unauthorized");
        assert!(parse_runpod_myself("<html>").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn local_health_with_fake_cli() {
        let t = LocalTarget { cli: fake(), data_dir: std::env::temp_dir() };
        let h = t.health();
        assert!(matches!(h.state, HealthState::Ok | HealthState::Warning));
        assert!(h.local.is_some());
        let t = LocalTarget { cli: "/nonexistent/snek-tune".into(), data_dir: std::env::temp_dir() };
        let h = t.health();
        assert_eq!(h.state, HealthState::Warning);
        assert!(h.message.contains("not available"));
    }

    #[test]
    fn builds_targets_from_records() {
        let s = MemorySecrets::default();
        let t = for_connection(None, "snek-tune".into(), "/tmp".into(), &s).unwrap();
        assert_eq!(t.kind(), Kind::Local);
        let r = rec("modal", json!({}));
        assert_eq!(for_connection(Some(&r), "x".into(), "/tmp".into(), &s).unwrap().kind(), Kind::Modal);
        assert!(for_connection(Some(&rec("vast", json!({}))), "x".into(), "/tmp".into(), &s).is_err());
    }
}
