//! Checklist vivo obligatorio de progreso (`KB-046`, `RF-041`, `CA-018`).

use crate::security::shell_ast::{tokenize_shell_public, ShellToken};
use crate::security::{Redactor, WriteGatePolicy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, RwLock};

pub const MAX_PROGRESS_STEPS: usize = 20;
pub const MAX_STEP_TITLE_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    InProgress,
    Done,
    Blocked,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressStep {
    pub id: String,
    pub title: String,
    pub status: StepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProgressSummary {
    pub revision: u64,
    pub total: usize,
    pub done: usize,
    pub in_progress: usize,
    pub blocked: usize,
    pub skipped: usize,
    pub progress_pct: u8,
    pub active_title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressEnforcementMode {
    #[default]
    Advisory,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressChecklist {
    pub steps: Vec<ProgressStep>,
    pub revision: u64,
    pub max_in_progress: usize,
    pub enforcement: ProgressEnforcementMode,
}

impl Default for ProgressChecklist {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            revision: 0,
            max_in_progress: 1,
            enforcement: ProgressEnforcementMode::Advisory,
        }
    }
}

impl ProgressChecklist {
    pub fn new(enforcement: ProgressEnforcementMode, max_in_progress: usize) -> Self {
        Self {
            steps: Vec::new(),
            revision: 0,
            max_in_progress: max_in_progress.max(1),
            enforcement,
        }
    }

    pub fn replace_steps(
        &mut self,
        mut steps: Vec<ProgressStep>,
    ) -> Result<ProgressSummary, String> {
        if steps.len() > MAX_PROGRESS_STEPS {
            return Err(format!(
                "update_steps permite máximo {MAX_PROGRESS_STEPS} pasos (recibidos {})",
                steps.len()
            ));
        }
        let mut seen_ids = BTreeSet::new();
        let mut in_progress_count = 0usize;

        for (idx, step) in steps.iter_mut().enumerate() {
            if step.id.trim().is_empty() {
                step.id = format!("s{}", idx + 1);
            } else {
                step.id = step.id.trim().to_string();
            }
            if !seen_ids.insert(step.id.clone()) {
                return Err(format!(
                    "id de paso duplicado en update_steps: '{}'",
                    step.id
                ));
            }
            let title = step.title.trim();
            if title.is_empty() {
                return Err(format!("título vacío en paso '{}'", step.id));
            }
            if title.chars().count() > MAX_STEP_TITLE_CHARS {
                return Err(format!(
                    "título de paso '{}' excede {MAX_STEP_TITLE_CHARS} caracteres",
                    step.id
                ));
            }
            step.title = title.to_string();
            if step.status == StepStatus::InProgress {
                in_progress_count += 1;
            }
        }

        if in_progress_count > self.max_in_progress {
            return Err(format!(
                "update_steps permite máximo {} paso(s) 'in_progress' simultáneo(s) (recibidos {in_progress_count})",
                self.max_in_progress
            ));
        }

        self.steps = steps;
        self.revision = self.revision.saturating_add(1);
        Ok(self.summary())
    }

    pub fn parse_tool_input(input: &Value) -> Result<Vec<ProgressStep>, String> {
        let raw_steps = input
            .get("steps")
            .and_then(Value::as_array)
            .ok_or_else(|| "update_steps requiere array 'steps'".to_string())?;
        let mut out = Vec::with_capacity(raw_steps.len());
        for (idx, item) in raw_steps.iter().enumerate() {
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("paso #{} requiere 'title'", idx + 1))?;
            let status_raw = item
                .get("status")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("paso #{} requiere 'status'", idx + 1))?;
            let status = match status_raw {
                "pending" => StepStatus::Pending,
                "in_progress" => StepStatus::InProgress,
                "done" => StepStatus::Done,
                "blocked" => StepStatus::Blocked,
                "skipped" => StepStatus::Skipped,
                other => {
                    return Err(format!(
                        "status inválido '{other}' (usa pending|in_progress|done|blocked|skipped)"
                    ))
                }
            };
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let note = item
                .get("note")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            out.push(ProgressStep {
                id,
                title: title.to_string(),
                status,
                note,
            });
        }
        Ok(out)
    }

    pub fn summary(&self) -> ProgressSummary {
        let total = self.steps.len();
        let mut done = 0usize;
        let mut in_progress = 0usize;
        let mut blocked = 0usize;
        let mut skipped = 0usize;
        let mut active_title = None;

        for s in &self.steps {
            match s.status {
                StepStatus::Done => done += 1,
                StepStatus::InProgress => {
                    in_progress += 1;
                    if active_title.is_none() {
                        active_title = Some(s.title.clone());
                    }
                }
                StepStatus::Blocked => blocked += 1,
                StepStatus::Skipped => skipped += 1,
                StepStatus::Pending => {}
            }
        }

        let completed = done + skipped;
        let progress_pct = (completed * 100).checked_div(total).unwrap_or(0).min(100) as u8;

        ProgressSummary {
            revision: self.revision,
            total,
            done,
            in_progress,
            blocked,
            skipped,
            progress_pct,
            active_title,
        }
    }

    pub fn has_active_step(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.status == StepStatus::InProgress)
    }

    pub fn unresolved_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.status, StepStatus::Pending | StepStatus::InProgress))
            .count()
    }

    /// Genera una nota de control del harness (`OPT-015`) exigiendo cerrar pasos pendientes antes de `EndTurn`.
    pub fn format_end_turn_nudge(&self, nonce_hex: &str) -> String {
        let unresolved = self.unresolved_count();
        format!(
            "[brisa_harness_ctrl_{nonce_hex}] [PROGRESS_CHECK] Quedan {unresolved} paso(s) en estado pending/in_progress. Antes de entregar tu respuesta final, llama a `update_steps` para marcar cada paso como `done`, `blocked` o `skipped`."
        )
    }
}

