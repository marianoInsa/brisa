//! Ejecutor de lotes con concurrencia paralela determinista para lecturas (`OPT-012`).

use super::exec_tools::{bash_tool, ProcessRegistry};
use super::fs_tools::{edit_file_tool, read_file_tool, write_file_tool};
use super::ToolContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolInvocation {
    pub id: String,
    pub name: String,
    pub input: Value,
}

impl ToolInvocation {
    /// Determina si la invocación es puramente de lectura y paralelizable bajo `OPT-012`.
    pub fn is_read_only(&self) -> bool {
        match self.name.as_str() {
            "read_file" => true,
            "process" => matches!(
                self.input.get("action").and_then(Value::as_str),
                Some("status" | "logs")
            ),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolExecutionResult {
    pub tool_use_id: String,
    pub name: String,
    pub content: String,
    pub is_error: bool,
    pub duration_ms: u64,
}

#[derive(Clone)]
pub struct ToolExecutor {
    pub ctx: Arc<ToolContext>,
    pub processes: Arc<Mutex<ProcessRegistry>>,
}

impl ToolExecutor {
    pub fn new(ctx: ToolContext) -> Self {
        Self {
            ctx: Arc::new(ctx),
            processes: Arc::new(Mutex::new(ProcessRegistry::default())),
        }
    }

    pub async fn shutdown(&self) {
        let mut guard = self.processes.lock().await;
        guard.kill_all_sync();
    }

    /// Ejecuta un lote agrupando rachas `read_only` en paralelo y serializando mutaciones (`OPT-012`).
    pub async fn execute_batch(&self, invocations: &[ToolInvocation]) -> Vec<ToolExecutionResult> {
        let mut results: Vec<Option<ToolExecutionResult>> = vec![None; invocations.len()];
        let mut idx = 0usize;

        while idx < invocations.len() {
            if invocations[idx].is_read_only() {
                let start = idx;
                while idx < invocations.len() && invocations[idx].is_read_only() {
                    idx += 1;
                }
                let mut join_set = JoinSet::new();
                for (pos, inv) in invocations[start..idx].iter().enumerate() {
                    let abs_idx = start + pos;
                    let exec = self.clone();
                    let inv_c = inv.clone();
                    join_set.spawn(async move { (abs_idx, exec.execute_one(&inv_c).await) });
                }
                while let Some(joined) = join_set.join_next().await {
                    if let Ok((abs_idx, res)) = joined {
                        results[abs_idx] = Some(res);
                    }
                }
            } else {
                let res = self.execute_one(&invocations[idx]).await;
                results[idx] = Some(res);
                idx += 1;
            }
        }

        results
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.unwrap_or_else(|| ToolExecutionResult {
                    tool_use_id: invocations[i].id.clone(),
                    name: invocations[i].name.clone(),
                    content: "error interno: tarea cancelada".into(),
                    is_error: true,
                    duration_ms: 0,
                })
            })
            .collect()
    }

    pub async fn execute_one(&self, inv: &ToolInvocation) -> ToolExecutionResult {
        let t0 = Instant::now();
        let outcome = match inv.name.as_str() {
            "read_file" => {
                let ctx = Arc::clone(&self.ctx);
                let input = inv.input.clone();
                let path = input
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let start_line = input
                    .get("start_line")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize);
                let end_line = input
                    .get("end_line")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize);
                tokio::task::spawn_blocking(move || {
                    read_file_tool(&ctx, &path, start_line, end_line)
                })
                .await
                .unwrap_or_else(|e| Err(format!("panic en read_file: {e}")))
            }
            "write_file" => {
                let Some(path) = inv.input.get("path").and_then(Value::as_str) else {
                    return err_result(inv, t0, "write_file requiere 'path'".into());
                };
                let Some(content) = inv.input.get("content").and_then(Value::as_str) else {
                    return err_result(inv, t0, "write_file requiere 'content'".into());
                };
                write_file_tool(&self.ctx, path, content)
            }
            "edit_file" => {
                let Some(path) = inv.input.get("path").and_then(Value::as_str) else {
                    return err_result(inv, t0, "edit_file requiere 'path'".into());
                };
                let old_text = inv.input.get("old_text").and_then(Value::as_str);
                let new_text = inv.input.get("new_text").and_then(Value::as_str);
                let patch = inv.input.get("patch").and_then(Value::as_str);
                edit_file_tool(&self.ctx, path, old_text, new_text, patch)
            }
            "bash" => {
                let Some(command) = inv.input.get("command").and_then(Value::as_str) else {
                    return err_result(inv, t0, "bash requiere 'command'".into());
                };
                let timeout_ms = inv.input.get("timeout_ms").and_then(Value::as_u64);
                let cwd = inv.input.get("cwd").and_then(Value::as_str);
                bash_tool(&self.ctx, command, timeout_ms, cwd).await
            }
            "process" => {
                let Some(action) = inv.input.get("action").and_then(Value::as_str) else {
                    return err_result(inv, t0, "process requiere 'action'".into());
                };
                let job_id = inv.input.get("job_id").and_then(Value::as_str);
                let command = inv.input.get("command").and_then(Value::as_str);
                let cwd = inv.input.get("cwd").and_then(Value::as_str);
                let mut guard = self.processes.lock().await;
                guard.handle(&self.ctx, action, job_id, command, cwd).await
            }
            other => Err(format!("herramienta desconocida: {other}")),
        };

        let duration_ms = t0.elapsed().as_millis() as u64;
        match outcome {
            Ok(content) => ToolExecutionResult {
                tool_use_id: inv.id.clone(),
                name: inv.name.clone(),
                content,
                is_error: false,
                duration_ms,
            },
            Err(content) => ToolExecutionResult {
                tool_use_id: inv.id.clone(),
                name: inv.name.clone(),
                content,
                is_error: true,
                duration_ms,
            },
        }
    }
}

fn err_result(inv: &ToolInvocation, t0: Instant, msg: String) -> ToolExecutionResult {
    ToolExecutionResult {
        tool_use_id: inv.id.clone(),
        name: inv.name.clone(),
        content: msg,
        is_error: true,
        duration_ms: t0.elapsed().as_millis() as u64,
    }
}
