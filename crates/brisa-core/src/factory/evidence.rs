//! Roles de fábrica, artefacto de evidencia compacto y bloqueo de escritura del Coordinador (`ADR-006`, `ADR-010`, `OPT-017`).

use crate::security::WriteGatePolicy;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Presupuesto máximo para `EvidenceArtifact` serializado (`OPT-017`).
pub const MAX_EVIDENCE_ARTIFACT_BYTES: usize = 16 * 1024;

/// Roles declarativos de la Fábrica Autónoma (`ADR-006` adenda `ADR-010`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryRole {
    Coordinator,
    Intake,
    Scout,
    Explorer,
    Implementer,
    TestAuthor,
    Verifier,
    AdversarialReviewer,
    Cleanup,
}

impl FactoryRole {
    /// Indica si el rol tiene permiso de escritura sobre código fuente del proyecto.
    /// `Coordinator`, `Intake`, `Scout`, `Explorer`, `Verifier` y `AdversarialReviewer` nunca escriben código.
    pub const fn can_write_source(self) -> bool {
        matches!(self, Self::Implementer | Self::TestAuthor | Self::Cleanup)
    }

    /// Indica si el rol es estrictamente de solo lectura sobre el workspace.
    pub const fn is_read_only(self) -> bool {
        matches!(
            self,
            Self::Scout | Self::Explorer | Self::Verifier | Self::AdversarialReviewer
        )
    }
}

/// Artefacto de evidencia compacto vinculado al `HEAD` exacto (`OPT-017`, `ADR-006`, `ADR-010`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceArtifact {
    pub order_id: String,
    pub head_sha: String,
    pub files_changed: usize,
    pub lines_added: usize,
    pub lines_removed: usize,
    pub risk_zone: String,
    pub e2e_passed: bool,
    pub invariants_passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holdout_passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_survived: Option<u32>,
    pub cross_model_verdict: String,
    #[serde(default)]
    pub trace_paths: Vec<String>,
    pub created_at_unix: u64,
}

impl EvidenceArtifact {
    pub fn validate_budget_str(&self) -> Result<(), String> {
        if self.head_sha.trim().is_empty() {
            return Err("EvidenceArtifact requiere head_sha no vacío".into());
        }
        let encoded = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if encoded.len() > MAX_EVIDENCE_ARTIFACT_BYTES {
            return Err(format!(
                "EvidenceArtifact excede {} bytes ({})",
                MAX_EVIDENCE_ARTIFACT_BYTES,
                encoded.len()
            ));
        }
        Ok(())
    }

    pub fn matches_head(&self, sha: &str) -> bool {
        !self.head_sha.is_empty() && self.head_sha == sha
    }

    pub fn is_verification_green(&self) -> bool {
        self.e2e_passed
            && self.invariants_passed
            && self.holdout_passed != Some(false)
            && self.mutation_survived.unwrap_or(0) == 0
    }
}

/// Gate de seguridad que prohíbe al rol Coordinador escribir código o ejecutar comandos mutantes (`ADR-010`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CoordinatorNoWriteGate;

impl WriteGatePolicy for CoordinatorNoWriteGate {
    fn evaluate_write(
        &self,
        _workspace_root: &Path,
        rel_path: &Path,
        _old_content: Option<&str>,
        _new_content: &str,
    ) -> Result<(), String> {
        Err(format!(
            "Coordinador no codificador: escritura denegada sobre '{}'",
            rel_path.display()
        ))
    }

    fn evaluate_shell(&self, command: &str) -> Result<(), String> {
        Err(format!(
            "Coordinador no codificador: ejecución shell denegada ('{command}')"
        ))
    }
}