/// Estado compartido seguro entre hilos para el checklist vivo.
#[derive(Clone, Default)]
pub struct SharedProgressTracker {
    inner: Arc<RwLock<ProgressChecklist>>,
}

impl SharedProgressTracker {
    pub fn new(enforcement: ProgressEnforcementMode, max_in_progress: usize) -> Self {
        Self {
            inner: Arc::new(RwLock::new(ProgressChecklist::new(
                enforcement,
                max_in_progress,
            ))),
        }
    }

    pub fn set_enforcement(&self, mode: ProgressEnforcementMode) {
        if let Ok(mut guard) = self.inner.write() {
            guard.enforcement = mode;
        }
    }

    pub fn enforcement(&self) -> ProgressEnforcementMode {
        self.inner
            .read()
            .map(|g| g.enforcement)
            .unwrap_or(ProgressEnforcementMode::Advisory)
    }

    pub fn apply_input(
        &self,
        input: &Value,
        redactor: &Redactor,
    ) -> Result<(ProgressSummary, Vec<ProgressStep>), String> {
        let mut steps = ProgressChecklist::parse_tool_input(input)?;
        for step in &mut steps {
            step.id = redactor.redact(&step.id);
            step.title = redactor.redact(&step.title);
            if let Some(ref n) = step.note {
                step.note = Some(redactor.redact(n));
            }
        }
        let mut guard = self
            .inner
            .write()
            .map_err(|_| "estado de progreso bloqueado".to_string())?;
        let summary = guard.replace_steps(steps)?;
        Ok((summary, guard.steps.clone()))
    }

