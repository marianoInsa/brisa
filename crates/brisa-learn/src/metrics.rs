//! Métricas evolutivas y ciclo de vida de habilidades (`KB-029`, `DP-005`).

use crate::error::LearnError;
use crate::extractor::DAY_MS;
use crate::monitor::LearnMonitor;
use crate::private_fs::{
    ensure_private_state_parents, verify_after_write, verify_private_state_path,
};
use crate::LearnMetricsSnapshot;
use crate::SkillStatus;
use brisa_core::platform::{atomic_write_private, canonical_repo_hash, FileLockGuard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const METRICS_SCHEMA_VERSION: u32 = 1;
pub const NEEDS_REVIEW_UNUSED_SESSIONS: u64 = 20;
pub const NEEDS_REVIEW_INACTIVE_DAYS: u64 = 60;
pub const RECORRECTION_RATE_THRESHOLD_PCT: u64 = 30;

const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

fn default_schema() -> u32 {
    METRICS_SCHEMA_VERSION
}

/// Contadores mutables por habilidad (viven fuera del repo, `DP-014`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCounters {
    #[serde(default)]
    pub invocations: u64,
    #[serde(default)]
    pub sessions_used: u64,
    #[serde(default)]
    pub last_used_unix_ms: u64,
    #[serde(default)]
    pub recorrections: u64,
    #[serde(default)]
    pub needs_review: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub created_at_ms: u64,
    #[serde(default)]
    pub used_sessions: BTreeSet<String>,
    #[serde(default)]
    pub managed: bool,
    #[serde(default)]
    pub managed_sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAggregates {
    #[serde(default)]
    pub sessions_total: u64,
    #[serde(default)]
    pub autonomous_sessions: u64,
    #[serde(default)]
    pub corrections_total: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SessionState {
    #[serde(default)]
    ts_unix_ms: u64,
    #[serde(default)]
    intervened: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillMetricsState {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub skills: BTreeMap<String, SkillCounters>,
    #[serde(default)]
    pub aggregates: ProjectAggregates,
    #[serde(default)]
    sessions: BTreeMap<String, SessionState>,
}

impl Default for SkillMetricsState {
    fn default() -> Self {
        Self {
            schema_version: METRICS_SCHEMA_VERSION,
            skills: BTreeMap::new(),
            aggregates: ProjectAggregates::default(),
            sessions: BTreeMap::new(),
        }
    }
}

/// Almacén privado de métricas en `<brisa_data_dir>/projects/<repo-hash>/skills-metrics.json`.
pub struct SkillMetricsStore {
    path: PathBuf,
    state: SkillMetricsState,
}

impl SkillMetricsStore {
    pub fn new(
        brisa_data_dir: impl Into<PathBuf>,
        workspace_root: &Path,
    ) -> Result<Self, LearnError> {
        let repo_hash = canonical_repo_hash(workspace_root)?;
        let path = metrics_path_for(&brisa_data_dir.into(), &repo_hash);
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, LearnError> {
        verify_private_state_path(path)?;
        let state = load_metrics_state(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            state,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn state(&self) -> &SkillMetricsState {
        &self.state
    }

    pub fn aggregates(&self) -> &ProjectAggregates {
        &self.state.aggregates
    }

    pub fn skills(&self) -> &BTreeMap<String, SkillCounters> {
        &self.state.skills
    }

    pub fn counters(&self, skill_id: &str) -> Option<&SkillCounters> {
        self.state.skills.get(skill_id)
    }

    pub fn skill_status(&self, skill_id: &str) -> SkillStatus {
        match self.state.skills.get(skill_id) {
            Some(counters) if counters.disabled => SkillStatus::Disabled,
            Some(counters) if counters.needs_review => SkillStatus::NeedsReview,
            _ => SkillStatus::Active,
        }
    }

    pub fn is_managed(&self, skill_id: &str) -> bool {
        self.state
            .skills
            .get(skill_id)
            .map(|counters| counters.managed)
            .unwrap_or(false)
    }

    fn lock_path(&self) -> PathBuf {
        self.path.with_file_name("skills-metrics.json.lock")
    }

    fn lock(&self) -> Result<FileLockGuard, LearnError> {
        ensure_private_state_parents(&self.path)?;
        Ok(FileLockGuard::acquire(&self.lock_path(), LOCK_TIMEOUT)?)
    }

    fn reload_locked(&mut self) -> Result<(), LearnError> {
        verify_private_state_path(&self.path)?;
        self.state = load_metrics_state(&self.path)?;
        Ok(())
    }

    /// Registra una skill aprobada limpiando banderas de revisión previas.
    pub fn register_skill(&mut self, skill_id: &str, now_ms: u64) -> Result<(), LearnError> {
        self.register_skill_with_hash(skill_id, now_ms, None)
    }

    /// Registra una skill aprobada junto al SHA-256 del `SKILL.md` escrito.
    pub fn register_skill_with_hash(
        &mut self,
        skill_id: &str,
        now_ms: u64,
        managed_sha256: Option<&str>,
    ) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let counters = self.state.skills.entry(skill_id.to_string()).or_default();
        if counters.created_at_ms == 0 {
            counters.created_at_ms = now_ms;
        }
        counters.disabled = false;
        counters.needs_review = false;
        counters.managed = true;
        counters.managed_sha256 = managed_sha256.map(str::to_string);
        self.save_unlocked()
    }

    /// Actualiza el hash gestionado tras una edición hecha por Brisa.
    pub fn update_managed_hash(&mut self, skill_id: &str, hash: &str) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let counters = self.state.skills.entry(skill_id.to_string()).or_default();
        counters.managed = true;
        counters.managed_sha256 = Some(hash.to_string());
        self.save_unlocked()
    }

    /// Registra una sesión nueva; idempotente por `session_id`.
    pub fn record_session(
        &mut self,
        session_id: &str,
        ts_unix_ms: u64,
    ) -> Result<bool, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        if self.state.sessions.contains_key(session_id) {
            return Ok(false);
        }
        self.state.sessions.insert(
            session_id.to_string(),
            SessionState {
                ts_unix_ms,
                intervened: false,
            },
        );
        self.state.aggregates.sessions_total += 1;
        self.state.aggregates.autonomous_sessions += 1;
        self.save_unlocked()?;
        Ok(true)
    }

    /// Registra sesión con skills aplicadas en la misma operación.
    pub fn record_session_with_skills(
        &mut self,
        session_id: &str,
        skills_used: &[String],
        ts_unix_ms: u64,
    ) -> Result<bool, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        if self.state.sessions.contains_key(session_id) {
            return Ok(false);
        }
        self.state.sessions.insert(
            session_id.to_string(),
            SessionState {
                ts_unix_ms,
                intervened: false,
            },
        );
        self.state.aggregates.sessions_total += 1;
        self.state.aggregates.autonomous_sessions += 1;
        for skill_id in skills_used {
            self.apply_skill_internal(skill_id, Some(session_id), ts_unix_ms);
        }
        self.save_unlocked()?;
        Ok(true)
    }

    /// Registra una intervención humana en la sesión; idempotente por sesión.
    pub fn record_intervention(
        &mut self,
        session_id: &str,
        ts_unix_ms: u64,
    ) -> Result<bool, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        if let Some(session) = self.state.sessions.get(session_id) {
            if session.intervened {
                return Ok(false);
            }
        } else {
            self.state.sessions.insert(
                session_id.to_string(),
                SessionState {
                    ts_unix_ms,
                    intervened: true,
                },
            );
            self.state.aggregates.sessions_total += 1;
            self.state.aggregates.corrections_total += 1;
            self.save_unlocked()?;
            return Ok(true);
        }

        if let Some(session) = self.state.sessions.get_mut(session_id) {
            session.intervened = true;
        }
        self.state.aggregates.autonomous_sessions =
            self.state.aggregates.autonomous_sessions.saturating_sub(1);
        self.state.aggregates.corrections_total += 1;
        self.save_unlocked()?;
        Ok(true)
    }

    /// Registra una aplicación de skill (incrementa invocaciones y sesiones distintas).
    pub fn record_skill_applied(
        &mut self,
        skill_id: &str,
        session_id: Option<&str>,
        ts_unix_ms: u64,
    ) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        self.apply_skill_internal(skill_id, session_id, ts_unix_ms);
        self.save_unlocked()
    }

    fn apply_skill_internal(&mut self, skill_id: &str, session_id: Option<&str>, ts: u64) {
        let counters = self.state.skills.entry(skill_id.to_string()).or_default();
        if counters.created_at_ms == 0 {
            counters.created_at_ms = ts;
        }
        counters.invocations += 1;
        counters.last_used_unix_ms = counters.last_used_unix_ms.max(ts);
        if let Some(sid) = session_id {
            if counters.used_sessions.insert(sid.to_string()) {
                counters.sessions_used += 1;
            }
        } else {
            counters.sessions_used += 1;
        }
    }

    /// Registra una re-corrección asociada a una skill aplicada.
    pub fn record_recorrection(
        &mut self,
        skill_id: &str,
        ts_unix_ms: u64,
    ) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let counters = self.state.skills.entry(skill_id.to_string()).or_default();
        if counters.created_at_ms == 0 {
            counters.created_at_ms = ts_unix_ms;
        }
        counters.recorrections += 1;
        self.save_unlocked()
    }

    /// Marca `needs_review` según umbrales (20 sesiones sin uso, 60 días, tasa >= 30%).
    pub fn evaluate_lifecycle(&mut self, now_ms: u64) -> Result<Vec<String>, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let sessions_total = self.state.aggregates.sessions_total;
        let session_ts: Vec<u64> = self
            .state
            .sessions
            .values()
            .map(|session| session.ts_unix_ms)
            .collect();
        let mut changed = false;

        for counters in self.state.skills.values_mut() {
            if counters.disabled {
                continue;
            }
            let reference = if counters.last_used_unix_ms > 0 {
                counters.last_used_unix_ms
            } else {
                counters.created_at_ms
            };
            let sessions_without_use = if counters.last_used_unix_ms > 0 {
                session_ts
                    .iter()
                    .filter(|ts| **ts > counters.last_used_unix_ms)
                    .count() as u64
            } else if counters.created_at_ms > 0 {
                session_ts
                    .iter()
                    .filter(|ts| **ts > counters.created_at_ms)
                    .count() as u64
            } else {
                sessions_total
            };
            let inactive_ms = if reference > 0 {
                now_ms.saturating_sub(reference)
            } else {
                0
            };
            let high_recorrection = counters.invocations > 0
                && counters.recorrections.saturating_mul(100)
                    >= counters
                        .invocations
                        .saturating_mul(RECORRECTION_RATE_THRESHOLD_PCT);

            let needs_review = sessions_without_use >= NEEDS_REVIEW_UNUSED_SESSIONS
                || inactive_ms >= NEEDS_REVIEW_INACTIVE_DAYS * DAY_MS
                || high_recorrection;
            if needs_review && !counters.needs_review {
                counters.needs_review = true;
                changed = true;
            }
        }

        if changed {
            self.save_unlocked()?;
        }
        let mut flagged: Vec<String> = self
            .state
            .skills
            .iter()
            .filter(|(_, counters)| counters.needs_review)
            .map(|(id, _)| id.clone())
            .collect();
        flagged.sort();
        Ok(flagged)
    }

    pub fn set_enabled(&mut self, skill_id: &str, enabled: bool) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let counters = self.state.skills.entry(skill_id.to_string()).or_default();
        counters.disabled = !enabled;
        if enabled {
            counters.needs_review = false;
        }
        self.save_unlocked()
    }

    pub fn remove_skill(&mut self, skill_id: &str) -> Result<bool, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let removed = self.state.skills.remove(skill_id).is_some();
        if removed {
            self.save_unlocked()?;
        }
        Ok(removed)
    }

    /// Elimina entradas de métricas cuyas skills ya no existen en disco.
    pub fn prune_orphans(&mut self, live_ids: &[String]) -> Result<usize, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let live: BTreeSet<&str> = live_ids.iter().map(String::as_str).collect();
        let before = self.state.skills.len();
        self.state.skills.retain(|id, _| live.contains(id.as_str()));
        let removed = before - self.state.skills.len();
        if removed > 0 {
            self.save_unlocked()?;
        }
        Ok(removed)
    }

    /// `/skill reset-metrics`: limpia contadores sin borrar `SKILL.md` ni preferencia `disabled`.
    pub fn reset_metrics(&mut self) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        for counters in self.state.skills.values_mut() {
            counters.invocations = 0;
            counters.sessions_used = 0;
            counters.last_used_unix_ms = 0;
            counters.recorrections = 0;
            counters.needs_review = false;
            counters.used_sessions.clear();
        }
        self.state.aggregates = ProjectAggregates::default();
        self.state.sessions.clear();
        self.save_unlocked()
    }

    pub fn save(&mut self) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.save_unlocked()
    }

    fn save_unlocked(&mut self) -> Result<(), LearnError> {
        ensure_private_state_parents(&self.path)?;
        self.state.schema_version = METRICS_SCHEMA_VERSION;
        let bytes = serde_json::to_vec_pretty(&self.state)?;
        atomic_write_private(&self.path, &bytes)?;
        verify_after_write(&self.path)?;
        Ok(())
    }
}

