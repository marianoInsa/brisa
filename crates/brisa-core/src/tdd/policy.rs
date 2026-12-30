//! Compuerta determinística de escritura y comandos shell para el Motor TDD (`OPT-005`).

use super::anti_cheat::check_stub_only_edit;
use super::glob::{normalize_rel_path, PathClass};
use super::inline_rust::{verify_inline_spans_unchanged, verify_red_only_edited_inline_tests};
use super::manifest::build_classifier;
use super::state::TddSession;
use super::{TddConfig, TddError};
use crate::platform::validate_relative_path;
use crate::security::shell_ast::{tokenize_shell_public, ShellToken};
use crate::security::WriteGatePolicy;
use std::path::Path;
use std::sync::{Arc, RwLock};

const MUTATING_SHELL_CMDS: &[&str] = &[
    "rm", "mv", "cp", "ln", "sed", "tee", "truncate", "chmod", "install", "dd", "patch", "rsync",
    "python", "python3", "node", "perl", "ruby",
];

/// Compuerta determinística componible con `WriteGatePolicy` (`ADR-009`) sin alterar herramientas (`OPT-005`).
#[derive(Debug, Clone)]
pub struct TddWriteGatePolicy {
    pub config: TddConfig,
}

impl TddWriteGatePolicy {
    pub fn new(config: TddConfig) -> Self {
        Self { config }
    }

    /// Evalúa si una edición/escritura sobre `rel_path` está permitida en la fase actual.
    pub fn evaluate_file_write(
        &self,
        session: &TddSession,
        workspace_root: &Path,
        rel_path: &Path,
        old_content: Option<&str>,
        new_content: &str,
    ) -> Result<(), TddError> {
        validate_relative_path(rel_path).map_err(|e| TddError::PathSecurity(e.to_string()))?;
        let classifier = build_classifier(workspace_root, &self.config);
        let class = classifier.classify(rel_path);

        match session {
            TddSession::Red(red) => {
                if red.awaiting_hitl_approval {
                    return Err(TddError::WriteDenied(
                        "transición RED -> GREEN esperando aprobación humana (/tdd strict)".into(),
                    ));
                }
                match class {
                    PathClass::TestFile | PathClass::FixtureFile => Ok(()),
                    PathClass::InlineRustCandidate => {
                        if let Some(old) = old_content {
                            if verify_red_only_edited_inline_tests(old, new_content).is_ok() {
                                return Ok(());
                            }
                        }
                        if red.stub_mode {
                            let old = old_content.unwrap_or("");
                            return check_stub_only_edit(old, new_content)
                                .map_err(TddError::WriteDenied);
                        }
                        Err(TddError::WriteDenied(format!(
                            "en fase RED solo puedes editar archivos de test o bloques #[cfg(test)] ({})",
                            rel_path.display()
                        )))
                    }
                    PathClass::ProductionCode => {
                        if red.stub_mode {
                            let old = old_content.unwrap_or("");
                            check_stub_only_edit(old, new_content).map_err(TddError::WriteDenied)
                        } else {
                            Err(TddError::WriteDenied(format!(
                                "en fase RED está prohibido editar código productivo ({}); escribe y falla el test primero",
                                rel_path.display()
                            )))
                        }
                    }
                    PathClass::RunnerConfig => Err(TddError::WriteDenied(format!(
                        "configuración de runner bloqueada en RED ({})",
                        rel_path.display()
                    ))),
                    PathClass::IgnoredCache => Ok(()),
                }
            }
            TddSession::Green(green) => match class {
                PathClass::TestFile | PathClass::FixtureFile | PathClass::RunnerConfig => {
                    Err(TddError::WriteDenied(format!(
                        "violación de TDD en fase GREEN: '{}' es inmutable (usa /tdd amend si el test tiene un error legítimo)",
                        rel_path.display()
                    )))
                }
                PathClass::InlineRustCandidate => {
                    let norm = Path::new(&normalize_rel_path(rel_path)).to_path_buf();
                    if let Some(locked_hashes) = green
                        .lock
                        .locked_inline_rust
                        .get(rel_path)
                        .or_else(|| green.lock.locked_inline_rust.get(&norm))
                    {
                        verify_inline_spans_unchanged(locked_hashes, new_content)
                            .map_err(TddError::WriteDenied)?;
                    }
                    Ok(())
                }
                PathClass::ProductionCode | PathClass::IgnoredCache => Ok(()),
            },
            TddSession::Refactor(refactor) => match class {
                PathClass::TestFile | PathClass::FixtureFile | PathClass::RunnerConfig => {
                    Err(TddError::WriteDenied(format!(
                        "violación de TDD en fase REFACTOR: '{}' es inmutable",
                        rel_path.display()
                    )))
                }
                PathClass::InlineRustCandidate => {
                    let norm = Path::new(&normalize_rel_path(rel_path)).to_path_buf();
                    if let Some(locked_hashes) = refactor
                        .lock
                        .locked_inline_rust
                        .get(rel_path)
                        .or_else(|| refactor.lock.locked_inline_rust.get(&norm))
                    {
                        verify_inline_spans_unchanged(locked_hashes, new_content)
                            .map_err(TddError::WriteDenied)?;
                    }
                    Ok(())
                }
                PathClass::ProductionCode | PathClass::IgnoredCache => Ok(()),
            },
            TddSession::AmendPending(_) => Err(TddError::WriteDenied(
                "escritura bloqueada mientras /tdd amend espera aprobación".into(),
            )),
            TddSession::CircuitOpen { .. } => Err(TddError::CircuitBreakerOpen(
                "escritura bloqueada: Circuit Breaker TDD activo".into(),
            )),
        }
    }

