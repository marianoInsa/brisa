//! Herramientas de ejecución (`bash` y `process`) con `env_clear()`, timeout y limpieza de hijos (`RNF-012`).

use super::fs_tools::{truncate_utf8_boundary, MAX_TOOL_OUTPUT_BYTES};
use super::ToolContext;
use crate::platform::resolve_within_workspace;
use crate::security::{
    sanitize_untrusted_text, ActionDecision, Redactor, SubprocessEnv, ToolAction,
};
use crate::tdd::runner::{parse_output, validate_runner_args, RunnerKind, TestRunVerdict};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::watch;

const DEFAULT_BASH_TIMEOUT_MS: u64 = 30_000;

fn build_shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").arg(command);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

pub async fn bash_tool(
    ctx: &ToolContext,
    command: &str,
    timeout_ms: Option<u64>,
    cwd: Option<&str>,
) -> Result<String, String> {
    match ctx.security.evaluate(&ToolAction::ShellCommand { command }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return Err(format!(
                "confirmación requerida para bash ({reason}): {impact}"
            ));
        }
        ActionDecision::Deny { reason } => return Err(format!("bash denegado: {reason}")),
    }

    let work_dir = match cwd {
        Some(rel) => resolve_within_workspace(&ctx.security.workspace_root, Path::new(rel), false)
            .map_err(|e| format!("cwd inválido: {e}"))?,
        None => ctx.security.workspace_root.clone(),
    };

    let mut cmd = build_shell_command(command);
    SubprocessEnv::new().apply_tokio(&mut cmd);
    cmd.current_dir(&work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let timeout = Duration::from_millis(
        timeout_ms
            .unwrap_or(DEFAULT_BASH_TIMEOUT_MS)
            .clamp(100, 300_000),
    );
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("error iniciando bash: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let res = tokio::time::timeout(timeout, async {
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        if let Some(ref mut out) = stdout_pipe {
            let _ = out
                .take(MAX_TOOL_OUTPUT_BYTES as u64 + 1024)
                .read_to_end(&mut out_buf)
                .await;
        }
        if let Some(ref mut err) = stderr_pipe {
            let _ = err
                .take(MAX_TOOL_OUTPUT_BYTES as u64 + 1024)
                .read_to_end(&mut err_buf)
                .await;
        }
        let status = child.wait().await;
        (status, out_buf, err_buf)
    })
    .await;

    let (status, out_buf, err_buf) = match res {
        Ok((Ok(st), out_b, err_b)) => (st, out_b, err_b),
        Ok((Err(e), _, _)) => return Err(format!("error esperando bash: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(format!(
                "bash excedió timeout de {} ms",
                timeout.as_millis()
            ));
        }
    };

    let stdout = String::from_utf8_lossy(&out_buf);
    let stderr = String::from_utf8_lossy(&err_buf);
    let mut combined = format!(
        "exit_code={}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        status.code().unwrap_or(-1),
        stdout,
        stderr
    );
    if combined.len() > MAX_TOOL_OUTPUT_BYTES {
        let end = truncate_utf8_boundary(&combined, MAX_TOOL_OUTPUT_BYTES);
        combined.truncate(end);
        combined.push_str("\n[output truncated at 64 KiB]");
    }

    let redacted = ctx.redactor.redact(&combined);
    let clean = sanitize_untrusted_text(&redacted);
    if status.success() {
        Ok(clean)
    } else {
        Err(clean)
    }
}

struct ManagedJob {
    child: Child,
    logs: Arc<Mutex<String>>,
    finished_code: Option<i32>,
}

/// Resultado de `bash_tool_steerable` bajo redirección inmediata (`DP-010`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BashSteerOutcome {
    Completed(Result<String, String>),
    MovedToBackground { job_id: String },
}

