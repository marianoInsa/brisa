//! Crítico Adversarial en ventana limpia y *Reasoning Sandwich* (`ADR-009`).

use super::{HddError, HddPhase};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CritiqueVerdict {
    Pass,
    Revise,
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdversarialCritiqueReport {
    pub spec_hash: String,
    pub complecting_findings: Vec<String>,
    pub all_green_column_detected: bool,
    pub missing_unknowns_detected: bool,
    pub spec_drift_detected: bool,
    pub overengineering_findings: Vec<String>,
    pub verdict: CritiqueVerdict,
    pub clean_window_verified: bool,
}

pub fn validate_critique(
    report: &AdversarialCritiqueReport,
    expected_spec_hash: &str,
) -> Result<(), HddError> {
    if !report.clean_window_verified {
        return Err(HddError::GateBlocked(
            "el Crítico Adversarial debe ejecutarse en ventana de contexto limpia".into(),
        ));
    }
    if report.spec_hash != expected_spec_hash {
        return Err(HddError::GateBlocked(
            "reporte del Crítico Adversarial no corresponde al spec_hash vigente".into(),
        ));
    }
    if report.all_green_column_detected
        || report.missing_unknowns_detected
        || report.spec_drift_detected
        || report.verdict != CritiqueVerdict::Pass
    {
        return Err(HddError::GateBlocked(format!(
            "Crítico Adversarial bloqueó la transición (verdict={:?})",
            report.verdict
        )));
    }
    Ok(())
}

/// *Reasoning Sandwich* (`ADR-009`): esfuerzo alto en análisis/crítica/verificación, acotado en `DEV`.
pub const fn reasoning_effort_for_phase(phase: HddPhase) -> &'static str {
    match phase {
        HddPhase::Diagnose | HddPhase::Direction | HddPhase::Verify => "high",
        HddPhase::Describe | HddPhase::Delimit | HddPhase::Design | HddPhase::Dev => "medium",
        HddPhase::Incubate | HddPhase::Done | HddPhase::DecidedNoBuild => "low",
    }
}
