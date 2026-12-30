//! Motor de aprendizaje proactivo y gestión de habilidades (`ADR-005`).

use serde::{Deserialize, Serialize};

/// Ámbito de almacenamiento de habilidades con orden de precedencia (`DP-005`, `DP-006`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    Global = 1,
    Project = 2,
    RepoPrivate = 3,
}

/// Estado del ciclo de vida de una habilidad aprobada (`DP-005`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    Active,
    Disabled,
    NeedsReview,
}

/// Métricas agregadas expuestas al Panel Autónomo (`RF-021`, `RF-022`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LearnMetricsSnapshot {
    pub autonomy_rate_pct: f32,
    pub corrections_per_session: f32,
    pub skill_effectiveness_pct: f32,
    pub active_skills_count: usize,
    pub pending_drafts_count: usize,
    pub needs_review_count: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_precedence_matches_dp005() {
        assert!(SkillScope::RepoPrivate > SkillScope::Project);
        assert!(SkillScope::Project > SkillScope::Global);
    }
}
