//! Compuerta Pre-Flight para `auto-land` y Cortacircuitos (`FactoryCircuitBreaker`) (`ADR-010`, `RF-038`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoLandMode {
    #[default]
    Supervised,
    AutoLand,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreFlightInput {
    pub verify_skill_configured: bool,
    pub proof_bar_green: bool,
    pub head_evidence_valid: bool,
    pub protected_zones_active: bool,
    pub touches_protected_zone: bool,
    pub ratchet_rules_active: bool,
    pub diff_lines: usize,
    pub max_diff_lines: usize,
    pub max_quota_pct: u8,
    pub has_429: bool,
    pub circuit_breaker_open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreFlightVerdict {
    pub allowed: bool,
    pub blocking_reasons: Vec<String>,
}

pub struct PreFlightGate;

impl PreFlightGate {
    pub fn evaluate(input: &PreFlightInput) -> PreFlightVerdict {
        let mut reasons = Vec::new();

        // Prerrequisito A: Verificación activa + Proof Bar + evidencia fresca por HEAD.
        if !input.verify_skill_configured {
            reasons.push("Prerrequisito A: falta habilidad verify-* configurada".into());
        }
        if !input.proof_bar_green {
            reasons.push("Prerrequisito A: Proof Bar de verify-* no está en verde".into());
        }
        if !input.head_evidence_valid {
            reasons.push("Prerrequisito A: falta EvidenceArtifact fresco del HEAD exacto".into());
        }

        // Prerrequisito B: Zonas Protegidas + reglas ratchet + topes de seguridad.
        if !input.protected_zones_active {
            reasons.push("Prerrequisito B: ProtectedZonesPolicy no está activa".into());
        }
        if input.touches_protected_zone {
            reasons
                .push("Prerrequisito B: toca Zonas Protegidas (desviado a decisión humana)".into());
        }
        if !input.ratchet_rules_active {
            reasons.push("Prerrequisito B: faltan reglas ratchet activas".into());
        }
        if input.diff_lines > input.max_diff_lines {
            reasons.push(format!(
                "diff excede tope ({} > {} líneas)",
                input.diff_lines, input.max_diff_lines
            ));
        }
        if input.has_429 || input.max_quota_pct >= 95 {
            reasons.push(format!(
                "cuota crítica ({}%, 429={}): auto-land bloqueado",
                input.max_quota_pct, input.has_429
            ));
        }
        if input.circuit_breaker_open {
            reasons.push("Circuit Breaker de fábrica abierto".into());
        }

        PreFlightVerdict {
            allowed: reasons.is_empty(),
            blocking_reasons: reasons,
        }
    }
}

/// Cortacircuitos (`ADR-010`): abre tras `>= 3` fallos consecutivos o reversión detectada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactoryCircuitBreaker {
    pub mode: AutoLandMode,
    pub consecutive_failures: u32,
    pub failure_threshold: u32,
    pub open: bool,
    pub open_reason: Option<String>,
    pub osc_alert_pending: bool,
}

impl Default for FactoryCircuitBreaker {
    fn default() -> Self {
        Self {
            mode: AutoLandMode::Supervised,
            consecutive_failures: 0,
            failure_threshold: 3,
            open: false,
            open_reason: None,
            osc_alert_pending: false,
        }
    }
}

impl FactoryCircuitBreaker {
    pub fn record_failure(&mut self, reason: &str) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= self.failure_threshold {
            self.trip(format!(
                "Circuit Breaker abierto tras {} fallos consecutivos: {reason}",
                self.consecutive_failures
            ));
        }
    }

    pub fn record_reversion(&mut self, order_id: &str) {
        self.trip(format!(
            "Circuit Breaker abierto por reversión detectada en '{order_id}'"
        ));
    }

    pub fn record_success(&mut self) {
        if !self.open {
            self.consecutive_failures = 0;
        }
    }

    pub fn reset_by_human(&mut self) {
        self.open = false;
        self.consecutive_failures = 0;
        self.open_reason = None;
        self.osc_alert_pending = false;
    }

    fn trip(&mut self, reason: String) {
        self.open = true;
        self.mode = AutoLandMode::Supervised;
        self.open_reason = Some(reason);
        self.osc_alert_pending = true;
    }
}
