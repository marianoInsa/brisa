//! Motor de aprendizaje proactivo y gestión de habilidades (`ADR-005`).

pub mod conflict;
pub mod error;
pub mod extractor;
pub mod grouper;
pub mod memory;
pub mod metrics;
pub mod monitor;
mod private_fs;
pub mod ratchet;
pub mod signature;
pub mod skill_parser;
pub mod skill_store;
pub mod synthesizer;
pub mod verify;

pub use conflict::{detect_conflicts, ConflictInfo, ConflictKind};
pub use error::LearnError;
pub use extractor::{
    extract_signals_from_jsonl, sanitize_session_id, scan_sessions_dir, FrictionSignal, SignalKind,
    DAY_MS, MAX_SESSION_SCAN_BYTES,
};
pub use grouper::{
    cluster_qualifies, cluster_signals, is_high_signal_correction, load_learn_state, proposal_id,
    remove_learn_state, save_learn_state, ApprovedSignature, EvidenceRef, LearnState,
    SignalCluster, SkillProposal, APPROVED_SIGNATURE_TTL_DAYS, COOLDOWN_DAYS, DEFAULT_WINDOW_DAYS,
    LEARN_STATE_SCHEMA_VERSION, MIN_CONSISTENT_SIGNALS, MIN_DISTINCT_SESSIONS,
    MIN_HIGH_SIGNAL_SESSIONS,
};
pub use memory::{
    audit_comment_hygiene, memory_notes_path_for, CommentFinding, CommentFindingKind,
    CommentHygieneReport, HygienePreference, MeditationReport, MemoryContradiction, MemoryNote,
    MemoryNotesState, MemoryStore, NoteOrigin, MEMORY_NOTES_SCHEMA_VERSION, NOTE_OBSOLETE_DAYS,
    PRINCIPLE_PROMOTION_OCCURRENCES,
};
pub use metrics::{
    compute_snapshot, metrics_path_for, ProjectAggregates, SkillCounters, SkillMetricsState,
    SkillMetricsStore, METRICS_SCHEMA_VERSION, NEEDS_REVIEW_INACTIVE_DAYS,
    NEEDS_REVIEW_UNUSED_SESSIONS, RECORRECTION_RATE_THRESHOLD_PCT,
};
pub use monitor::LearnMonitor;
pub use ratchet::{
    deterministic_rule_from_comment_finding, find_occurrences, ratchet_state_path_for,
    CleanupOrderProposal, DeterministicRuleKind, DeterministicRuleProposal, OccurrenceRef,
    RatchetDecision, RatchetEscalator, RatchetLevel, RatchetProposal, RatchetProposalPayload,
    RatchetState, RatchetStatus, RatchetTrigger, SkillDraftProposal, MAX_CLEANUP_OCCURRENCES,
    RATCHET_STATE_SCHEMA_VERSION,
};
pub use signature::{SignatureKey, JACCARD_THRESHOLD};
pub use skill_parser::{load_active_skills, parse_skill_md, ActiveSkill, MAX_SKILL_BYTES};
pub use skill_store::{
    contains_policy_override, normalize_policy_text, sha256_hex, validate_skill_content,
    validate_skill_id, SkillEntry, SkillStore, TrustChanges, TrustStateSnapshot, TrustedRepos,
    TRUSTED_REPOS_SCHEMA_VERSION,
};
pub use synthesizer::{
    apply_draft_override, approve_draft, approve_draft_confirmed, build_synthesis_payload,
    build_synthesis_payload_with_nonce, discard_draft, draft_from_proposal,
    draft_from_proposal_offline, edit_draft, list_pending_drafts, DraftEdit, DraftOverride,
    SkillDraft, SynthHook, MAX_DRAFT_DESCRIPTION_CHARS, MAX_DRAFT_RULE_CHARS,
    MAX_SYNTHESIS_EVIDENCE_ITEMS, MAX_SYNTHESIS_EXCERPT_CHARS, MAX_SYNTHESIS_PAYLOAD_CHARS,
};
pub use verify::{
    check_drift, compute_verify_tree_hash, parse_command_line, parse_verify_skill,
    parse_verify_skill_dir, pin_verify_skill, run_doctor, run_isolated_command, run_verify_command,
    validate_proof_bar, validate_verify_id, verify_maintain, verify_skill_md_sha256,
    verify_skill_pin, verify_tree_file_hashes, DriftReport, IsolatedOutput, VerifyPinSnapshot,
    VerifySkill, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT, FEATURE_SECTIONS, MAX_VERIFY_DEPTH,
    MAX_VERIFY_FILES, MAX_VERIFY_FILE_BYTES, MAX_VERIFY_TREE_BYTES, VERIFY_ID_PREFIX,
};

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