fn load_metrics_state(path: &Path) -> Result<SkillMetricsState, LearnError> {
    if !path.exists() {
        return Ok(SkillMetricsState::default());
    }
    let bytes = fs::read(path)?;
    let mut parsed: SkillMetricsState = serde_json::from_slice(&bytes)?;
    if parsed.schema_version == 0 {
        parsed.schema_version = METRICS_SCHEMA_VERSION;
    }
    Ok(parsed)
}

pub fn metrics_path_for(brisa_data_dir: &Path, repo_hash: &str) -> PathBuf {
    brisa_data_dir
        .join("projects")
        .join(repo_hash)
        .join("skills-metrics.json")
}

/// Construye el snapshot expuesto al Panel Autónomo (`RF-021`, `RF-022`).
pub fn compute_snapshot(
    metrics: &SkillMetricsStore,
    monitor: &LearnMonitor,
) -> Result<LearnMetricsSnapshot, LearnError> {
    let aggregates = metrics.aggregates();
    let autonomy_rate_pct = if aggregates.sessions_total > 0 {
        (aggregates.autonomous_sessions as f32 / aggregates.sessions_total as f32) * 100.0
    } else {
        0.0
    };
    let corrections_per_session = if aggregates.sessions_total > 0 {
        aggregates.corrections_total as f32 / aggregates.sessions_total as f32
    } else {
        0.0
    };

    let mut total_invocations = 0u64;
    let mut total_recorrections = 0u64;
    for counters in metrics.skills().values() {
        total_invocations += counters.invocations;
        total_recorrections += counters.recorrections;
    }
    let skill_effectiveness_pct = if total_invocations > 0 {
        let effective = total_invocations.saturating_sub(total_recorrections);
        ((effective as f32 / total_invocations as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let store = monitor.skill_store()?;
    let entries = store.list()?;
    let active_skills_count = entries.iter().filter(|entry| entry.active).count();
    let needs_review_count = entries
        .iter()
        .filter(|entry| entry.status == SkillStatus::NeedsReview)
        .count();

    Ok(LearnMetricsSnapshot {
        autonomy_rate_pct,
        corrections_per_session,
        skill_effectiveness_pct,
        active_skills_count,
        pending_drafts_count: monitor.pending_proposals().len(),
        needs_review_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idempotent_session_and_intervention() {
        let tmp = std::env::temp_dir().join(format!(
            "brisa-metrics-unit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        brisa_core::platform::ensure_private_dir(&tmp).unwrap();
        let path = tmp.join("skills-metrics.json");
        let mut store = SkillMetricsStore::load_from_path(&path).unwrap();
        assert!(store.record_session("s1", 100).unwrap());
        assert!(!store.record_session("s1", 200).unwrap());
        assert!(store.record_intervention("s1", 300).unwrap());
        assert!(!store.record_intervention("s1", 400).unwrap());
        assert_eq!(store.aggregates().sessions_total, 1);
        assert_eq!(store.aggregates().autonomous_sessions, 0);
        assert_eq!(store.aggregates().corrections_total, 1);
        let _ = fs::remove_dir_all(&tmp);
    }
}
