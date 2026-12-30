//! Router de Playbooks, ruteo declarativo Rol -> Modelo/Presupuesto y fallback automático (`ADR-010`, `RF-034`).

use crate::factory::evidence::FactoryRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybookKind {
    BugFix,
    Feature,
    Refactoring,
    Perf,
    Hillclimb,
    RuntimeTraceForensics,
    Prototype,
    Babysit,
    Shipping,
    WorktreeCleanup,
    OpeningPr,
}

pub fn route_playbook(title: &str, labels: &[String], has_pr_stack: bool) -> PlaybookKind {
    let lower = title.to_ascii_lowercase();
    let has_label = |needle: &str| labels.iter().any(|l| l.eq_ignore_ascii_case(needle));

    if has_pr_stack || has_label("shipping") || lower.contains("stack pr") {
        return PlaybookKind::Shipping;
    }
    if has_label("babysit") || lower.contains("babysit") {
        return PlaybookKind::Babysit;
    }
    if has_label("hillclimb") || lower.contains("hillclimb") || lower.contains("benchmark") {
        return PlaybookKind::Hillclimb;
    }
    if has_label("forensics") || lower.contains("trace") || lower.contains("crash") {
        return PlaybookKind::RuntimeTraceForensics;
    }
    if has_label("perf") || lower.contains("latenc") || lower.contains("optimiz") {
        return PlaybookKind::Perf;
    }
    if has_label("bug") || lower.contains("fix") || lower.contains("bug") {
        return PlaybookKind::BugFix;
    }
    if has_label("refactor") || lower.contains("refactor") {
        return PlaybookKind::Refactoring;
    }
    if has_label("cleanup") || lower.contains("cleanup") {
        return PlaybookKind::WorktreeCleanup;
    }
    if has_label("prototype") || lower.contains("prototip") {
        return PlaybookKind::Prototype;
    }
    if has_label("pr") || lower.contains("opening-a-pr") {
        return PlaybookKind::OpeningPr;
    }
    PlaybookKind::Feature
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleModelBudget {
    pub provider: String,
    pub model: String,
    pub fallback_provider: Option<String>,
    pub fallback_model: Option<String>,
    pub budget_share_pct: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleRoutingConfig {
    pub routes: BTreeMap<String, RoleModelBudget>,
}

impl Default for RoleRoutingConfig {
    fn default() -> Self {
        let mut routes = BTreeMap::new();
        routes.insert(
            "coordinator".into(),
            RoleModelBudget {
                provider: "anthropic".into(),
                model: "claude-sonnet-4".into(),
                fallback_provider: Some("openai".into()),
                fallback_model: Some("gpt-4.1".into()),
                budget_share_pct: 10,
            },
        );
        routes.insert(
            "implementer".into(),
            RoleModelBudget {
                provider: "openai".into(),
                model: "gpt-4.1".into(),
                fallback_provider: Some("anthropic".into()),
                fallback_model: Some("claude-sonnet-4".into()),
                budget_share_pct: 35,
            },
        );
        routes.insert(
            "verifier".into(),
            RoleModelBudget {
                provider: "anthropic".into(),
                model: "claude-sonnet-4".into(),
                fallback_provider: Some("gemini".into()),
                fallback_model: Some("gemini-2.5-pro".into()),
                budget_share_pct: 35,
            },
        );
        routes.insert(
            "adversarial_reviewer".into(),
            RoleModelBudget {
                provider: "gemini".into(),
                model: "gemini-2.5-pro".into(),
                fallback_provider: Some("anthropic".into()),
                fallback_model: Some("claude-sonnet-4".into()),
                budget_share_pct: 20,
            },
        );
        Self { routes }
    }
}

impl RoleRoutingConfig {
    /// Porcentaje de presupuesto reservado a verificación y revisión adversarial (`>= 50%`, `ADR-010`).
    pub fn verification_budget_share_pct(&self) -> u8 {
        let v = self
            .routes
            .get("verifier")
            .map(|r| r.budget_share_pct)
            .unwrap_or(0);
        let a = self
            .routes
            .get("adversarial_reviewer")
            .map(|r| r.budget_share_pct)
            .unwrap_or(0);
        v.saturating_add(a)
    }

    pub fn for_role(&self, role: FactoryRole) -> Option<&RoleModelBudget> {
        let key = match role {
            FactoryRole::Coordinator => "coordinator",
            FactoryRole::Intake => "intake",
            FactoryRole::Scout => "scout",
            FactoryRole::Explorer => "explorer",
            FactoryRole::Implementer => "implementer",
            FactoryRole::TestAuthor => "test_author",
            FactoryRole::Verifier => "verifier",
            FactoryRole::AdversarialReviewer => "adversarial_reviewer",
            FactoryRole::Cleanup => "cleanup",
        };
        self.routes.get(key)
    }
}

/// Rastrea fallos consecutivos sobre un mismo objetivo y activa fallback tras `2` fallos (`ADR-010`).
#[derive(Debug, Default)]
pub struct ModelFallbackTracker {
    failures: BTreeMap<String, u32>,
}

impl ModelFallbackTracker {
    pub fn record_failure(&mut self, objective_key: &str) -> bool {
        let count = self.failures.entry(objective_key.to_string()).or_insert(0);
        *count = count.saturating_add(1);
        *count >= 2
    }

    pub fn record_success(&mut self, objective_key: &str) {
        self.failures.remove(objective_key);
    }

    pub fn should_use_fallback(&self, objective_key: &str) -> bool {
        self.failures.get(objective_key).copied().unwrap_or(0) >= 2
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrStackItem {
    pub pr_id: String,
    pub green: bool,
}

/// Devuelve el prefijo verde contiguo *bottom-up* para aterrizaje de stacks de PRs (`ADR-010`).
pub fn contiguous_green_shipping_prefix(stack: &[PrStackItem]) -> Vec<String> {
    let mut out = Vec::new();
    for item in stack {
        if !item.green {
            break;
        }
        out.push(item.pr_id.clone());
    }
    out
}
