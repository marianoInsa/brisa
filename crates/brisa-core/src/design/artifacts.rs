//! Esquema y validación de los 9 artefactos HDD con cabecera reflexiva de 4 preguntas (`ADR-009`).

use super::HddError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PENDING_DESIGN_MARKER: &str = "PENDING_DESIGN";

/// Cabecera reflexiva obligatoria en artefactos de fase (`01..07`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectiveHeader {
    pub what_we_know: Vec<String>,
    pub what_we_need_to_know: Vec<String>,
    pub where_we_are_at: String,
    pub where_we_are_going: String,
}

impl ReflectiveHeader {
    pub fn validate(&self) -> Result<(), HddError> {
        if self.what_we_know.is_empty()
            || self.what_we_need_to_know.is_empty()
            || self.where_we_are_at.trim().is_empty()
            || self.where_we_are_going.trim().is_empty()
        {
            return Err(HddError::ArtifactInvalid(
                "cabecera reflexiva incompleta: las 4 preguntas son obligatorias".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlossaryStatus {
    Active,
    Deprecated,
}

/// 1. `glossary.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub term: String,
    pub succinct_definition: String,
    pub forbidden_aliases: Vec<String>,
    pub status: GlossaryStatus,
    pub last_verified_commit: String,
}

const EMBEDDED_SOLUTION_MARKERS: &[&str] = &[
    "implementar con ",
    "usar redis",
    "usar postgres",
    "refactorizar a ",
    "cambiar a ",
    "use redis",
    "implement with ",
    "rewrite in ",
];

/// 2. `01-describe.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeArtifact {
    pub header: ReflectiveHeader,
    pub paragraph: String,
}

impl DescribeArtifact {
    pub fn validate(&self) -> Result<(), HddError> {
        self.header.validate()?;
        let trimmed = self.paragraph.trim();
        if trimmed.is_empty() || trimmed.contains("\n\n") {
            return Err(HddError::ArtifactInvalid(
                "01-describe.md debe ser un párrafo único no vacío".into(),
            ));
        }
        let lower = trimmed.to_ascii_lowercase();
        let has_attribution = lower.contains(" dice ")
            || lower.contains(" says ")
            || lower.contains(" reporta ")
            || lower.contains(" reports ");
        if !has_attribution {
            return Err(HddError::ArtifactInvalid(
                "01-describe.md exige atribución explícita de síntomas ('X dice Y')".into(),
            ));
        }
        for marker in EMBEDDED_SOLUTION_MARKERS {
            if lower.contains(marker) {
                return Err(HddError::ArtifactInvalid(format!(
                    "01-describe.md contiene solución incrustada ('{marker}')"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkType {
    Bug,
    CapabilityGap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HypothesisExperiment {
    pub hypothesis: String,
    pub prewritten_result_template: String,
    pub scratch_experiment_path: String,
    pub executed: bool,
}

/// 3. `02-diagnose.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnoseArtifact {
    pub header: ReflectiveHeader,
    pub work_type: WorkType,
    pub known_facts: Vec<String>,
    pub context_and_scale: String,
    pub explicit_constraints: Vec<String>,
    pub unstated_requirements: Vec<String>,
    pub known_unknowns: Vec<String>,
    pub hypotheses_and_experiments: Vec<HypothesisExperiment>,
    pub codebase_evidence_refs: Vec<String>,
    pub prior_art_critique: String,
}

impl DiagnoseArtifact {
    pub fn validate(&self) -> Result<(), HddError> {
        self.header.validate()?;
        if self.known_facts.is_empty() || self.explicit_constraints.is_empty() {
            return Err(HddError::ArtifactInvalid(
                "02-diagnose.md requiere hechos conocidos y restricciones explícitas".into(),
            ));
        }
        let all_text = format!("{} {}", self.known_facts.join(" "), self.context_and_scale)
            .to_ascii_lowercase();
        if all_text.contains("no tenemos la funcionalidad")
            || all_text.contains("we don't have feature")
        {
            return Err(HddError::ArtifactInvalid(
                "02-diagnose.md rechaza framing 'no tenemos la funcionalidad X'".into(),
            ));
        }
        let has_unknown_marker = self.known_unknowns.iter().any(|u| u.contains('?'));
        if self.known_unknowns.is_empty() || !has_unknown_marker {
            return Err(HddError::ArtifactInvalid(
                "02-diagnose.md exige al menos un marcador '?' en known_unknowns".into(),
            ));
        }
        if self.work_type == WorkType::Bug {
            let valid_exp = self.hypotheses_and_experiments.iter().any(|e| {
                e.executed
                    && !e.prewritten_result_template.trim().is_empty()
                    && !e.scratch_experiment_path.trim().is_empty()
            });
            if !valid_exp {
                return Err(HddError::ArtifactInvalid(
                    "work_type == Bug exige experimento ejecutado con plantilla previa y ruta scratch"
                        .into(),
                ));
            }
        }
        Ok(())
    }
}

/// 4. `03-problem-statement.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemStatementArtifact {
    pub header: ReflectiveHeader,
    pub symptom_to_problem_title: String,
    pub problem_statement_succinct: String,
    pub explicitly_out_of_scope: Vec<String>,
    pub approved_by_human: bool,
    pub approved_at: Option<u64>,
    pub spec_hash: String,
}

impl ProblemStatementArtifact {
    pub fn compute_spec_hash(&self) -> String {
        let canonical = format!(
            "{}|{}|{}",
            self.symptom_to_problem_title.trim(),
            self.problem_statement_succinct.trim(),
            self.explicitly_out_of_scope.join(";")
        );
        let digest = Sha256::digest(canonical.as_bytes());
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    pub fn validate_for_delimit(&self) -> Result<(), HddError> {
        self.header.validate()?;
        if self.symptom_to_problem_title.trim().is_empty()
            || self.problem_statement_succinct.trim().is_empty()
            || self.explicitly_out_of_scope.is_empty()
        {
            return Err(HddError::ArtifactInvalid(
                "03-problem-statement.md incompleto".into(),
            ));
        }
        if !self.approved_by_human {
            return Err(HddError::GateBlocked(
                "DELIMIT -> DIRECTION exige aprobación humana explícita".into(),
            ));
        }
        Ok(())
    }
}

/// 5. `04-use-cases.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseCaseItem {
    pub id: String,
    pub what_user_accomplishes: String,
    pub how_mechanism: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseCasesArtifact {
    pub header: ReflectiveHeader,
    pub items: Vec<UseCaseItem>,
}

impl UseCasesArtifact {
    pub fn validate_pre_design(&self) -> Result<(), HddError> {
        self.header.validate()?;
        if self.items.is_empty() {
            return Err(HddError::ArtifactInvalid(
                "04-use-cases.md requiere al menos un caso de uso".into(),
            ));
        }
        for item in &self.items {
            if item.what_user_accomplishes.trim().is_empty() {
                return Err(HddError::ArtifactInvalid(
                    "what_user_accomplishes vacío".into(),
                ));
            }
            if item.how_mechanism != PENDING_DESIGN_MARKER {
                return Err(HddError::ArtifactInvalid(format!(
                    "caso '{}' debe mantener how_mechanism == '{}' antes de DESIGN",
                    item.id, PENDING_DESIGN_MARKER
                )));
            }
        }
        Ok(())
    }

    pub fn validate_for_dev(&self) -> Result<(), HddError> {
        self.header.validate()?;
        for item in &self.items {
            if item.how_mechanism.trim().is_empty() || item.how_mechanism == PENDING_DESIGN_MARKER {
                return Err(HddError::ArtifactInvalid(format!(
                    "caso '{}' aún tiene how_mechanism pendiente antes de DEV",
                    item.id
                )));
            }
        }
        Ok(())
    }
}

/// 7. `06-design-plan.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignPlanArtifact {
    pub header: ReflectiveHeader,
    pub selected_approach_id: String,
    pub problem_statement_hash: String,
    pub module_boundaries: Vec<String>,
    pub public_contracts_and_invariants: Vec<String>,
    pub files_to_modify: Vec<String>,
    pub use_case_how_mappings: Vec<(String, String)>,
    pub external_verification_commands: Vec<String>,
    pub backtrack_triggers: Vec<String>,
}

impl DesignPlanArtifact {
    pub fn validate(&self, expected_spec_hash: &str) -> Result<(), HddError> {
        self.header.validate()?;
        if self.problem_statement_hash != expected_spec_hash {
            return Err(HddError::GateBlocked(
                "06-design-plan.md no referencia el spec_hash vigente (posible deriva)".into(),
            ));
        }
        if self.files_to_modify.is_empty()
            || self.external_verification_commands.is_empty()
            || self.backtrack_triggers.is_empty()
        {
            return Err(HddError::ArtifactInvalid(
                "06-design-plan.md requiere files_to_modify, external_verification_commands y backtrack_triggers"
                    .into(),
            ));
        }
        for (uc_id, how) in &self.use_case_how_mappings {
            if how.trim().is_empty() || how == PENDING_DESIGN_MARKER {
                return Err(HddError::ArtifactInvalid(format!(
                    "06-design-plan.md deja How incompleto para '{uc_id}'"
                )));
            }
        }
        Ok(())
    }
}

/// 8. `07-progress-handoff.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressHandoffArtifact {
    pub header: ReflectiveHeader,
    pub spec_hash: String,
    pub completed_units: Vec<String>,
    pub git_commit_shas: Vec<String>,
    pub current_blocker: Option<String>,
    pub open_assumptions: Vec<String>,
    pub next_atomic_step: String,
}

/// 9. `hammock-inbox.md`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxEntry {
    pub timestamp_unix_ms: u64,
    pub idea_text: String,
    pub target_problem_id: String,
}