fn spawn_log_drainer<R: AsyncRead + Unpin + Send + 'static>(
    mut reader: R,
    logs: Arc<Mutex<String>>,
    redactor: Redactor,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let chunk =
                sanitize_untrusted_text(&redactor.redact(&String::from_utf8_lossy(&buf[..n])));
            if let Ok(mut guard) = logs.lock() {
                guard.push_str(&chunk);
                if guard.len() > MAX_TOOL_OUTPUT_BYTES {
                    let drop_len = guard.len() - MAX_TOOL_OUTPUT_BYTES;
                    let mut cut = drop_len;
                    while cut < guard.len() && !guard.is_char_boundary(cut) {
                        cut += 1;
                    }
                    guard.drain(..cut);
                }
            }
        }
    })
}

/// Ejecuta `bash` permitiendo mover el proceso a background (`bg-job`) si llega *steering* (`DP-010`).
pub async fn bash_tool_steerable(
    ctx: &ToolContext,
    processes: &Arc<tokio::sync::Mutex<ProcessRegistry>>,
    command: &str,
    timeout_ms: Option<u64>,
    cwd: Option<&str>,
    steer_rx: &mut watch::Receiver<bool>,
) -> BashSteerOutcome {
    if *steer_rx.borrow() {
        return BashSteerOutcome::Completed(Err("[skipped: user steering]".into()));
    }
    match ctx.security.evaluate(&ToolAction::ShellCommand { command }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return BashSteerOutcome::Completed(Err(format!(
                "confirmación requerida para bash ({reason}): {impact}"
            )));
        }
        ActionDecision::Deny { reason } => {
            return BashSteerOutcome::Completed(Err(format!("bash denegado: {reason}")));
        }
    }

    let work_dir = match cwd {
        Some(rel) => {
            match resolve_within_workspace(&ctx.security.workspace_root, Path::new(rel), false) {
                Ok(p) => p,
                Err(e) => return BashSteerOutcome::Completed(Err(format!("cwd inválido: {e}"))),
            }
        }
        None => ctx.security.workspace_root.clone(),
    };

    let mut cmd = build_shell_command(command);
    SubprocessEnv::new().apply_tokio(&mut cmd);
    cmd.current_dir(&work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let timeout = Duration::from_millis(
        timeout_ms
            .unwrap_or(DEFAULT_BASH_TIMEOUT_MS)
            .clamp(100, 300_000),
    );
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return BashSteerOutcome::Completed(Err(format!("error iniciando bash: {e}"))),
    };

    let logs = Arc::new(Mutex::new(String::new()));
    let out_task = child
        .stdout
        .take()
        .map(|s| spawn_log_drainer(s, Arc::clone(&logs), ctx.redactor.clone()));
    let err_task = child
        .stderr
        .take()
        .map(|s| spawn_log_drainer(s, Arc::clone(&logs), ctx.redactor.clone()));

    let sleep = tokio::time::sleep(timeout);
    tokio::pin!(sleep);

    loop {
        tokio::select! {
            biased;
            res = steer_rx.changed() => {
                if res.is_ok() && *steer_rx.borrow() {
                    let mut guard = processes.lock().await;
                    let job_id = guard.adopt_child_with_logs(child, logs);
                    return BashSteerOutcome::MovedToBackground { job_id };
                }
            }
            wait_res = child.wait() => {
                if let Some(t) = out_task {
                    let _ = t.await;
                }
                if let Some(t) = err_task {
                    let _ = t.await;
                }
                match wait_res {
                    Ok(status) => {
                        let body = logs.lock().map(|g| g.clone()).unwrap_or_default();
                        let mut combined = format!(
                            "exit_code={}\n{body}",
                            status.code().unwrap_or(-1)
                        );
                        if combined.len() > MAX_TOOL_OUTPUT_BYTES {
                            let end = truncate_utf8_boundary(&combined, MAX_TOOL_OUTPUT_BYTES);
                            combined.truncate(end);
                            combined.push_str("\n[output truncated at 64 KiB]");
                        }
                        let clean = sanitize_untrusted_text(&ctx.redactor.redact(&combined));
                        return BashSteerOutcome::Completed(if status.success() {
                            Ok(clean)
                        } else {
                            Err(clean)
                        });
                    }
                    Err(e) => {
                        return BashSteerOutcome::Completed(Err(format!("error esperando bash: {e}")));
                    }
                }
            }
            _ = &mut sleep => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return BashSteerOutcome::Completed(Err(format!(
                    "bash excedió timeout de {} ms",
                    timeout.as_millis()
                )));
            }
        }
    }
}