    pub fn snapshot(&self) -> ProgressChecklist {
        self.inner.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn summary(&self) -> ProgressSummary {
        self.inner.read().map(|g| g.summary()).unwrap_or_default()
    }

    pub fn unresolved_count(&self) -> usize {
        self.inner.read().map(|g| g.unresolved_count()).unwrap_or(0)
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write() {
            let _ = guard.replace_steps(Vec::new());
        }
    }
}

const MUTATING_CMDS: &[&str] = &[
    "rm", "mv", "cp", "sed", "tee", "truncate", "chmod", "chown", "touch", "mkdir", "rmdir", "ln",
    "install", "dd", "patch", "rsync",
];

const INTERPRETER_CMDS: &[&str] = &[
    "python",
    "python3",
    "node",
    "perl",
    "ruby",
    "sh",
    "bash",
    "zsh",
    "dash",
    "powershell",
    "pwsh",
    "cmd",
    "eval",
    "exec",
    "env",
    "xargs",
];

const GIT_MUTATING_SUBCMDS: &[&str] = &[
    "apply", "checkout", "restore", "reset", "clean", "commit", "merge", "rebase",
];

/// Compuerta determinística pre-mutación en modo `Strict` (`RF-041`).
#[derive(Clone)]
pub struct SharedProgressWriteGate {
    tracker: SharedProgressTracker,
}

impl SharedProgressWriteGate {
    pub fn new(tracker: SharedProgressTracker) -> Self {
        Self { tracker }
    }
}

impl WriteGatePolicy for SharedProgressWriteGate {
    fn evaluate_write(
        &self,
        _workspace_root: &Path,
        _rel_path: &Path,
        _old_content: Option<&str>,
        _new_content: &str,
    ) -> Result<(), String> {
        let snap = self.tracker.snapshot();
        if snap.enforcement == ProgressEnforcementMode::Strict && !snap.has_active_step() {
            return Err(
                "transparencia de progreso (Strict): declara y marca al menos un paso 'in_progress' con `update_steps` antes de modificar archivos"
                    .into(),
            );
        }
        Ok(())
    }

    fn evaluate_shell(&self, command: &str) -> Result<(), String> {
        let snap = self.tracker.snapshot();
        if snap.enforcement != ProgressEnforcementMode::Strict || snap.has_active_step() {
            return Ok(());
        }
        if command.contains("$(")
            || command.contains('`')
            || command.contains("<(")
            || command.contains(">(")
        {
            return Err(
                "transparencia de progreso (Strict): sustitución dinámica de comandos requiere paso 'in_progress'"
                    .into(),
            );
        }

        let tokens = tokenize_shell_public(command).map_err(|e| {
            format!("transparencia de progreso (Strict): comando shell no parseable ({e})")
        })?;

        let mut words_lower = Vec::new();
        let mut has_redirect = false;
        for tok in &tokens {
            match tok {
                ShellToken::Word(w) => words_lower.push(w.to_ascii_lowercase()),
                ShellToken::Op(op) if op == ">" || op == ">>" => has_redirect = true,
                ShellToken::Op(_) => {}
            }
        }

        let has_find_mut = words_lower
            .iter()
            .any(|w| w.rsplit(['/', '\\']).next().unwrap_or(w.as_str()) == "find")
            && words_lower
                .iter()
                .any(|w| matches!(w.as_str(), "-exec" | "-execdir" | "-delete"));

        let mut has_git_mut = false;
        for (idx, w) in words_lower.iter().enumerate() {
            let base = w.rsplit(['/', '\\']).next().unwrap_or(w.as_str());
            if base == "git" {
                let mut skip_next = false;
                for next in &words_lower[idx + 1..] {
                    if skip_next {
                        skip_next = false;
                        continue;
                    }
                    if matches!(next.as_str(), "-c" | "--git-dir" | "--work-tree") {
                        skip_next = true;
                        continue;
                    }
                    if next.starts_with('-') {
                        continue;
                    }
                    if GIT_MUTATING_SUBCMDS.contains(&next.as_str()) {
                        has_git_mut = true;
                    }
                    break;
                }
            }
        }

        let has_mutating = has_redirect
            || has_find_mut
            || has_git_mut
            || words_lower.iter().any(|w| {
                let base = w.rsplit(['/', '\\']).next().unwrap_or(w.as_str());
                MUTATING_CMDS.contains(&base) || INTERPRETER_CMDS.contains(&base)
            });

        if has_mutating {
            return Err(
                "transparencia de progreso (Strict): declara un paso 'in_progress' con `update_steps` antes de ejecutar comandos shell mutantes"
                    .into(),
            );
        }
        Ok(())
    }
}
