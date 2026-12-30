//! `RatchetEscalator` de 3 niveles con aprobación humana explícita (`RF-037`, `ADR-010`).

use crate::error::LearnError;
use crate::grouper::EvidenceRef;
use crate::memory::{CommentFinding, HygienePreference};
use crate::private_fs::{
    ensure_private_state_parents, verify_after_write, verify_private_state_path,
};
use crate::skill_store::{validate_skill_content, validate_skill_id};
use brisa_core::platform::{atomic_write_private, canonical_repo_hash, FileLockGuard};
use brisa_core::security::{is_sensitive_path, sanitize_untrusted_text, Redactor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MAX_CLEANUP_OCCURRENCES: usize = 50;
pub const RATCHET_STATE_SCHEMA_VERSION: u32 = 1;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SEARCH_FILE_BYTES: u64 = 1024 * 1024;
const MAX_SNIPPET_CHARS: usize = 200;
const MAX_SKILL_RULE_CHARS: usize = 2000;
const MAX_EVIDENCE_EXCERPT_CHARS: usize = 280;
const MAX_SKILL_MD_CHARS: usize = 64 * 1024;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    ".brisa",
    ".next",
    "vendor",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatchetLevel {
    CleanupOrder = 1,
    DeterministicRule = 2,
    SkillDraft = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatchetStatus {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeterministicRuleKind {
    Linter,
    Hook,
    ContractTest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccurrenceRef {
    pub path: String,
    pub line: u32,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupOrderProposal {
    pub pattern: String,
    pub occurrences: Vec<OccurrenceRef>,
    pub truncated: bool,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicRuleProposal {
    pub rule_id: String,
    pub kind: DeterministicRuleKind,
    pub description: String,
    pub rule_content: String,
    pub tokens_per_turn: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDraftProposal {
    pub id: String,
    pub name: String,
    pub description: String,
    pub proposed_rule: String,
    pub skill_md: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatchetProposalPayload {
    CleanupOrder(CleanupOrderProposal),
    DeterministicRule(DeterministicRuleProposal),
    SkillDraft(SkillDraftProposal),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetProposal {
    pub id: String,
    pub level: RatchetLevel,
    pub signature: String,
    pub payload: RatchetProposalPayload,
    pub status: RatchetStatus,
    pub created_at_ms: u64,
    pub decided_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetDecision {
    pub proposal_id: String,
    pub approved: bool,
    pub decided_at_ms: u64,
    pub action: Option<RatchetProposalPayload>,
}

/// Entrada de fricción/fallo recurrente para escalar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetTrigger {
    pub signature: String,
    pub anti_pattern: String,
    pub proposed_rule: String,
    pub problem_summary: String,
    pub mechanizable: bool,
    #[serde(default)]
    pub rule_kind: Option<DeterministicRuleKind>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub created_at_ms: u64,
}

impl RatchetTrigger {
    pub fn new(
        signature: impl Into<String>,
        anti_pattern: impl Into<String>,
        proposed_rule: impl Into<String>,
        problem_summary: impl Into<String>,
        mechanizable: bool,
    ) -> Self {
        Self {
            signature: signature.into(),
            anti_pattern: anti_pattern.into(),
            proposed_rule: proposed_rule.into(),
            problem_summary: problem_summary.into(),
            mechanizable,
            rule_kind: None,
            triggers: Vec::new(),
            evidence: Vec::new(),
            created_at_ms: 0,
        }
    }
}

fn default_ratchet_schema() -> u32 {
    RATCHET_STATE_SCHEMA_VERSION
}

/// Estado persistido en `<brisa_data_dir>/projects/<repo-hash>/ratchet-state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetState {
    #[serde(default = "default_ratchet_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub proposals: Vec<RatchetProposal>,
    #[serde(default)]
    pub decisions: Vec<RatchetDecision>,
}

impl Default for RatchetState {
    fn default() -> Self {
        Self {
            schema_version: RATCHET_STATE_SCHEMA_VERSION,
            proposals: Vec::new(),
            decisions: Vec::new(),
        }
    }
}

fn default_redactor() -> Redactor {
    Redactor::ephemeral().unwrap_or_else(|_| Redactor::from_key([0x5a; 32]))
}

/// Escalera determinística Cleanup → Regla → Skill con HITL obligatorio.
pub struct RatchetEscalator {
    workspace_root: PathBuf,
    brisa_data_dir: Option<PathBuf>,
    repo_hash: Option<String>,
    redactor: Redactor,
    proposals: Vec<RatchetProposal>,
    decisions: Vec<RatchetDecision>,
}

impl RatchetEscalator {
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            brisa_data_dir: None,
            repo_hash: None,
            redactor: default_redactor(),
            proposals: Vec::new(),
            decisions: Vec::new(),
        }
    }

    /// Abre el estado persistido (o inicia vacío si aún no existe).
    pub fn open(
        workspace_root: impl Into<PathBuf>,
        brisa_data_dir: impl Into<PathBuf>,
    ) -> Result<Self, LearnError> {
        Self::open_with_redactor(workspace_root, brisa_data_dir, default_redactor())
    }

    /// Abre el estado persistido redactando todo con el `Redactor` indicado.
    pub fn open_with_redactor(
        workspace_root: impl Into<PathBuf>,
        brisa_data_dir: impl Into<PathBuf>,
        redactor: Redactor,
    ) -> Result<Self, LearnError> {
        let workspace_root = workspace_root.into();
        let brisa_data_dir = brisa_data_dir.into();
        let repo_hash = canonical_repo_hash(&workspace_root)?;
        let path = ratchet_state_path_for(&brisa_data_dir, &repo_hash);
        verify_private_state_path(&path)?;
        let state = if path.exists() {
            let _lock = FileLockGuard::acquire(&ratchet_lock_path(&path), LOCK_TIMEOUT)?;
            let mut state = load_ratchet_state_locked(&path)?;
            let before = state.clone();
            redact_ratchet_state(&mut state, &redactor);
            if state != before {
                save_ratchet_state_locked(&path, &mut state, &redactor)?;
            }
            state
        } else {
            RatchetState::default()
        };
        Ok(Self {
            workspace_root,
            brisa_data_dir: Some(brisa_data_dir),
            repo_hash: Some(repo_hash),
            redactor,
            proposals: state.proposals,
            decisions: state.decisions,
        })
    }

    pub fn with_brisa_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.brisa_data_dir = Some(dir.into());
        self.repo_hash = canonical_repo_hash(&self.workspace_root).ok();
        self
    }

    pub fn with_redactor(mut self, redactor: Redactor) -> Self {
        self.redactor = redactor;
        self
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    pub fn state_path(&self) -> Option<PathBuf> {
        let data = self.brisa_data_dir.as_ref()?;
        let hash = self
            .repo_hash
            .clone()
            .or_else(|| canonical_repo_hash(&self.workspace_root).ok())?;
        Some(ratchet_state_path_for(data, &hash))
    }

    fn resolve_state_path(&mut self) -> Result<Option<PathBuf>, LearnError> {
        let Some(data) = self.brisa_data_dir.clone() else {
            return Ok(None);
        };
        if self.repo_hash.is_none() {
            self.repo_hash = Some(canonical_repo_hash(&self.workspace_root)?);
        }
        let hash = self
            .repo_hash
            .as_deref()
            .ok_or_else(|| LearnError::Validation("repo_hash ratchet ausente".to_string()))?;
        Ok(Some(ratchet_state_path_for(&data, hash)))
    }

    fn persist_mutation<F, R>(&mut self, mutate: F) -> Result<R, LearnError>
    where
        F: FnOnce(&mut RatchetState) -> Result<R, LearnError>,
    {
        let Some(path) = self.resolve_state_path()? else {
            let mut state = RatchetState {
                schema_version: RATCHET_STATE_SCHEMA_VERSION,
                proposals: self.proposals.clone(),
                decisions: self.decisions.clone(),
            };
            redact_ratchet_state(&mut state, &self.redactor);
            let result = mutate(&mut state)?;
            state.schema_version = RATCHET_STATE_SCHEMA_VERSION;
            redact_ratchet_state(&mut state, &self.redactor);
            self.proposals = state.proposals;
            self.decisions = state.decisions;
            return Ok(result);
        };
        ensure_private_state_parents(&path)?;
        let _lock = FileLockGuard::acquire(&ratchet_lock_path(&path), LOCK_TIMEOUT)?;
        let mut state = load_ratchet_state_locked(&path)?;
        let local = RatchetState {
            schema_version: RATCHET_STATE_SCHEMA_VERSION,
            proposals: self.proposals.clone(),
            decisions: self.decisions.clone(),
        };
        merge_ratchet_state(&mut state, &local);
        redact_ratchet_state(&mut state, &self.redactor);
        let result = mutate(&mut state)?;
        state.schema_version = RATCHET_STATE_SCHEMA_VERSION;
        redact_ratchet_state(&mut state, &self.redactor);
        save_ratchet_state_locked(&path, &mut state, &self.redactor)?;
        self.proposals = state.proposals;
        self.decisions = state.decisions;
        Ok(result)
    }

    pub fn proposals(&self) -> &[RatchetProposal] {
        &self.proposals
    }

    pub fn decisions(&self) -> &[RatchetDecision] {
        &self.decisions
    }

    pub fn proposal(&self, id: &str) -> Option<&RatchetProposal> {
        self.proposals.iter().find(|proposal| proposal.id == id)
    }

    /// Genera propuestas aplicables en orden estricto de preferencia; quedan `Pending`.
    pub fn propose(
        &mut self,
        trigger: &RatchetTrigger,
    ) -> Result<Vec<RatchetProposal>, LearnError> {
        let trigger = sanitize_trigger(trigger, &self.redactor)?;
        let signature = trigger.signature.clone();
        let rule = trigger.proposed_rule.clone();
        let (occurrences, truncated) = search_occurrences_with_redactor(
            &self.workspace_root,
            &trigger.anti_pattern,
            self.brisa_data_dir.as_deref(),
            &self.redactor,
        )?;
        let mut generated = Vec::new();

        if !occurrences.is_empty() {
            let payload = CleanupOrderProposal {
                pattern: trigger.anti_pattern.clone(),
                summary: format!(
                    "Purgar {} ocurrencias restantes del anti-patrón '{}'",
                    occurrences.len(),
                    trigger.anti_pattern
                ),
                occurrences: occurrences.clone(),
                truncated,
            };
            generated.push(build_proposal(
                &signature,
                RatchetLevel::CleanupOrder,
                RatchetProposalPayload::CleanupOrder(payload),
                trigger.created_at_ms,
            ));
        }

        if trigger.mechanizable {
            let payload = build_deterministic_rule(
                &signature,
                &rule,
                trigger
                    .rule_kind
                    .unwrap_or(DeterministicRuleKind::ContractTest),
            );
            generated.push(build_proposal(
                &signature,
                RatchetLevel::DeterministicRule,
                RatchetProposalPayload::DeterministicRule(payload),
                trigger.created_at_ms,
            ));
        } else {
            let payload = build_skill_draft(&trigger, &signature, &rule)?;
            generated.push(build_proposal(
                &signature,
                RatchetLevel::SkillDraft,
                RatchetProposalPayload::SkillDraft(payload),
                trigger.created_at_ms,
            ));
        }

        self.persist_mutation(|state| {
            let mut result = Vec::new();
            for proposal in generated {
                if let Some(existing) = state
                    .proposals
                    .iter()
                    .find(|item| item.id == proposal.id)
                    .cloned()
                {
                    result.push(existing);
                } else {
                    state.proposals.push(proposal.clone());
                    result.push(proposal);
                }
            }
            result.sort_by_key(|proposal| proposal.level);
            Ok(result)
        })
    }

    /// Aprueba explícitamente una propuesta y devuelve la acción aplicable (no escribe archivos).
    pub fn approve(
        &mut self,
        proposal_id: &str,
        now_ms: u64,
    ) -> Result<RatchetDecision, LearnError> {
        let proposal_id = proposal_id.to_string();
        self.persist_mutation(|state| {
            let index = state
                .proposals
                .iter()
                .position(|proposal| proposal.id == proposal_id)
                .ok_or_else(|| LearnError::NotFound(format!("propuesta ratchet {proposal_id}")))?;
            if state.proposals[index].status != RatchetStatus::Pending
                || state
                    .decisions
                    .iter()
                    .any(|decision| decision.proposal_id == proposal_id)
            {
                return Err(LearnError::Validation(format!(
                    "propuesta ratchet {proposal_id} ya fue decidida"
                )));
            }
            state.proposals[index].status = RatchetStatus::Approved;
            state.proposals[index].decided_at_ms = Some(now_ms);
            let decision = RatchetDecision {
                proposal_id: proposal_id.clone(),
                approved: true,
                decided_at_ms: now_ms,
                action: Some(state.proposals[index].payload.clone()),
            };
            state.decisions.push(decision.clone());
            Ok(decision)
        })
    }

    /// Rechaza una propuesta y registra la decisión HITL sin aplicar nada.
    pub fn reject(
        &mut self,
        proposal_id: &str,
        now_ms: u64,
    ) -> Result<RatchetDecision, LearnError> {
        let proposal_id = proposal_id.to_string();
        self.persist_mutation(|state| {
            let index = state
                .proposals
                .iter()
                .position(|proposal| proposal.id == proposal_id)
                .ok_or_else(|| LearnError::NotFound(format!("propuesta ratchet {proposal_id}")))?;
            if state.proposals[index].status != RatchetStatus::Pending
                || state
                    .decisions
                    .iter()
                    .any(|decision| decision.proposal_id == proposal_id)
            {
                return Err(LearnError::Validation(format!(
                    "propuesta ratchet {proposal_id} ya fue decidida"
                )));
            }
            state.proposals[index].status = RatchetStatus::Rejected;
            state.proposals[index].decided_at_ms = Some(now_ms);
            let decision = RatchetDecision {
                proposal_id: proposal_id.clone(),
                approved: false,
                decided_at_ms: now_ms,
                action: None,
            };
            state.decisions.push(decision.clone());
            Ok(decision)
        })
    }
}

/// Ruta privada del estado ratchet por repositorio.
pub fn ratchet_state_path_for(brisa_data_dir: &Path, repo_hash: &str) -> PathBuf {
    brisa_data_dir
        .join("projects")
        .join(repo_hash)
        .join("ratchet-state.json")
}

fn ratchet_lock_path(path: &Path) -> PathBuf {
    path.with_file_name("ratchet-state.json.lock")
}

fn load_ratchet_state_locked(path: &Path) -> Result<RatchetState, LearnError> {
    verify_private_state_path(path)?;
    if !path.exists() {
        return Ok(RatchetState::default());
    }
    let bytes = fs::read(path)?;
    let mut state: RatchetState = serde_json::from_slice(&bytes)?;
    if state.schema_version == 0 {
        state.schema_version = RATCHET_STATE_SCHEMA_VERSION;
    }
    if state.schema_version != RATCHET_STATE_SCHEMA_VERSION {
        return Err(LearnError::Validation(format!(
            "versión de estado ratchet no soportada: {}",
            state.schema_version
        )));
    }
    Ok(state)
}

fn save_ratchet_state_locked(
    path: &Path,
    state: &mut RatchetState,
    redactor: &Redactor,
) -> Result<(), LearnError> {
    redact_ratchet_state(state, redactor);
    ensure_private_state_parents(path)?;
    let bytes = serde_json::to_vec_pretty(state)?;
    atomic_write_private(path, &bytes)?;
    verify_after_write(path)?;
    Ok(())
}

fn sanitize_trigger(
    trigger: &RatchetTrigger,
    redactor: &Redactor,
) -> Result<RatchetTrigger, LearnError> {
    if trigger.signature.chars().any(char::is_control)
        || trigger.proposed_rule.chars().any(char::is_control)
    {
        return Err(LearnError::Validation(
            "trigger de ratchet contiene caracteres de control".to_string(),
        ));
    }
    let signature = clean_redacted_single_line(redactor, &trigger.signature, 1024);
    if signature.is_empty() {
        return Err(LearnError::Validation(
            "trigger de ratchet requiere firma no vacía".to_string(),
        ));
    }
    let anti_pattern = clean_redacted_single_line(redactor, &trigger.anti_pattern, 1024);
    let proposed_rule =
        clean_redacted_single_line(redactor, &trigger.proposed_rule, MAX_SKILL_RULE_CHARS);
    if proposed_rule.is_empty() {
        return Err(LearnError::Validation(
            "trigger de ratchet requiere regla propuesta no vacía".to_string(),
        ));
    }
    let problem_summary = clean_redacted_single_line(redactor, &trigger.problem_summary, 400);
    let mut triggers: Vec<String> = trigger
        .triggers
        .iter()
        .map(|item| clean_redacted_single_line(redactor, item, 64))
        .filter(|item| !item.is_empty())
        .collect();
    triggers.sort();
    triggers.dedup();
    triggers.truncate(16);
    let evidence: Vec<EvidenceRef> = trigger
        .evidence
        .iter()
        .map(|item| EvidenceRef {
            session_id: clean_redacted_single_line(redactor, &item.session_id, 120),
            seq: item.seq,
            ts_unix_ms: item.ts_unix_ms,
            kind: item.kind,
            excerpt: clean_redacted_single_line(
                redactor,
                &item.excerpt,
                MAX_EVIDENCE_EXCERPT_CHARS,
            ),
        })
        .collect();
    Ok(RatchetTrigger {
        signature,
        anti_pattern,
        proposed_rule,
        problem_summary,
        mechanizable: trigger.mechanizable,
        rule_kind: trigger.rule_kind,
        triggers,
        evidence,
        created_at_ms: trigger.created_at_ms,
    })
}

fn clean_redacted_single_line(redactor: &Redactor, text: &str, max_chars: usize) -> String {
    let sanitized = sanitize_untrusted_text(text);
    let redacted = redactor.redact(&sanitized);
    let clean = sanitize_untrusted_text(&redacted);
    let collapsed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max_chars)
}

fn redact_preserve_lines(redactor: &Redactor, text: &str, max_chars: usize) -> String {
    let sanitized = sanitize_untrusted_text(text);
    let redacted = redactor.redact(&sanitized);
    let clean = sanitize_untrusted_text(&redacted);
    truncate_chars(&clean, max_chars)
}

fn redact_ratchet_state(state: &mut RatchetState, redactor: &Redactor) {
    for proposal in &mut state.proposals {
        proposal.id = clean_redacted_single_line(redactor, &proposal.id, 128);
        proposal.signature = clean_redacted_single_line(redactor, &proposal.signature, 1024);
        redact_payload(&mut proposal.payload, redactor);
    }
    for decision in &mut state.decisions {
        decision.proposal_id = clean_redacted_single_line(redactor, &decision.proposal_id, 128);
        if let Some(action) = &mut decision.action {
            redact_payload(action, redactor);
        }
    }
}

fn redact_payload(payload: &mut RatchetProposalPayload, redactor: &Redactor) {
    match payload {
        RatchetProposalPayload::CleanupOrder(cleanup) => {
            cleanup.pattern = clean_redacted_single_line(redactor, &cleanup.pattern, 1024);
            cleanup.summary = clean_redacted_single_line(redactor, &cleanup.summary, 400);
            for occurrence in &mut cleanup.occurrences {
                occurrence.path = clean_redacted_single_line(redactor, &occurrence.path, 512);
                occurrence.snippet =
                    clean_redacted_single_line(redactor, &occurrence.snippet, MAX_SNIPPET_CHARS);
            }
        }
        RatchetProposalPayload::DeterministicRule(rule) => {
            rule.rule_id = clean_redacted_single_line(redactor, &rule.rule_id, 128);
            rule.description = clean_redacted_single_line(redactor, &rule.description, 400);
            rule.rule_content =
                redact_preserve_lines(redactor, &rule.rule_content, MAX_SKILL_RULE_CHARS);
        }
        RatchetProposalPayload::SkillDraft(draft) => {
            draft.id = clean_redacted_single_line(redactor, &draft.id, 128);
            draft.name = clean_redacted_single_line(redactor, &draft.name, 80);
            draft.description = clean_redacted_single_line(redactor, &draft.description, 400);
            draft.proposed_rule =
                redact_preserve_lines(redactor, &draft.proposed_rule, MAX_SKILL_RULE_CHARS);
            draft.skill_md = redact_preserve_lines(redactor, &draft.skill_md, MAX_SKILL_MD_CHARS);
        }
    }
}

fn merge_ratchet_state(base: &mut RatchetState, local: &RatchetState) {
    for proposal in &local.proposals {
        match base
            .proposals
            .iter_mut()
            .find(|existing| existing.id == proposal.id)
        {
            Some(existing) => {
                if existing.status == RatchetStatus::Pending
                    && proposal.status != RatchetStatus::Pending
                {
                    existing.status = proposal.status;
                    existing.decided_at_ms = proposal.decided_at_ms;
                }
            }
            None => base.proposals.push(proposal.clone()),
        }
    }
    for decision in &local.decisions {
        if base
            .decisions
            .iter()
            .any(|existing| existing.proposal_id == decision.proposal_id)
        {
            continue;
        }
        base.decisions.push(decision.clone());
        if let Some(proposal) = base
            .proposals
            .iter_mut()
            .find(|proposal| proposal.id == decision.proposal_id)
        {
            if proposal.status == RatchetStatus::Pending {
                proposal.status = if decision.approved {
                    RatchetStatus::Approved
                } else {
                    RatchetStatus::Rejected
                };
                proposal.decided_at_ms = Some(decision.decided_at_ms);
            }
        }
    }
    let mut seen_proposals = BTreeSet::new();
    base.proposals
        .retain(|proposal| seen_proposals.insert(proposal.id.clone()));
    let mut seen_decisions = BTreeSet::new();
    base.decisions
        .retain(|decision| seen_decisions.insert(decision.proposal_id.clone()));
}

fn build_proposal(
    signature: &str,
    level: RatchetLevel,
    payload: RatchetProposalPayload,
    created_at_ms: u64,
) -> RatchetProposal {
    let level_tag = match level {
        RatchetLevel::CleanupOrder => "cleanup",
        RatchetLevel::DeterministicRule => "rule",
        RatchetLevel::SkillDraft => "skill",
    };
    let id = format!(
        "ratchet-{level_tag}-{}",
        short_hash(&format!("{signature}|{level_tag}"))
    );
    RatchetProposal {
        id,
        level,
        signature: signature.to_string(),
        payload,
        status: RatchetStatus::Pending,
        created_at_ms,
        decided_at_ms: None,
    }
}

fn build_deterministic_rule(
    signature: &str,
    rule: &str,
    kind: DeterministicRuleKind,
) -> DeterministicRuleProposal {
    let hash = short_hash(&format!("{signature}|{rule}"));
    let rule_id = format!("ratchet-rule-{hash}");
    let kind_label = match kind {
        DeterministicRuleKind::Linter => "linter",
        DeterministicRuleKind::Hook => "hook",
        DeterministicRuleKind::ContractTest => "test de contrato",
    };
    // Plantilla fija segura: nunca interpola firma/regla crudas en shell o configs.
    let rule_content = match kind {
        DeterministicRuleKind::Linter => format!(
            "# Regla de linter determinística ({rule_id})\n# Plantilla fija; el anti-patrón se configura por rule_id.\ndeny_rule = \"{rule_id}\"\n"
        ),
        DeterministicRuleKind::Hook => format!(
            "#!/bin/sh\n# Hook determinístico ({rule_id})\nset -eu\n# Plantilla fija sin datos no confiables interpolados.\nexit 0\n"
        ),
        DeterministicRuleKind::ContractTest => format!(
            "// Test de contrato invariante ({rule_id})\n#[test]\nfn ratchet_contract_{hash}() {{\n    // Implementar verificación del invariante que atrapa el fallo recurrente.\n    assert!(true, \"implementar verificación del contrato\");\n}}\n"
        ),
    };
    DeterministicRuleProposal {
        rule_id,
        kind,
        description: format!(
            "Regla determinística ({kind_label}) con 0 tokens por turno (id {hash})"
        ),
        rule_content,
        tokens_per_turn: 0,
    }
}

fn build_skill_draft(
    trigger: &RatchetTrigger,
    signature: &str,
    rule: &str,
) -> Result<SkillDraftProposal, LearnError> {
    let hash = short_hash(&format!("{signature}|{rule}"));
    let id = format!("ratchet-skill-{hash}");
    validate_skill_id(&id)?;
    let name = id.clone();
    let description_raw = if trigger.problem_summary.trim().is_empty() {
        rule
    } else {
        trigger.problem_summary.trim()
    };
    let description = truncate_chars(&sanitize_single_line(description_raw), 200).replace('"', "'");
    let proposed_rule = truncate_chars(sanitize_untrusted_text(rule).trim(), MAX_SKILL_RULE_CHARS);
    if proposed_rule.is_empty() {
        return Err(LearnError::Validation(
            "SkillDraft requiere regla no vacía".to_string(),
        ));
    }
    let mut triggers: Vec<String> = trigger
        .triggers
        .iter()
        .map(|item| sanitize_single_line(item))
        .filter(|item| !item.is_empty())
        .collect();
    if triggers.is_empty() {
        triggers.push(
            signature
                .split_whitespace()
                .next()
                .unwrap_or(&id)
                .to_string(),
        );
    }
    triggers.sort();
    triggers.dedup();
    triggers.truncate(16);
    let mut evidence: Vec<String> = trigger
        .evidence
        .iter()
        .map(|item| {
            format!(
                "session={} seq={} ts={}",
                sanitize_single_line(&item.session_id),
                item.seq,
                item.ts_unix_ms
            )
        })
        .filter(|item| !item.trim().is_empty())
        .collect();
    if evidence.is_empty() {
        evidence.push(format!(
            "session=ratchet seq=0 ts={}",
            trigger.created_at_ms
        ));
    }
    evidence.truncate(64);

    let mut skill_md = String::new();
    skill_md.push_str("---\n");
    let _ = writeln!(&mut skill_md, "name: {name}");
    let _ = writeln!(&mut skill_md, "description: \"{description}\"");
    skill_md.push_str("metadata:\n  brisa:\n    schema: 1\n");
    let _ = writeln!(&mut skill_md, "    approved_at: {}", trigger.created_at_ms);
    skill_md.push_str("    priority: high\n");
    skill_md.push_str("    triggers:\n");
    for item in &triggers {
        let _ = writeln!(&mut skill_md, "      - {item}");
    }
    skill_md.push_str("    evidence:\n");
    for item in &evidence {
        let _ = writeln!(&mut skill_md, "      - \"{item}\"");
    }
    skill_md.push_str("---\n");
    let _ = writeln!(&mut skill_md, "# {name}");
    skill_md.push('\n');
    skill_md.push_str("## Regla\n");
    skill_md.push_str(&proposed_rule);
    skill_md.push('\n');
    validate_skill_content(&skill_md, true)?;
    Ok(SkillDraftProposal {
        id,
        name,
        description,
        proposed_rule,
        skill_md,
    })
}

/// Convierte un hallazgo de higiene de comentarios en regla estática determinística.
pub fn deterministic_rule_from_comment_finding(
    finding: &CommentFinding,
) -> DeterministicRuleProposal {
    let kind = match finding.preference {
        HygienePreference::ContractTest => DeterministicRuleKind::ContractTest,
        HygienePreference::Type | HygienePreference::Linter | HygienePreference::StaticRule => {
            DeterministicRuleKind::Linter
        }
    };
    let hash = short_hash(&format!("comment|{}|{}", finding.line, finding.comment));
    let rule_id = format!("ratchet-comment-rule-{hash}");
    let rule_content = match kind {
        DeterministicRuleKind::ContractTest => format!(
            "// Test de contrato derivado de higiene de comentarios (línea {})\n#[test]\nfn ratchet_comment_{hash}() {{\n    assert!(true, \"verificar invariante del comentario\");\n}}\n",
            finding.line
        ),
        DeterministicRuleKind::Hook => format!(
            "# Hook derivado de higiene de comentarios (línea {})\n# Plantilla fija segura.\n",
            finding.line
        ),
        DeterministicRuleKind::Linter => format!(
            "# Regla estática derivada de higiene de comentarios (línea {})\n# Preferencia: {:?}\nrule_id = \"{rule_id}\"\n",
            finding.line, finding.preference
        ),
    };
    DeterministicRuleProposal {
        rule_id,
        kind,
        description: finding.suggestion.clone(),
        rule_content,
        tokens_per_turn: 0,
    }
}

/// Búsqueda nativa determinista de ocurrencias (ignora `.git`, binarios y rutas sensibles).
pub fn find_occurrences(
    workspace_root: &Path,
    pattern: &str,
    brisa_data_dir: Option<&Path>,
) -> Result<Vec<OccurrenceRef>, LearnError> {
    let redactor = default_redactor();
    Ok(search_occurrences_with_redactor(workspace_root, pattern, brisa_data_dir, &redactor)?.0)
}

fn search_occurrences_with_redactor(
    workspace_root: &Path,
    pattern: &str,
    brisa_data_dir: Option<&Path>,
    redactor: &Redactor,
) -> Result<(Vec<OccurrenceRef>, bool), LearnError> {
    let needle = pattern.trim();
    if needle.is_empty() {
        return Ok((Vec::new(), false));
    }
    let mut out = Vec::new();
    let mut truncated = false;
    walk_workspace(
        workspace_root,
        workspace_root,
        brisa_data_dir,
        needle,
        redactor,
        &mut out,
        &mut truncated,
    )?;
    out.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Ok((out, truncated))
}

fn walk_workspace(
    workspace_root: &Path,
    dir: &Path,
    brisa_data_dir: Option<&Path>,
    needle: &str,
    redactor: &Redactor,
    out: &mut Vec<OccurrenceRef>,
    truncated: &mut bool,
) -> Result<(), LearnError> {
    if *truncated {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if *truncated {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let Ok(rel) = path.strip_prefix(workspace_root) else {
            continue;
        };
        if is_ratchet_sensitive_path(&path, rel, brisa_data_dir) {
            continue;
        }
        if meta.file_type().is_dir() {
            if IGNORED_DIRS.contains(&name) {
                continue;
            }
            walk_workspace(
                workspace_root,
                &path,
                brisa_data_dir,
                needle,
                redactor,
                out,
                truncated,
            )?;
            continue;
        }
        if !meta.file_type().is_file() || name == ".git" {
            continue;
        }
        if meta.len() > MAX_SEARCH_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        for (idx, line) in text.lines().enumerate() {
            if line.contains(needle) {
                if out.len() >= MAX_CLEANUP_OCCURRENCES {
                    *truncated = true;
                    return Ok(());
                }
                out.push(OccurrenceRef {
                    path: clean_redacted_single_line(redactor, &rel_str, 512),
                    line: (idx + 1) as u32,
                    snippet: clean_redacted_single_line(redactor, line.trim(), MAX_SNIPPET_CHARS),
                });
            }
        }
    }
    Ok(())
}

fn is_ratchet_sensitive_path(path: &Path, rel: &Path, brisa_data_dir: Option<&Path>) -> bool {
    if is_sensitive_path(rel, brisa_data_dir) || is_sensitive_path(path, brisa_data_dir) {
        return true;
    }
    if let Some(data_dir) = brisa_data_dir {
        let abs_data = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
        let abs_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if abs_path.starts_with(&abs_data) || path.starts_with(data_dir) {
            return true;
        }
    }
    let lower = rel.to_string_lossy().to_ascii_lowercase();
    if lower.contains("/.ssh/")
        || lower.starts_with(".ssh/")
        || lower.contains("/.aws/")
        || lower.starts_with(".aws/")
        || lower.contains("/.gnupg/")
        || lower.starts_with(".gnupg/")
        || lower.contains("/.kube/")
        || lower.starts_with(".kube/")
        || lower.contains("/.docker/")
        || lower.starts_with(".docker/")
        || lower.contains("/.azure/")
        || lower.starts_with(".azure/")
        || lower.contains("credentials")
        || lower.contains("secret")
        || lower.contains(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
    {
        return true;
    }
    for component in rel.components() {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            ".ssh"
                | ".aws"
                | ".gnupg"
                | ".kube"
                | ".docker"
                | ".azure"
                | "credentials"
                | "secrets"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
        ) || name.starts_with("id_rsa")
            || name.starts_with("id_ed25519")
        {
            return true;
        }
    }
    false
}

fn sanitize_single_line(input: &str) -> String {
    sanitize_untrusted_text(input)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

fn short_hash(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(12);
    for byte in &digest[..6] {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_preference_is_strictly_ordered() {
        assert!(RatchetLevel::CleanupOrder < RatchetLevel::DeterministicRule);
        assert!(RatchetLevel::DeterministicRule < RatchetLevel::SkillDraft);
    }
}