/// Ejecuta `run_tests` con runner estructurado anti-spoofing (`KB-044`, `ADR-011`).
pub async fn run_tests_tool(
    ctx: &ToolContext,
    runner: Option<&str>,
    args: &[String],
    cwd: Option<&str>,
    tdd_ro_dirs: &[PathBuf],
    tdd_rw_dirs: &[PathBuf],
) -> Result<(TestRunVerdict, String), String> {
    validate_runner_args(args)?;

    let work_dir = match cwd {
        Some(rel) => resolve_within_workspace(&ctx.security.workspace_root, Path::new(rel), false)
            .map_err(|e| format!("cwd inválido: {e}"))?,
        None => ctx.security.workspace_root.clone(),
    };

    let kind = detect_runner_kind(runner, &work_dir)?;
    let mut base_cmd: Vec<String> = match kind {
        RunnerKind::Cargo => vec!["cargo".into(), "test".into()],
        RunnerKind::JsTest => {
            if work_dir.join("bun.lock").exists() || work_dir.join("bun.lockb").exists() {
                vec!["bun".into(), "test".into()]
            } else {
                vec!["npm".into(), "test".into(), "--".into()]
            }
        }
        RunnerKind::Pytest => vec!["pytest".into()],
        RunnerKind::GoTest => vec!["go".into(), "test".into(), "./...".into()],
        RunnerKind::Generic => vec!["cargo".into(), "test".into()],
    };
    base_cmd.extend(args.iter().cloned());

    let cmd_preview = base_cmd.join(" ");
    match ctx.security.evaluate(&ToolAction::ShellCommand {
        command: &cmd_preview,
    }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return Err(format!(
                "confirmación requerida para run_tests ({reason}): {impact}"
            ));
        }
        ActionDecision::Deny { reason } => return Err(format!("run_tests denegado: {reason}")),
    }

    let mut cmd = build_sandboxed_or_direct_command(&base_cmd, tdd_ro_dirs, tdd_rw_dirs);
    SubprocessEnv::new().apply_tokio(&mut cmd);
    cmd.current_dir(&work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "run_tests excedió timeout de 120 s".to_string())?
        .map_err(|e| format!("error ejecutando run_tests: {e}"))?;

    let exit_code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let verdict = parse_output(kind, exit_code, &stdout, &stderr);

    let mut raw = format!(
        "runner={kind:?} exit_code={exit_code}\nverdict={verdict:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
    );
    if raw.len() > MAX_TOOL_OUTPUT_BYTES {
        let end = truncate_utf8_boundary(&raw, MAX_TOOL_OUTPUT_BYTES);
        raw.truncate(end);
        raw.push_str("\n[output truncated at 64 KiB]");
    }
    let clean = sanitize_untrusted_text(&ctx.redactor.redact(&raw));
    Ok((verdict, clean))
}

