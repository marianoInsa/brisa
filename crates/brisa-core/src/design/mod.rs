//! Motor HDD (Hammock-Driven Development) en Modo Copiloto (`KB-039`, `ADR-009`, `DP-017`, `DP-018`).

pub mod artifacts;
pub mod critic;
pub mod gate;
pub mod matrix;
pub mod pipeline;
pub mod state;

pub use artifacts::{
    DescribeArtifact, DesignPlanArtifact, DiagnoseArtifact, GlossaryEntry, InboxEntry,
    ProblemStatementArtifact, ProgressHandoffArtifact, ReflectiveHeader, UseCaseItem,
    UseCasesArtifact, WorkType,
};
pub use critic::{
    reasoning_effort_for_phase, validate_critique, AdversarialCritiqueReport, CritiqueVerdict,
};
pub use gate::{HddGateSnapshot, SharedHddWriteGate};
pub use matrix::{
    validate_decision_matrix, CandidateApproach, DecisionMatrixArtifact, JudgmentTag, MatrixCell,
};
pub use pipeline::{
    suggest_hdd_escalation, CognitivePipeline, HddEscalationHint, MAX_COGNITIVE_FLOWS,
};
pub use state::{HddWorkflow, IncubateCheckpoint};

use crate::platform::{atomic_write_private, canonical_repo_hash, ensure_private_dir};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Tres perfiles de triaje por riesgo en Modo Copiloto (`DP-018`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HddProfile {
    #[default]
    Fast,
    Standard,
    Deep,
}

impl HddProfile {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fast => "Rapido",
            Self::Standard => "Estandar",
            Self::Deep => "Profundo",
        }
    }

    pub const fn next_cycle(self) -> Self {
        match self {
            Self::Fast => Self::Standard,
            Self::Standard => Self::Deep,
            Self::Deep => Self::Fast,
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fast" | "rapido" | "rápido" => Some(Self::Fast),
            "std" | "standard" | "estandar" | "estándar" => Some(Self::Standard),
            "deep" | "profundo" => Some(Self::Deep),
            _ => None,
        }
    }
}

/// Máquina de 10 estados del Motor HDD (`ADR-009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HddPhase {
    #[default]
    Describe,
    Diagnose,
    Delimit,
    Direction,
    Incubate,
    Design,
    Dev,
    Verify,
    Done,
    DecidedNoBuild,
}

impl HddPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Describe => "DESCRIBE",
            Self::Diagnose => "DIAGNOSE",
            Self::Delimit => "DELIMIT",
            Self::Direction => "DIRECTION",
            Self::Incubate => "INCUBATE",
            Self::Design => "DESIGN",
            Self::Dev => "DEV",
            Self::Verify => "VERIFY",
            Self::Done => "DONE",
            Self::DecidedNoBuild => "DECIDED_NO_BUILD",
        }
    }

    pub const fn is_pre_dev(self) -> bool {
        matches!(
            self,
            Self::Describe
                | Self::Diagnose
                | Self::Delimit
                | Self::Direction
                | Self::Incubate
                | Self::Design
        )
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::DecidedNoBuild)
    }
}

/// Rutas de almacenamiento HDD fuera del repositorio (`DP-017`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HddPaths {
    pub design_dir: PathBuf,
    pub scratch_dir: PathBuf,
    pub inbox_path: PathBuf,
    pub state_jsonl: PathBuf,
}

impl HddPaths {
    pub fn resolve(
        brisa_data_dir: &Path,
        workspace_root: &Path,
        problem_id: &str,
    ) -> Result<Self, HddError> {
        let safe_id = sanitize_problem_id(problem_id)?;
        let repo_hash =
            canonical_repo_hash(workspace_root).map_err(|e| HddError::Io(e.to_string()))?;
        let base = brisa_data_dir.join("projects").join(repo_hash);
        let design_dir = base.join("design").join(&safe_id);
        let scratch_dir = base.join("scratch").join(&safe_id);
        ensure_private_dir(&design_dir).map_err(|e| HddError::Io(e.to_string()))?;
        ensure_private_dir(&scratch_dir).map_err(|e| HddError::Io(e.to_string()))?;
        Ok(Self {
            inbox_path: design_dir.join("hammock-inbox.md"),
            state_jsonl: design_dir.join("workflow.jsonl"),
            design_dir,
            scratch_dir,
        })
    }
}

fn sanitize_problem_id(raw: &str) -> Result<String, HddError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(HddError::ArtifactInvalid(format!(
            "problem_id inválido: '{raw}'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Exporta artefactos aprobados (nunca `scratch/`) a `docs/design/<id>/` bajo `/design export` (`DP-017`).
pub fn export_design_to_repo(
    paths: &HddPaths,
    workspace_root: &Path,
    problem_id: &str,
) -> Result<PathBuf, HddError> {
    let safe_id = sanitize_problem_id(problem_id)?;
    let target_dir = workspace_root.join("docs").join("design").join(safe_id);
    fs::create_dir_all(&target_dir).map_err(|e| HddError::Io(e.to_string()))?;
    for entry in fs::read_dir(&paths.design_dir).map_err(|e| HddError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| HddError::Io(e.to_string()))?;
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".md") || name.ends_with(".json") {
                    let bytes = fs::read(&path).map_err(|e| HddError::Io(e.to_string()))?;
                    atomic_write_private(&target_dir.join(name), &bytes)
                        .map_err(|e| HddError::Io(e.to_string()))?;
                }
            }
        }
    }
    Ok(target_dir)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HddError {
    GateBlocked(String),
    ArtifactInvalid(String),
    MatrixInvalid(String),
    BacktrackRequired(String),
    PipelineFull(String),
    LimitExceeded(String),
    Io(String),
    Persistence(String),
}

impl fmt::Display for HddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GateBlocked(m) => write!(f, "compuerta HDD bloqueada: {m}"),
            Self::ArtifactInvalid(m) => write!(f, "artefacto HDD inválido: {m}"),
            Self::MatrixInvalid(m) => write!(f, "matriz de decisión inválida: {m}"),
            Self::BacktrackRequired(m) => write!(f, "backtrack HDD requerido: {m}"),
            Self::PipelineFull(m) => write!(f, "pipeline cognitivo lleno: {m}"),
            Self::LimitExceeded(m) => write!(f, "límite externo HDD excedido: {m}"),
            Self::Io(m) => write!(f, "error E/S HDD: {m}"),
            Self::Persistence(m) => write!(f, "persistencia HDD: {m}"),
        }
    }
}

impl std::error::Error for HddError {}
