//! Herramientas de ejecución (`bash` y `process`) con `env_clear()`, timeout y limpieza de hijos (`RNF-012`).

use super::fs_tools::{truncate_utf8_boundary, MAX_TOOL_OUTPUT_BYTES};
use super::ToolContext;
use crate::platform::resolve_within_workspace;
use crate::security::{sanitize_untrusted_text, ActionDecision, SubprocessEnv, ToolAction};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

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
                Ok(text)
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