    /// Filtro preventivo para comandos shell en `GREEN`/`REFACTOR` (complementado por auto-curación).
    pub fn evaluate_shell_command(
        &self,
        session: &TddSession,
        command: &str,
    ) -> Result<(), TddError> {
        let lock = match session {
            TddSession::Green(g) => &g.lock,
            TddSession::Refactor(r) => &r.lock,
            TddSession::AmendPending(_) => {
                return Err(TddError::WriteDenied(
                    "comandos shell bloqueados mientras /tdd amend espera aprobación".into(),
                ))
            }
            TddSession::CircuitOpen { .. } => {
                return Err(TddError::CircuitBreakerOpen(
                    "comandos shell bloqueados: Circuit Breaker TDD activo".into(),
                ))
            }
            TddSession::Red(_) => return Ok(()),
        };

        let Ok(tokens) = tokenize_shell_public(command) else {
            return Err(TddError::WriteDenied(
                "comando shell no parseable bloqueado en fase TDD".into(),
            ));
        };

        let mut words_lower = Vec::new();
        let mut has_redirect = false;
        for tok in &tokens {
            match tok {
                ShellToken::Word(w) => words_lower.push(w.to_ascii_lowercase()),
                ShellToken::Op(op) if op == ">" || op == ">>" => has_redirect = true,
                ShellToken::Op(_) => {}
            }
        }

        let has_mutator = has_redirect
            || words_lower.iter().any(|w| {
                let base = w.rsplit(['/', '\\']).next().unwrap_or(w.as_str());
                MUTATING_SHELL_CMDS.contains(&base)
            })
            || words_lower.windows(2).any(|win| {
                let base = win[0].rsplit(['/', '\\']).next().unwrap_or(win[0].as_str());
                base == "git"
                    && matches!(
                        win[1].as_str(),
                        "checkout" | "restore" | "reset" | "apply" | "clean"
                    )
            });

        if !has_mutator {
            return Ok(());
        }

        for locked_path in lock.locked_files.keys() {
            let norm = normalize_rel_path(locked_path);
            let file_name = norm.rsplit('/').next().unwrap_or(&norm);
            if command.contains(&norm) || command.contains(file_name) {
                return Err(TddError::WriteDenied(format!(
                    "comando shell bloqueado en fase TDD: intenta mutar ruta protegida '{norm}'"
                )));
            }
        }
        Ok(())
    }
}

/// Adaptador compartido de `WriteGatePolicy` para integrar `TddSession` en `SecurityEngine` (`KB-044`).
#[derive(Clone, Default)]
pub struct SharedTddWriteGate {
    session: Arc<RwLock<Option<TddSession>>>,
    config: Arc<RwLock<TddConfig>>,
}

impl SharedTddWriteGate {
    pub fn new(session: Option<TddSession>, config: TddConfig) -> Self {
        Self {
            session: Arc::new(RwLock::new(session)),
            config: Arc::new(RwLock::new(config)),
        }
    }

    pub fn set_session(&self, session: Option<TddSession>) {
        if let Ok(mut guard) = self.session.write() {
            *guard = session;
        }
    }

    pub fn set_config(&self, config: TddConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = config;
        }
    }
}

impl WriteGatePolicy for SharedTddWriteGate {
    fn evaluate_write(
        &self,
        workspace_root: &Path,
        rel_path: &Path,
        old_content: Option<&str>,
        new_content: &str,
    ) -> Result<(), String> {
        let Ok(ses_guard) = self.session.read() else {
            return Err("bloqueo TDD inconsistente".into());
        };
        let Some(ref session) = *ses_guard else {
            return Ok(());
        };
        let cfg = self.config.read().map(|c| c.clone()).unwrap_or_default();
        TddWriteGatePolicy::new(cfg)
            .evaluate_file_write(session, workspace_root, rel_path, old_content, new_content)
            .map_err(|e| e.to_string())
    }

    fn evaluate_shell(&self, command: &str) -> Result<(), String> {
        let Ok(ses_guard) = self.session.read() else {
            return Err("bloqueo TDD inconsistente".into());
        };
        let Some(ref session) = *ses_guard else {
            return Ok(());
        };
        let cfg = self.config.read().map(|c| c.clone()).unwrap_or_default();
        TddWriteGatePolicy::new(cfg)
            .evaluate_shell_command(session, command)
            .map_err(|e| e.to_string())
    }
}
