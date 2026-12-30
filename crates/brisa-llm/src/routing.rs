//! Ruteo declarativo `Rol → Modelo/Presupuesto`, *fallback* tras fallos y selección *cross-model* (`ADR-009`, `ADR-010`).

use crate::canonical::ReasoningEffort;
use crate::ProviderFamily;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Roles operativos soportados en Modo Copiloto y Modo Autónomo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Copilot,
    Coordinator,
    Intake,
    Scout,
    Explorer,
    Implementer,
    Verifier,
    AdversarialReviewer,
    Cleanup,
}

/// Especificación de proveedor, modelo y esfuerzo de razonamiento asignado a un rol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSlot {
    pub provider_id: String,
    pub family: ProviderFamily,
    pub model: String,
    pub reasoning: ReasoningEffort,
}

/// Política de ruteo por rol con modelo alternativo de respaldo y cuota de presupuesto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleRoutePolicy {
    pub primary: ModelSlot,
    pub fallback: Option<ModelSlot>,
    pub failure_threshold: u8,
    pub token_budget_share_pct: u8,
}

impl RoleRoutePolicy {
    pub fn new(
        primary: ModelSlot,
        fallback: Option<ModelSlot>,
        token_budget_share_pct: u8,
    ) -> Self {
        Self {
            primary,
            fallback,
            failure_threshold: 2,
            token_budget_share_pct,
        }
    }
}

/// Tabla declarativa `Rol → Política de Modelo/Presupuesto`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleModelRouting {
    pub routes: BTreeMap<AgentRole, RoleRoutePolicy>,
}

impl RoleModelRouting {
    pub fn insert(&mut self, role: AgentRole, policy: RoleRoutePolicy) {
        self.routes.insert(role, policy);
    }

    pub fn policy_for(&self, role: AgentRole) -> Option<&RoleRoutePolicy> {
        self.routes.get(&role)
    }

    /// Devuelve el porcentaje combinado asignado a verificación + revisión adversarial (`ADR-010`).
    pub fn verification_budget_pct(&self) -> u16 {
        let v = self
            .routes
            .get(&AgentRole::Verifier)
            .map(|p| u16::from(p.token_budget_share_pct))
            .unwrap_or(0);
        let r = self
            .routes
            .get(&AgentRole::AdversarialReviewer)
            .map(|p| u16::from(p.token_budget_share_pct))
            .unwrap_or(0);
        v + r
    }
}

/// Rastreador de fallos consecutivos por `(role, target_id)` para *fallback* automático (`ADR-010`).
#[derive(Debug, Default, Clone)]
pub struct FailureTracker {
    consecutive_failures: BTreeMap<(AgentRole, String), u8>,
}

impl FailureTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_failure(&mut self, role: AgentRole, target_id: impl Into<String>) -> u8 {
        let count = self
            .consecutive_failures
            .entry((role, target_id.into()))
            .or_insert(0);
        *count = count.saturating_add(1);
        *count
    }

    pub fn record_success(&mut self, role: AgentRole, target_id: &str) {
        self.consecutive_failures
            .remove(&(role, target_id.to_string()));
    }

    pub fn consecutive_count(&self, role: AgentRole, target_id: &str) -> u8 {
        self.consecutive_failures
            .get(&(role, target_id.to_string()))
            .copied()
            .unwrap_or(0)
    }

    /// Resuelve el `ModelSlot` activo, conmutando a `fallback` al alcanzar `failure_threshold`.
    pub fn resolve_slot<'a>(
        &self,
        routing: &'a RoleModelRouting,
        role: AgentRole,
        target_id: &str,
    ) -> Option<&'a ModelSlot> {
        let policy = routing.policy_for(role)?;
        let failures = self.consecutive_count(role, target_id);
        if failures >= policy.failure_threshold {
            if let Some(ref fb) = policy.fallback {
                return Some(fb);
            }
        }
        Some(&policy.primary)
    }
}

/// Selector de modelo independiente para Crítico Adversarial y *Adversarial Reviewer* (`ADR-009`, `ADR-010`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CrossModelSelector;

impl CrossModelSelector {
    /// Prioriza distinta `ProviderFamily`; si no hay disponible, elige distinto `model` o `provider_id`.
    pub fn select_independent<'a>(
        implementer: &ModelSlot,
        candidates: &'a [ModelSlot],
    ) -> Option<&'a ModelSlot> {
        if let Some(diff_family) = candidates.iter().find(|c| c.family != implementer.family) {
            return Some(diff_family);
        }
        candidates
            .iter()
            .find(|c| c.model != implementer.model || c.provider_id != implementer.provider_id)
    }
}