fn detect_runner_kind(explicit: Option<&str>, work_dir: &Path) -> Result<RunnerKind, String> {
    match explicit.unwrap_or("auto") {
        "auto" => {
            if work_dir.join("Cargo.toml").exists() {
                Ok(RunnerKind::Cargo)
            } else if work_dir.join("package.json").exists() {
                Ok(RunnerKind::JsTest)
            } else if work_dir.join("pytest.ini").exists()
                || work_dir.join("pyproject.toml").exists()
            {
                Ok(RunnerKind::Pytest)
            } else if work_dir.join("go.mod").exists() {
                Ok(RunnerKind::GoTest)
            } else {
                Ok(RunnerKind::Generic)
            }
        }
        "cargo" => Ok(RunnerKind::Cargo),
        "js" => Ok(RunnerKind::JsTest),
        "pytest" => Ok(RunnerKind::Pytest),
        "go" => Ok(RunnerKind::GoTest),
        "generic" => Ok(RunnerKind::Generic),
        other => Err(format!("runner desconocido en run_tests: {other}")),
    }
}

fn build_sandboxed_or_direct_command(
    base_cmd: &[String],
    ro_dirs: &[PathBuf],
    rw_dirs: &[PathBuf],
) -> Command {
    #[cfg(target_os = "linux")]
    if !ro_dirs.is_empty()
        && !rw_dirs.is_empty()
        && crate::tdd::sandbox::can_apply_landlock(ro_dirs, rw_dirs)
    {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = Command::new(exe);
            cmd.arg("--internal-tdd-sandbox");
            for ro in ro_dirs {
                cmd.arg("--ro").arg(ro);
            }
            for rw in rw_dirs {
                cmd.arg("--rw").arg(rw);
            }
            cmd.arg("--").args(base_cmd);
            return cmd;
        }
    }
    let _ = (ro_dirs, rw_dirs);
    let mut cmd = Command::new(&base_cmd[0]);
    cmd.args(&base_cmd[1..]);
    cmd
}

/// Registro de procesos en segundo plano con limpieza garantizada en `Drop` (`RNF-012`).
#[derive(Default)]
pub struct ProcessRegistry {
    next_id: u64,
    jobs: BTreeMap<String, ManagedJob>,
}

impl Drop for ProcessRegistry {
    fn drop(&mut self) {
        self.kill_all_sync();
    }
}

impl ProcessRegistry {
    pub fn kill_all_sync(&mut self) {
        for job in self.jobs.values_mut() {
            let _ = job.child.start_kill();
        }
    }

    /// Adopta un `Child` ya iniciado (p. ej. promovido desde `bash` por *steering* `DP-010`).
    pub fn adopt_child_with_logs(&mut self, child: Child, logs: Arc<Mutex<String>>) -> String {
        self.next_id += 1;
        let id = format!("job_{}", self.next_id);
        self.jobs.insert(
            id.clone(),
            ManagedJob {
                child,
                logs,
                finished_code: None,
            },
        );
        id
    }

