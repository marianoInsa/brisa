//! Chequeos sintácticos estrictamente *parse-only* acotados (`RNF-009`, `OPT-011`, `ADR-004`).

use crate::platform::ensure_private_dir;
use crate::security::{sanitize_untrusted_text, Redactor, SubprocessEnv};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static PARSE_DIR_SEQ: AtomicU64 = AtomicU64::new(1);
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseCheckBudget {
    pub max_checks: usize,
    pub max_total_ms: u64,
    pub per_check_timeout_ms: u64,
}

impl Default for ParseCheckBudget {
    fn default() -> Self {
        Self {
            max_checks: 4,
            max_total_ms: 10_000,
            per_check_timeout_ms: 2_500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseCheckOutcome {
    Ok,
    SyntaxError(String),
    SkippedUnavailable,
    SkippedBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseTransitionNote {
    pub rel_path: String,
    pub is_error: bool,
    pub message: String,
}

/// Caché diferencial para reportar únicamente transiciones `Ok <-> Error` (`OPT-011`).
#[derive(Debug, Default, Clone)]
pub struct ParseStateCache {
    last_ok: BTreeMap<String, bool>,
}

impl ParseStateCache {
    pub fn observe(
        &mut self,
        rel_path: &str,
        outcome: &ParseCheckOutcome,
    ) -> Option<ParseTransitionNote> {
        let now_ok = match outcome {
            ParseCheckOutcome::Ok => true,
            ParseCheckOutcome::SyntaxError(_) => false,
            ParseCheckOutcome::SkippedUnavailable | ParseCheckOutcome::SkippedBudget => {
                return None
            }
        };
        let prev = self.last_ok.insert(rel_path.to_string(), now_ok);
        match (prev, now_ok) {
            (None | Some(true), false) => {
                let msg = match outcome {
                    ParseCheckOutcome::SyntaxError(err) => err.clone(),
                    _ => String::new(),
                };
                Some(ParseTransitionNote {
                    rel_path: rel_path.to_string(),
                    is_error: true,
                    message: format!("[parse-error] {rel_path}: {msg}"),
                })
            }
            (Some(false), true) => Some(ParseTransitionNote {
                rel_path: rel_path.to_string(),
                is_error: false,
                message: format!("[parse-resolved] {rel_path}: sintaxis válida"),
            }),
            _ => None,
        }
    }
}

/// Ejecuta validadores *parse-only* aislados (`env_clear()`, dir temporal vacío, entrada por `stdin`).
pub struct ParseOnlyValidator {
    pub budget: ParseCheckBudget,
    pub redactor: Redactor,
    pub scratch_dir: PathBuf,
}

impl ParseOnlyValidator {
    pub fn new(budget: ParseCheckBudget, redactor: Redactor, scratch_dir: PathBuf) -> Self {
        Self {
            budget,
            redactor,
            scratch_dir,
        }
    }

    pub async fn validate_batch<'a, I>(
        &self,
        items: I,
        cache: &mut ParseStateCache,
    ) -> Vec<ParseTransitionNote>
    where
        I: IntoIterator<Item = (&'a Path, &'a str)>,
    {
        let start = Instant::now();
        let total_budget = Duration::from_millis(self.budget.max_total_ms);
        let mut notes = Vec::new();
        let mut checks_done = 0usize;

        for (rel_path, content) in items {
            if checks_done >= self.budget.max_checks || start.elapsed() >= total_budget {
                break;
            }
            let outcome = self.validate_one(rel_path, content).await;
            if !matches!(outcome, ParseCheckOutcome::SkippedUnavailable) {
                checks_done += 1;
            }
            let key = rel_path.to_string_lossy().replace('\\', "/");
            if let Some(note) = cache.observe(&key, &outcome) {
                notes.push(note);
            }
        }
        notes
    }

    pub async fn validate_one(&self, rel_path: &Path, content: &str) -> ParseCheckOutcome {
        let ext = rel_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        match ext.as_str() {
            "json" => match serde_json::from_str::<serde_json::Value>(content) {
                Ok(_) => ParseCheckOutcome::Ok,
                Err(e) => ParseCheckOutcome::SyntaxError(sanitize_untrusted_text(
                    &self.redactor.redact(&e.to_string()),
                )),
            },
            "rs" => {
                self.run_stdin_check("rustfmt", &["--edition", "2021", "--emit", "stdout"], content)
                    .await
            }
            "sh" | "bash" => self.run_stdin_check("sh", &["-n"], content).await,
            "py" => {
                self.run_stdin_check(
                    "python3",
                    &["-I", "-B", "-S", "-c", "import ast,sys; ast.parse(sys.stdin.read())"],
                    content,
                )
                .await
            }
            "go" => self.run_stdin_check("gofmt", &["-e"], content).await,
            "js" | "mjs" | "cjs" => self.run_isolated_file_check("node", &["--check", "--"], &ext, content).await,
            "ps1" => {
                self.run_stdin_check(
                    "pwsh",
                    &[
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "$e=$null; [void][System.Management.Automation.Language.Parser]::ParseInput([Console]::In.ReadToEnd(),[ref]$null,[ref]$e); if($e.Count -gt 0){$e|ForEach-Object{$_.Message}; exit 1}",
                    ],
                    content,
                )
                .await
            }
            _ => ParseCheckOutcome::SkippedUnavailable,
        }
    }

    async fn run_stdin_check(&self, bin: &str, args: &[&str], content: &str) -> ParseCheckOutcome {
        let seq = PARSE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let isolated = self
            .scratch_dir
            .join(format!("parse-{}-{seq}", std::process::id()));
        if ensure_private_dir(&isolated).is_err() {
            return ParseCheckOutcome::SkippedUnavailable;
        }

        let mut cmd = Command::new(bin);
        SubprocessEnv::new().apply_tokio(&mut cmd);
        cmd.args(args)
            .current_dir(&isolated)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                let _ = fs::remove_dir_all(&isolated);
                return ParseCheckOutcome::SkippedUnavailable;
            }
        };

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(content.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }

        let timeout = Duration::from_millis(self.budget.per_check_timeout_ms);
        let res = tokio::time::timeout(timeout, child.wait_with_output()).await;
        let _ = fs::remove_dir_all(&isolated);
        let output = match res {
            Ok(Ok(out)) => out,
            _ => return ParseCheckOutcome::SkippedBudget,
        };

        if output.status.success() {
            ParseCheckOutcome::Ok
        } else {
            let err_raw = String::from_utf8_lossy(&output.stderr);
            let out_raw = String::from_utf8_lossy(&output.stdout);
            let snippet = if err_raw.trim().is_empty() {
                out_raw.trim()
            } else {
                err_raw.trim()
            };
            let clean = sanitize_untrusted_text(&self.redactor.redact(snippet));
            let short: String = clean.chars().take(240).collect();
            ParseCheckOutcome::SyntaxError(short)
        }
    }

    async fn run_isolated_file_check(
        &self,
        bin: &str,
        args: &[&str],
        ext: &str,
        content: &str,
    ) -> ParseCheckOutcome {
        let seq = PARSE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let isolated = self
            .scratch_dir
            .join(format!("parse-js-{}-{seq}", std::process::id()));
        if ensure_private_dir(&isolated).is_err() {
            return ParseCheckOutcome::SkippedUnavailable;
        }
        let tmp_file = isolated.join(format!("check.{ext}"));
        if fs::write(&tmp_file, content.as_bytes()).is_err() {
            let _ = fs::remove_dir_all(&isolated);
            return ParseCheckOutcome::SkippedUnavailable;
        }

        let mut cmd = Command::new(bin);
        SubprocessEnv::new().apply_tokio(&mut cmd);
        cmd.args(args)
            .arg(&tmp_file)
            .current_dir(&isolated)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                let _ = fs::remove_dir_all(&isolated);
                return ParseCheckOutcome::SkippedUnavailable;
            }
        };

        let timeout = Duration::from_millis(self.budget.per_check_timeout_ms);
        let res = tokio::time::timeout(timeout, child.wait_with_output()).await;
        let _ = fs::remove_dir_all(&isolated);

        let output = match res {
            Ok(Ok(out)) => out,
            _ => return ParseCheckOutcome::SkippedBudget,
        };

        if output.status.success() {
            ParseCheckOutcome::Ok
        } else {
            let err_raw = String::from_utf8_lossy(&output.stderr);
            let clean = sanitize_untrusted_text(&self.redactor.redact(err_raw.trim()));
            let short: String = clean.chars().take(240).collect();
            ParseCheckOutcome::SyntaxError(short)
        }
    }
}
