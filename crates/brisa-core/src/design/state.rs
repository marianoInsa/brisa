//! Máquina de 10 estados HDD, Compuertas 2..5, `INCUBATE` durable y `hammock-inbox` (`ADR-009`).

use super::artifacts::{
    DescribeArtifact, DesignPlanArtifact, DiagnoseArtifact, InboxEntry, ProblemStatementArtifact,
    UseCasesArtifact,
};
use super::critic::{validate_critique, AdversarialCritiqueReport};
use super::matrix::{validate_decision_matrix, DecisionMatrixArtifact};
use super::{HddError, HddPaths, HddPhase, HddProfile};
use crate::platform::atomic_write_private;
use crate::security::Redactor;
use crate::session::now_unix_ms;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;

pub const MAX_AUTO_REVIEW_ROUNDS: u8 = 3;
pub const MAX_CONSECUTIVE_ERRORS: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncubateCheckpoint {
    pub workflow_id: String,
    pub step_name: String,
    pub spec_hash: String,
    pub created_at_ms: u64,
    pub ttl_ms: u64,
    pub inbox_count_at_pause: usize,
    pub inbox_reviewed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HddWorkflow {
    pub workflow_id: String,
    pub profile: HddProfile,
    pub phase: HddPhase,
    pub spec_hash: Option<String>,
    pub out_of_scope: Vec<String>,
    pub auto_review_rounds: u8,
    pub consecutive_errors: u8,
    pub backtrack_count: u32,
    pub discard_worktree_required: bool,
    pub incubate: Option<IncubateCheckpoint>,
    pub idempotency_keys: BTreeSet<String>,
}

impl HddWorkflow {
    pub fn new(workflow_id: impl Into<String>, profile: HddProfile) -> Self {
        Self {
            workflow_id: workflow_id.into(),
            profile,
            phase: HddPhase::Describe,
            spec_hash: None,
            out_of_scope: Vec::new(),
            auto_review_rounds: 0,
            consecutive_errors: 0,
            backtrack_count: 0,
            discard_worktree_required: false,
            incubate: None,
            idempotency_keys: BTreeSet::new(),
        }
    }

    pub fn advance_to_diagnose(&mut self, describe: &DescribeArtifact) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Describe)?;
        describe.validate()?;
        self.phase = HddPhase::Diagnose;
        Ok(())
    }

    pub fn advance_to_delimit(&mut self, diagnose: &DiagnoseArtifact) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Diagnose)?;
        diagnose.validate()?;
        self.phase = HddPhase::Delimit;
        Ok(())
    }

    /// Compuerta 2: sella `spec_hash` inmutable tras aprobación humana en `DELIMIT`.
    pub fn approve_and_advance_to_direction(
        &mut self,
        problem: &mut ProblemStatementArtifact,
        use_cases: &UseCasesArtifact,
    ) -> Result<String, HddError> {
        self.ensure_phase(HddPhase::Delimit)?;
        problem.validate_for_delimit()?;
        use_cases.validate_pre_design()?;
        let hash = problem.compute_spec_hash();
        problem.spec_hash = hash.clone();
        self.spec_hash = Some(hash.clone());
        self.out_of_scope = problem.explicitly_out_of_scope.clone();
        self.phase = HddPhase::Direction;
        Ok(hash)
    }

    /// Valida Matriz de Decisión + Crítico Adversarial antes de `INCUBATE` o `DESIGN`.
    pub fn validate_direction_gate(
        &self,
        matrix: &DecisionMatrixArtifact,
        modifies_existing_code: bool,
        critique: &AdversarialCritiqueReport,
    ) -> Result<&str, HddError> {
        self.ensure_phase(HddPhase::Direction)?;
        let spec_hash = self
            .spec_hash
            .as_deref()
            .ok_or_else(|| HddError::GateBlocked("falta spec_hash sellado en DELIMIT".into()))?;
        validate_decision_matrix(matrix, modifies_existing_code)?;
        validate_critique(critique, spec_hash)?;
        Ok(spec_hash)
    }

    /// Compuerta 3: entra en `INCUBATE` durable (JSONL, `0%` CPU en reposo).
    pub fn enter_incubate(
        &mut self,
        paths: &HddPaths,
        matrix: &DecisionMatrixArtifact,
        modifies_existing_code: bool,
        critique: &AdversarialCritiqueReport,
        ttl_ms: u64,
        inbox_count: usize,
    ) -> Result<(), HddError> {
        let spec_hash = self
            .validate_direction_gate(matrix, modifies_existing_code, critique)?
            .to_string();
        let idem_key = format!("{}:incubate", self.workflow_id);
        self.idempotency_keys.insert(idem_key);
        self.incubate = Some(IncubateCheckpoint {
            workflow_id: self.workflow_id.clone(),
            step_name: "incubate".into(),
            spec_hash,
            created_at_ms: now_unix_ms(),
            ttl_ms,
            inbox_count_at_pause: inbox_count,
            inbox_reviewed: false,
        });
        self.phase = HddPhase::Incubate;
        self.save_jsonl(paths)
    }

    /// Reanuda desde `INCUBATE` exigiendo verificación de `spec_hash` y revisión de `/inbox` nuevo.
    pub fn resume_from_incubate(
        &mut self,
        current_inbox_count: usize,
        mark_inbox_reviewed: bool,
    ) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Incubate)?;
        let Some(ref mut cp) = self.incubate else {
            return Err(HddError::GateBlocked("checkpoint INCUBATE ausente".into()));
        };
        if self.spec_hash.as_deref() != Some(cp.spec_hash.as_str()) {
            return Err(HddError::BacktrackRequired(
                "spec_hash cambió durante INCUBATE".into(),
            ));
        }
        if mark_inbox_reviewed {
            cp.inbox_reviewed = true;
        }
        if current_inbox_count > cp.inbox_count_at_pause && !cp.inbox_reviewed {
            return Err(HddError::GateBlocked(
                "existen entradas nuevas en hammock-inbox; revisa el buzón antes de reanudar"
                    .into(),
            ));
        }
        self.phase = HddPhase::Design;
        Ok(())
    }

    /// Avance directo `DIRECTION -> DESIGN` (perfil `Estándar`).
    pub fn advance_to_design(
        &mut self,
        matrix: &DecisionMatrixArtifact,
        modifies_existing_code: bool,
        critique: &AdversarialCritiqueReport,
    ) -> Result<(), HddError> {
        if self.profile == HddProfile::Deep {
            return Err(HddError::GateBlocked(
                "perfil Profundo exige pasar por INCUBATE antes de DESIGN".into(),
            ));
        }
        self.validate_direction_gate(matrix, modifies_existing_code, critique)?;
        self.phase = HddPhase::Design;
        Ok(())
    }

    /// `DESIGN -> DEV`: libera `WriteGatePolicy` tras validar `06-design-plan.md` y casos de uso.
    pub fn advance_to_dev(
        &mut self,
        plan: &DesignPlanArtifact,
        use_cases: &UseCasesArtifact,
    ) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Design)?;
        let spec_hash = self
            .spec_hash
            .as_deref()
            .ok_or_else(|| HddError::GateBlocked("falta spec_hash para entrar a DEV".into()))?;
        plan.validate(spec_hash)?;
        use_cases.validate_for_dev()?;
        self.discard_worktree_required = false;
        self.phase = HddPhase::Dev;
        Ok(())
    }

    pub fn advance_to_verify(&mut self) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Dev)?;
        self.phase = HddPhase::Verify;
        Ok(())
    }

    pub fn mark_done(&mut self) -> Result<(), HddError> {
        self.ensure_phase(HddPhase::Verify)?;
        self.phase = HddPhase::Done;
        Ok(())
    }

    /// Compuerta 4: `BACKTRACK` limpio invalida `spec_hash` y exige descartar worktree fallido.
    pub fn backtrack(&mut self, _reason: &str, to_diagnose: bool) -> Result<(), HddError> {
        if self.phase.is_terminal() {
            return Err(HddError::GateBlocked(
                "no se puede hacer backtrack desde un estado terminal".into(),
            ));
        }
        self.spec_hash = None;
        self.discard_worktree_required = true;
        self.backtrack_count = self.backtrack_count.saturating_add(1);
        self.incubate = None;
        self.phase = if to_diagnose {
            HddPhase::Diagnose
        } else {
            HddPhase::Design
        };
        Ok(())
    }

    /// Compuerta 5: `DECIDE` transversal para cerrar como `DECIDED_NO_BUILD`.
    pub fn decide_no_build(&mut self, _reason: &str) -> Result<(), HddError> {
        if self.phase.is_terminal() {
            return Err(HddError::GateBlocked(
                "flujo ya está en estado terminal".into(),
            ));
        }
        self.phase = HddPhase::DecidedNoBuild;
        Ok(())
    }

    /// Compuerta 5: tope duro de rondas de revisión automática (`<= 3`).
    pub fn record_auto_review_round(&mut self) -> Result<(), HddError> {
        self.auto_review_rounds = self.auto_review_rounds.saturating_add(1);
        if self.auto_review_rounds > MAX_AUTO_REVIEW_ROUNDS {
            return Err(HddError::LimitExceeded(format!(
                "máximo de {MAX_AUTO_REVIEW_ROUNDS} rondas automáticas excedido"
            )));
        }
        Ok(())
    }

    /// Compuerta 5: tope duro de errores consecutivos (`<= 3`).
    pub fn record_consecutive_error(&mut self) -> Result<(), HddError> {
        self.consecutive_errors = self.consecutive_errors.saturating_add(1);
        if self.consecutive_errors > MAX_CONSECUTIVE_ERRORS {
            return Err(HddError::LimitExceeded(format!(
                "máximo de {MAX_CONSECUTIVE_ERRORS} errores consecutivos excedido"
            )));
        }
        Ok(())
    }

    pub fn save_jsonl(&self, paths: &HddPaths) -> Result<(), HddError> {
        let line = serde_json::to_string(self).map_err(|e| HddError::Persistence(e.to_string()))?;
        atomic_write_private(&paths.state_jsonl, format!("{line}\n").as_bytes())
            .map_err(|e| HddError::Io(e.to_string()))
    }

    pub fn load_jsonl(paths: &HddPaths) -> Result<Self, HddError> {
        let raw =
            fs::read_to_string(&paths.state_jsonl).map_err(|e| HddError::Io(e.to_string()))?;
        let last = raw
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .ok_or_else(|| HddError::Persistence("workflow.jsonl vacío".into()))?;
        serde_json::from_str(last).map_err(|e| HddError::Persistence(e.to_string()))
    }

    /// Añade una idea al buzón `hammock-inbox.md` fuera del repo (`DP-017`).
    pub fn append_inbox(
        &self,
        paths: &HddPaths,
        idea: &str,
        redactor: &Redactor,
    ) -> Result<InboxEntry, HddError> {
        let clean = redactor.redact(idea.trim());
        if clean.is_empty() {
            return Err(HddError::ArtifactInvalid("idea de /inbox vacía".into()));
        }
        let entry = InboxEntry {
            timestamp_unix_ms: now_unix_ms(),
            idea_text: clean.clone(),
            target_problem_id: self.workflow_id.clone(),
        };
        if paths.inbox_path.exists() {
            let meta =
                fs::symlink_metadata(&paths.inbox_path).map_err(|e| HddError::Io(e.to_string()))?;
            if meta.file_type().is_symlink() {
                return Err(HddError::GateBlocked(
                    "hammock-inbox.md es un symlink y fue rechazado".into(),
                ));
            }
        }
        let mut content = fs::read_to_string(&paths.inbox_path).unwrap_or_default();
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str(&format!(
            "- [{}] ({}) {}\n",
            entry.timestamp_unix_ms, entry.target_problem_id, clean
        ));
        atomic_write_private(&paths.inbox_path, content.as_bytes())
            .map_err(|e| HddError::Io(e.to_string()))?;
        Ok(entry)
    }

    pub fn list_inbox(paths: &HddPaths) -> Vec<String> {
        fs::read_to_string(&paths.inbox_path)
            .unwrap_or_default()
            .lines()
            .map(ToString::to_string)
            .collect()
    }

    fn ensure_phase(&self, expected: HddPhase) -> Result<(), HddError> {
        if self.phase != expected {
            return Err(HddError::GateBlocked(format!(
                "se esperaba fase {} pero está en {}",
                expected.label(),
                self.phase.label()
            )));
        }
        Ok(())
    }
}