    pub async fn handle(
        &mut self,
        ctx: &ToolContext,
        action: &str,
        job_id: Option<&str>,
        command: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<String, String> {
        match action {
            "start" => {
                let cmd_str =
                    command.ok_or_else(|| "process start requiere command".to_string())?;
                match ctx
                    .security
                    .evaluate(&ToolAction::ProcessStart { command: cmd_str })
                {
                    ActionDecision::Allow => {}
                    ActionDecision::RequireConfirmation { reason, impact, .. } => {
                        return Err(format!(
                            "confirmación requerida para process start ({reason}): {impact}"
                        ));
                    }
                    ActionDecision::Deny { reason } => {
                        return Err(format!("process start denegado: {reason}"));
                    }
                }
                let work_dir: PathBuf = match cwd {
                    Some(rel) => resolve_within_workspace(
                        &ctx.security.workspace_root,
                        Path::new(rel),
                        false,
                    )
                    .map_err(|e| format!("cwd inválido: {e}"))?,
                    None => ctx.security.workspace_root.clone(),
                };
                let mut cmd = build_shell_command(cmd_str);
                SubprocessEnv::new().apply_tokio(&mut cmd);
                cmd.current_dir(&work_dir)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true);
                let mut child = cmd
                    .spawn()
                    .map_err(|e| format!("no se pudo iniciar proceso: {e}"))?;
                let logs = Arc::new(Mutex::new(String::new()));
                if let Some(mut out) = child.stdout.take() {
                    let logs_c = Arc::clone(&logs);
                    let red = ctx.redactor.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = out.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let chunk = sanitize_untrusted_text(
                                &red.redact(&String::from_utf8_lossy(&buf[..n])),
                            );
                            if let Ok(mut guard) = logs_c.lock() {
                                guard.push_str(&chunk);
                                if guard.len() > MAX_TOOL_OUTPUT_BYTES {
                                    let drop_len = guard.len() - MAX_TOOL_OUTPUT_BYTES;
                                    let mut cut = drop_len;
                                    while cut < guard.len() && !guard.is_char_boundary(cut) {
                                        cut += 1;
                                    }
                                    guard.drain(..cut);
                                }
                            }
                        }
                    });
                }
                if let Some(mut err) = child.stderr.take() {
                    let logs_c = Arc::clone(&logs);
                    let red = ctx.redactor.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = err.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let chunk = sanitize_untrusted_text(
                                &red.redact(&String::from_utf8_lossy(&buf[..n])),
                            );
                            if let Ok(mut guard) = logs_c.lock() {
                                guard.push_str(&chunk);
                                if guard.len() > MAX_TOOL_OUTPUT_BYTES {
                                    let drop_len = guard.len() - MAX_TOOL_OUTPUT_BYTES;
                                    let mut cut = drop_len;
                                    while cut < guard.len() && !guard.is_char_boundary(cut) {
                                        cut += 1;
                                    }
                                    guard.drain(..cut);
                                }
                            }
                        }
                    });
                }

                self.next_id += 1;
                let id = format!("job_{}", self.next_id);
                self.jobs.insert(
                    id.clone(),
                    ManagedJob {
                        child,
                        logs,
                        finished_code: None,
                    },
                );
                Ok(format!("started job_id={id}"))
            }
            "status" => {
                let id = job_id.ok_or_else(|| "process status requiere job_id".to_string())?;
                let job = self
                    .jobs
                    .get_mut(id)
                    .ok_or_else(|| format!("job_id desconocido: {id}"))?;
                if job.finished_code.is_none() {
                    if let Ok(Some(st)) = job.child.try_wait() {
                        job.finished_code = Some(st.code().unwrap_or(-1));
                    }
                }
                match job.finished_code {
                    Some(code) => Ok(format!("job_id={id} status=exited code={code}")),
                    None => Ok(format!("job_id={id} status=running")),
                }
            }
            "logs" => {
                let id = job_id.ok_or_else(|| "process logs requiere job_id".to_string())?;
                let job = self
                    .jobs
                    .get(id)
                    .ok_or_else(|| format!("job_id desconocido: {id}"))?;
                let text = job.logs.lock().map(|g| g.clone()).unwrap_or_default();
                Ok(sanitize_untrusted_text(&ctx.redactor.redact(&text)))
            }
            "kill" => {
                match ctx
                    .security
                    .evaluate(&ToolAction::ProcessControl { action: "kill" })
                {
                    ActionDecision::Allow => {}
                    ActionDecision::RequireConfirmation { reason, impact, .. } => {
                        return Err(format!("confirmación requerida ({reason}): {impact}"));
                    }
                    ActionDecision::Deny { reason } => return Err(reason),
                }
                let id = job_id.ok_or_else(|| "process kill requiere job_id".to_string())?;
                let job = self
                    .jobs
                    .get_mut(id)
                    .ok_or_else(|| format!("job_id desconocido: {id}"))?;
                let _ = job.child.kill().await;
                if let Ok(st) = job.child.wait().await {
                    job.finished_code = Some(st.code().unwrap_or(-1));
                }
                Ok(format!("job_id={id} status=killed"))
            }
            other => Err(format!("acción de process desconocida: {other}")),
        }
    }
}
