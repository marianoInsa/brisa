//! Compuerta física `WriteGatePolicy` pre-`DEV` y bloqueo de bypass (`ADR-009`).

use super::{HddPhase, HddProfile};
use crate::security::shell_ast::{tokenize_shell_public, ShellToken};
use crate::security::WriteGatePolicy;
use crate::tdd::glob::normalize_rel_path;
use std::path::Path;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HddGateSnapshot {
    pub profile: HddProfile,
    pub phase: HddPhase,
}

impl Default for HddGateSnapshot {
    fn default() -> Self {
        Self {
            profile: HddProfile::Fast,
            phase: HddPhase::Describe,
        }
    }
}

/// Compuerta determinística HDD conectada a `SecurityEngine::add_write_gate` (`ADR-009`).
#[derive(Clone, Default)]
pub struct SharedHddWriteGate {
    state: Arc<RwLock<HddGateSnapshot>>,
}

impl SharedHddWriteGate {
    pub fn new(profile: HddProfile, phase: HddPhase) -> Self {
        Self {
            state: Arc::new(RwLock::new(HddGateSnapshot { profile, phase })),
        }
    }

    pub fn update(&self, profile: HddProfile, phase: HddPhase) {
        if let Ok(mut guard) = self.state.write() {
            guard.profile = profile;
            guard.phase = phase;
        }
    }

    pub fn snapshot(&self) -> HddGateSnapshot {
        self.state.read().map(|g| g.clone()).unwrap_or_default()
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
];

const GIT_MUTATING_SUBCMDS: &[&str] = &[
    "apply", "checkout", "restore", "reset", "clean", "commit", "merge", "rebase",
];

fn cmd_basename(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

impl WriteGatePolicy for SharedHddWriteGate {
    fn evaluate_write(
        &self,
        _workspace_root: &Path,
        rel_path: &Path,
        _old_content: Option<&str>,
        _new_content: &str,
    ) -> Result<(), String> {
        let snap = self.snapshot();
        if snap.profile != HddProfile::Fast && snap.phase.is_pre_dev() {
            return Err(format!(
                "bloqueo HDD pre-DEV activo (perfil {} / fase {}): no se puede escribir '{}' en el repositorio hasta aprobar DESIGN -> DEV",
                snap.profile.label(),
                snap.phase.label(),
                normalize_rel_path(rel_path)
            ));
        }
        Ok(())
    }

    fn evaluate_shell(&self, command: &str) -> Result<(), String> {
        let snap = self.snapshot();
        let pre_dev = snap.profile != HddProfile::Fast && snap.phase.is_pre_dev();
        let tokens = match tokenize_shell_public(command) {
            Ok(t) => t,
            Err(e) => {
                if pre_dev {
                    return Err(format!("comando shell no parseable en pre-DEV: {e}"));
                }
                return Ok(());
            }
        };

        let mut words_lower: Vec<String> = Vec::new();
        let mut has_redirect = false;
        for tok in &tokens {
            match tok {
                ShellToken::Word(w) => {
                    let lw = w.to_ascii_lowercase();
                    if lw == "--no-verify" {
                        return Err("auditoría de procesos HDD prohíbe usar '--no-verify'".into());
                    }
                    words_lower.push(lw);
                }
                ShellToken::Op(op) if op == ">" || op == ">>" => {
                    has_redirect = true;
                }
                ShellToken::Op(_) => {}
            }
        }

        let touches_scratch = words_lower
            .iter()
            .any(|w| w.contains("scratch/") || w.contains("scratch\\"));
        let has_mutating_or_interp = words_lower.iter().any(|w| {
            let base = cmd_basename(w);
            MUTATING_CMDS.contains(&base) || INTERPRETER_CMDS.contains(&base)
        });
        let has_git_mutating = words_lower.windows(2).any(|win| {
            cmd_basename(&win[0]) == "git" && GIT_MUTATING_SUBCMDS.contains(&win[1].as_str())
        });

        if touches_scratch && (has_redirect || has_mutating_or_interp || has_git_mutating) {
            return Err(
                "prohibido copiar o mover código desde scratch/ al repositorio productivo".into(),
            );
        }

        if pre_dev && (has_redirect || has_mutating_or_interp || has_git_mutating) {
            return Err(format!(
                "bloqueo HDD pre-DEV activo (perfil {} / fase {}): comando shell mutante rechazado",
                snap.profile.label(),
                snap.phase.label()
            ));
        }
        Ok(())
    }
}
