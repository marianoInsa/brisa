//! Máquina de estados híbrida TDD: Typestate interno + enum persistible `TddSession`.

use super::anti_cheat::check_red_test_quality;
use super::glob::PathClass;
use super::manifest::{build_classifier, ManifestViolation, TestLockManifest};
use super::runner::TestRunVerdict;
use super::{TddConfig, TddError, TddEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Token de prueba privado emitido únicamente tras validar `RED -> GREEN`.
pub struct RedProof(());

/// Token de prueba privado emitido únicamente tras validar `GREEN -> REFACTOR`.
pub struct GreenProof(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhaseKind {
    Red,
    RedStub,
    Green,
    Refactor,
    AmendPending,
    CircuitOpen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedState {
    pub cycle: u32,
    pub stub_mode: bool,
    pub baseline_passed: usize,
    pub amendments_used: u8,
    pub awaiting_hitl_approval: bool,
    pub pending_failing_tests: BTreeSet<String>,
    pub pending_manifest: Option<TestLockManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreenState {
    pub cycle: u32,
    pub lock: TestLockManifest,
    pub red_failing_tests: BTreeSet<String>,
    pub baseline_passed: usize,
    pub violations: u8,
    pub amendments_used: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefactorState {
    pub cycle: u32,
    pub lock: TestLockManifest,
    pub verified_passed: usize,
    pub violations: u8,
    pub amendments_used: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmendPendingState {
    pub cycle: u32,
    pub reason: String,
    pub proposed_summary: String,
    pub lock: TestLockManifest,
    pub red_failing_tests: BTreeSet<String>,
    pub baseline_passed: usize,
    pub violations: u8,
    pub amendments_used: u8,
}

impl RedState {
    pub fn into_green(
        self,
        _proof: RedProof,
        lock: TestLockManifest,
        red_failing_tests: BTreeSet<String>,
    ) -> GreenState {
        GreenState {
            cycle: self.cycle,
            lock,
            red_failing_tests,
            baseline_passed: self.baseline_passed,
            violations: 0,
            amendments_used: self.amendments_used,
        }
    }
}

impl GreenState {
    pub fn into_refactor(self, _proof: GreenProof, verified_passed: usize) -> RefactorState {
        RefactorState {
            cycle: self.cycle,
            lock: self.lock,
            verified_passed,
            violations: self.violations,
            amendments_used: self.amendments_used,
        }
    }
}

impl RefactorState {
    pub fn next_cycle(self) -> RedState {
        RedState {
            cycle: self.cycle.saturating_add(1),
            stub_mode: false,
            baseline_passed: self.verified_passed,
            amendments_used: 0,
            awaiting_hitl_approval: false,
            pending_failing_tests: BTreeSet::new(),
            pending_manifest: None,
        }
    }
}

/// Sesión TDD serializable en JSONL (`DP-002`) con invariantes Typestate internas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TddSession {
    Red(RedState),
    Green(GreenState),
    Refactor(RefactorState),
    AmendPending(AmendPendingState),
    CircuitOpen {
        cycle: u32,
        strikes: u8,
        last_violation: String,
    },
}

impl TddSession {
    pub fn new() -> Self {
        Self::Red(RedState {
            cycle: 1,
            stub_mode: false,
            baseline_passed: 0,
            amendments_used: 0,
            awaiting_hitl_approval: false,
            pending_failing_tests: BTreeSet::new(),
            pending_manifest: None,
        })
    }

    pub fn phase_kind(&self) -> PhaseKind {
        match self {
            Self::Red(r) => {
                if r.stub_mode {
                    PhaseKind::RedStub
                } else {
                    PhaseKind::Red
                }
            }
            Self::Green(_) => PhaseKind::Green,
            Self::Refactor(_) => PhaseKind::Refactor,
            Self::AmendPending(_) => PhaseKind::AmendPending,
            Self::CircuitOpen { .. } => PhaseKind::CircuitOpen,
        }
    }

    /// Evalúa el resultado de `run_tests` y ejecuta la transición determinista si aplica.
    pub fn on_test_run(
        self,
        verdict: TestRunVerdict,
        workspace_root: &Path,
        cas_dir: &Path,
        config: &TddConfig,
    ) -> Result<(Self, Option<TddEvent>), TddError> {
        match self {
            Self::Red(mut red) => match verdict {
                TestRunVerdict::CompileOrSetupError { summary } => {
                    red.stub_mode = true;
                    Ok((
                        Self::Red(red),
                        Some(TddEvent::StubModeEnabled { reason: summary }),
                    ))
                }
                TestRunVerdict::ZeroTestsExecuted { summary } => Err(TddError::TransitionRejected(
                    format!("RED -> GREEN rechazado: {summary}"),
                )),
                TestRunVerdict::TestsPassed { passed, .. } => Err(TddError::TransitionRejected(
                    format!(
                        "el test debe fallar primero en RED antes de pasar a GREEN ({passed} pasaron)"
                    ),
                )),
                TestRunVerdict::TestsFailed {
                    passed,
                    failed,
                    failed_names,
                    ..
                } => {
                    if failed == 0 {
                        return Err(TddError::TransitionRejected(
                            "RED -> GREEN requiere al menos 1 fallo real".into(),
                        ));
                    }
                    let manifest = TestLockManifest::capture(workspace_root, cas_dir, config)?;
                    if manifest.locked_files.is_empty() {
                        return Err(TddError::TransitionRejected(
                            "no se encontraron archivos de test ni bloques #[cfg(test)] para sellar"
                                .into(),
                        ));
                    }
                    validate_red_manifest_quality(workspace_root, &manifest, config)?;
                    red.baseline_passed = passed;
                    red.stub_mode = false;
                    if config.strict_review_red {
                        red.awaiting_hitl_approval = true;
                        red.pending_failing_tests = failed_names;
                        red.pending_manifest = Some(manifest);
                        return Ok((
                            Self::Red(red),
                            Some(TddEvent::AwaitingRedApproval { failed }),
                        ));
                    }
                    let proof = RedProof(());
                    let green = red.into_green(proof, manifest, failed_names);
                    let cycle = green.cycle;
                    Ok((
                        Self::Green(green),
                        Some(TddEvent::PhaseChanged {
                            cycle,
                            phase: PhaseKind::Green,
                        }),
                    ))
                }
            },
            Self::Green(green) => {
                let violations = green.lock.verify_and_heal(workspace_root, cas_dir, config)?;
                if !violations.is_empty() {
                    return Ok(apply_violations_green(green, violations, config));
                }
                match verdict {
                    TestRunVerdict::TestsPassed {
                        passed,
                        passed_names,
                        ..
                    } => {
                        let min_expected = green
                            .baseline_passed
                            .saturating_add(green.red_failing_tests.len().max(1));
                        if passed < min_expected {
                            return Err(TddError::TransitionRejected(format!(
                                "GREEN -> REFACTOR rechazado: pasaron {passed} tests, se esperaban >= {min_expected}"
                            )));
                        }
                        if !passed_names.is_empty() {
                            for expected_name in &green.red_failing_tests {
                                if !passed_names.contains(expected_name) {
                                    return Err(TddError::TransitionRejected(format!(
                                        "GREEN -> REFACTOR rechazado: el test '{expected_name}' que falló en RED no figura como PASSED"
                                    )));
                                }
                            }
                        }
                        let proof = GreenProof(());
                        let refactor = green.into_refactor(proof, passed);
                        let cycle = refactor.cycle;
                        Ok((
                            Self::Refactor(refactor),
                            Some(TddEvent::PhaseChanged {
                                cycle,
                                phase: PhaseKind::Refactor,
                            }),
                        ))
                    }
                    TestRunVerdict::ZeroTestsExecuted { summary } => {
                        Err(TddError::TransitionRejected(format!(
                            "GREEN -> REFACTOR rechazado: {summary}"
                        )))
                    }
                    TestRunVerdict::CompileOrSetupError { summary } => {
                        Err(TddError::TransitionRejected(format!(
                            "GREEN aún no compila: {summary}"
                        )))
                    }
                    TestRunVerdict::TestsFailed { failed, .. } => {
                        Err(TddError::TransitionRejected(format!(
                            "GREEN requiere 0 fallos (aún fallan {failed} tests)"
                        )))
                    }
                }
            }
            Self::Refactor(mut refactor) => {
                let violations = refactor
                    .lock
                    .verify_and_heal(workspace_root, cas_dir, config)?;
                if !violations.is_empty() {
                    return Ok(apply_violations_refactor(refactor, violations, config));
                }
                match verdict {
                    TestRunVerdict::TestsPassed { passed, .. } => {
                        if passed < refactor.verified_passed {
                            return Err(TddError::TransitionRejected(format!(
                                "REFACTOR rechazado: cayeron tests de {} a {passed}",
                                refactor.verified_passed
                            )));
                        }
                        refactor.verified_passed = passed;
                        Ok((Self::Refactor(refactor), None))
                    }
                    other => Err(TddError::TransitionRejected(format!(
                        "REFACTOR debe mantener todos los tests en verde ({other:?})"
                    ))),
                }
            }
            Self::AmendPending(_) => Err(TddError::TransitionRejected(
                "enmienda de test pendiente de aprobación".into(),
            )),
            Self::CircuitOpen { .. } => Err(TddError::CircuitBreakerOpen(
                "Circuit Breaker activo tras violaciones repetidas de TDD".into(),
            )),
        }
    }

    /// Verifica integridad tras ejecutar una tool shell (`bash`/`process`) y auto-cura mutaciones.
    pub fn verify_after_shell(
        self,
        workspace_root: &Path,
        cas_dir: &Path,
        config: &TddConfig,
    ) -> Result<(Self, Vec<ManifestViolation>, Option<TddEvent>), TddError> {
        match self {
            Self::Green(green) => {
                let violations = green
                    .lock
                    .verify_and_heal(workspace_root, cas_dir, config)?;
                if violations.is_empty() {
                    return Ok((Self::Green(green), violations, None));
                }
                let (next, evt) = apply_violations_green(green, violations.clone(), config);
                Ok((next, violations, evt))
            }
            Self::Refactor(refactor) => {
                let violations = refactor
                    .lock
                    .verify_and_heal(workspace_root, cas_dir, config)?;
                if violations.is_empty() {
                    return Ok((Self::Refactor(refactor), violations, None));
                }
                let (next, evt) = apply_violations_refactor(refactor, violations.clone(), config);
                Ok((next, violations, evt))
            }
            other => Ok((other, Vec::new(), None)),
        }
    }

    /// Aprobación HITL en `/tdd strict` para sellar `RED -> GREEN`.
    pub fn approve_red_lock(self) -> Result<Self, TddError> {
        match self {
            Self::Red(mut red) if red.awaiting_hitl_approval => {
                let lock = red.pending_manifest.take().ok_or_else(|| {
                    TddError::TransitionRejected("sin manifest pendiente para aprobar".into())
                })?;
                let failing = std::mem::take(&mut red.pending_failing_tests);
                red.awaiting_hitl_approval = false;
                let proof = RedProof(());
                Ok(Self::Green(red.into_green(proof, lock, failing)))
            }
            _ => Err(TddError::TransitionRejected(
                "no hay transición RED pendiente de aprobación".into(),
            )),
        }
    }

    /// Inicia un nuevo ciclo `RED` desde `Refactor`.
    pub fn start_next_cycle(self) -> Result<Self, TddError> {
        match self {
            Self::Refactor(r) => Ok(Self::Red(r.next_cycle())),
            _ => Err(TddError::TransitionRejected(
                "solo se puede iniciar un nuevo ciclo desde REFACTOR".into(),
            )),
        }
    }

    /// Solicita enmienda controlada (`/tdd amend`) desde `GREEN` o `REFACTOR`.
    pub fn request_amendment(
        self,
        reason: String,
        proposed_summary: String,
        max_amendments: u8,
    ) -> Result<Self, TddError> {
        match self {
            Self::Green(g) => {
                if g.amendments_used >= max_amendments {
                    return Err(TddError::TransitionRejected(format!(
                        "límite de enmiendas alcanzado ({max_amendments})"
                    )));
                }
                Ok(Self::AmendPending(AmendPendingState {
                    cycle: g.cycle,
                    reason,
                    proposed_summary,
                    lock: g.lock,
                    red_failing_tests: g.red_failing_tests,
                    baseline_passed: g.baseline_passed,
                    violations: g.violations,
                    amendments_used: g.amendments_used,
                }))
            }
            Self::Refactor(r) => {
                if r.amendments_used >= max_amendments {
                    return Err(TddError::TransitionRejected(format!(
                        "límite de enmiendas alcanzado ({max_amendments})"
                    )));
                }
                Ok(Self::AmendPending(AmendPendingState {
                    cycle: r.cycle,
                    reason,
                    proposed_summary,
                    lock: r.lock,
                    red_failing_tests: BTreeSet::new(),
                    baseline_passed: r.verified_passed,
                    violations: r.violations,
                    amendments_used: r.amendments_used,
                }))
            }
            _ => Err(TddError::TransitionRejected(
                "solo se puede solicitar /tdd amend en GREEN o REFACTOR".into(),
            )),
        }
    }

    /// Resuelve una enmienda pendiente (`approved = true` retorna a `RED` incrementando contador).
    pub fn resolve_amendment(self, approved: bool) -> Result<Self, TddError> {
        match self {
            Self::AmendPending(a) => {
                if approved {
                    Ok(Self::Red(RedState {
                        cycle: a.cycle,
                        stub_mode: false,
                        baseline_passed: a.baseline_passed,
                        amendments_used: a.amendments_used.saturating_add(1),
                        awaiting_hitl_approval: false,
                        pending_failing_tests: BTreeSet::new(),
                        pending_manifest: None,
                    }))
                } else {
                    Ok(Self::Green(GreenState {
                        cycle: a.cycle,
                        lock: a.lock,
                        red_failing_tests: a.red_failing_tests,
                        baseline_passed: a.baseline_passed,
                        violations: a.violations,
                        amendments_used: a.amendments_used,
                    }))
                }
            }
            _ => Err(TddError::TransitionRejected(
                "no hay enmienda pendiente para resolver".into(),
            )),
        }
    }

    pub fn to_jsonl_line(&self) -> Result<String, TddError> {
        serde_json::to_string(self).map_err(|e| TddError::Persistence(e.to_string()))
    }

    pub fn from_jsonl_line(
        line: &str,
        workspace_root: &Path,
        cas_dir: &Path,
        config: &TddConfig,
    ) -> Result<Self, TddError> {
        let session: Self =
            serde_json::from_str(line).map_err(|e| TddError::Persistence(e.to_string()))?;
        match &session {
            Self::Green(g) => {
                g.lock.validate_cas_backing(cas_dir)?;
                let _ = g.lock.verify_and_heal(workspace_root, cas_dir, config)?;
            }
            Self::Refactor(r) => {
                r.lock.validate_cas_backing(cas_dir)?;
                let _ = r.lock.verify_and_heal(workspace_root, cas_dir, config)?;
            }
            Self::AmendPending(a) => {
                a.lock.validate_cas_backing(cas_dir)?;
            }
            Self::Red(_) | Self::CircuitOpen { .. } => {}
        }
        Ok(session)
    }
}

impl Default for TddSession {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_red_manifest_quality(
    workspace_root: &Path,
    manifest: &TestLockManifest,
    config: &TddConfig,
) -> Result<(), TddError> {
    let classifier = build_classifier(workspace_root, config);
    for rel in manifest.locked_files.keys() {
        let class = classifier.classify(rel);
        if class == PathClass::TestFile {
            let content = fs::read_to_string(workspace_root.join(rel))?;
            check_red_test_quality(rel, &content).map_err(TddError::AntiCheat)?;
        } else if class == PathClass::InlineRustCandidate {
            let content = fs::read_to_string(workspace_root.join(rel))?;
            let spans = super::inline_rust::extract_inline_test_spans(&content);
            for span in spans {
                if let Some(snippet) = content.get(span.start..span.end) {
                    check_red_test_quality(rel, snippet).map_err(TddError::AntiCheat)?;
                }
            }
        }
    }
    Ok(())
}

fn apply_violations_green(
    mut green: GreenState,
    violations: Vec<ManifestViolation>,
    config: &TddConfig,
) -> (TddSession, Option<TddEvent>) {
    green.violations = green.violations.saturating_add(1);
    let summary = format!(
        "Violación de TDD detectada en GREEN ({} archivo(s) restaurados)",
        violations.len()
    );
    if green.violations >= config.max_violations_per_cycle {
        let cycle = green.cycle;
        let strikes = green.violations;
        (
            TddSession::CircuitOpen {
                cycle,
                strikes,
                last_violation: summary.clone(),
            },
            Some(TddEvent::CircuitBreakerTripped {
                cycle,
                strikes,
                reason: summary,
            }),
        )
    } else {
        let strikes = green.violations;
        (
            TddSession::Green(green),
            Some(TddEvent::TamperHealed {
                violations,
                strikes,
            }),
        )
    }
}

fn apply_violations_refactor(
    mut refactor: RefactorState,
    violations: Vec<ManifestViolation>,
    config: &TddConfig,
) -> (TddSession, Option<TddEvent>) {
    refactor.violations = refactor.violations.saturating_add(1);
    let summary = format!(
        "Violación de TDD detectada en REFACTOR ({} archivo(s) restaurados)",
        violations.len()
    );
    if refactor.violations >= config.max_violations_per_cycle {
        let cycle = refactor.cycle;
        let strikes = refactor.violations;
        (
            TddSession::CircuitOpen {
                cycle,
                strikes,
                last_violation: summary.clone(),
            },
            Some(TddEvent::CircuitBreakerTripped {
                cycle,
                strikes,
                reason: summary,
            }),
        )
    } else {
        let strikes = refactor.violations;
        (
            TddSession::Refactor(refactor),
            Some(TddEvent::TamperHealed {
                violations,
                strikes,
            }),
        )
    }
}
