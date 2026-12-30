//! Compuerta determinística de escritura y comandos shell para el Motor TDD (`OPT-005`).

use super::anti_cheat::check_stub_only_edit;
use super::glob::{normalize_rel_path, PathClass};
use super::inline_rust::{verify_inline_spans_unchanged, verify_red_only_edited_inline_tests};
use super::manifest::build_classifier;
use super::state::TddSession;
use super::{TddConfig, TddError};
use crate::platform::validate_relative_path;
use std::path::Path;

const MUTATING_SHELL_VERBS: &[&str] = &[
    "sed ",
    "sed\t",
    "rm ",
    "mv ",
    "cp ",
    "ln ",
    "tee ",
    "truncate ",
    "chmod ",
    ">",
    ">>",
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

        let lower = command.to_lowercase();
        let has_mutator = MUTATING_SHELL_VERBS.iter().any(|v| lower.contains(v));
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
