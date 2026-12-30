//! Agrupador local de firmas y estado `learn-state.json` (`KB-026`, `DP-004`).

use crate::conflict::{detect_conflicts, sanitize_conflicts, ConflictInfo};
use crate::error::LearnError;
use crate::extractor::{sanitize_session_id, FrictionSignal, SignalKind, DAY_MS};
use crate::private_fs::{
    ensure_private_state_parents, verify_after_write, verify_private_state_path,
};
use crate::signature::SignatureKey;
use crate::skill_parser::ActiveSkill;
use crate::synthesizer::DraftOverride;
use brisa_core::platform::{atomic_write_private, FileLockGuard, PlatformError};
use brisa_core::security::{sanitize_untrusted_text, Redactor};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const LEARN_STATE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_WINDOW_DAYS: u32 = 30;
pub const COOLDOWN_DAYS: u64 = 30;
pub const APPROVED_SIGNATURE_TTL_DAYS: u64 = 90;
const APPROVED_SIGNATURE_TTL_MS: u64 = APPROVED_SIGNATURE_TTL_DAYS * DAY_MS;
pub const MIN_DISTINCT_SESSIONS: usize = 2;
pub const MIN_CONSISTENT_SIGNALS: usize = 3;
pub const MIN_HIGH_SIGNAL_SESSIONS: usize = 2;

const MAX_EXCERPT_CHARS: usize = 280;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub session_id: String,
    pub seq: u64,
    pub ts_unix_ms: u64,
    pub kind: SignalKind,
    pub excerpt: String,
}

/// Borrador de habilidad propuesto con evidencia trazable (sin activación silenciosa).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillProposal {
    pub id: String,
    pub signature: SignatureKey,
    pub triggers: Vec<String>,
    pub problem_summary: String,
    pub proposed_instruction: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub signal_count: usize,
    pub session_count: usize,
    pub high_signal_count: usize,
    pub evidence: Vec<EvidenceRef>,
    pub conflicts_with: Vec<ConflictInfo>,
}

/// Agrupación de señales por similitud de firma (`Jaccard >= 0.70`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalCluster {
    pub signature: SignatureKey,
    pub signals: Vec<FrictionSignal>,
}

/// Firma aprobada explícitamente con skill asociada y timestamp de aprobación.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedSignature {
    #[serde(default)]
    pub skill_id: String,
    #[serde(default)]
    pub approved_at_ms: u64,
}

/// Estado local persistido en `<brisa_data_dir>/projects/<repo-hash>/learn-state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnState {
    pub schema_version: u32,
    #[serde(default)]
    pub signals: Vec<FrictionSignal>,
    #[serde(default)]
    pub proposals: Vec<SkillProposal>,
    /// Firma normalizada -> timestamp de fin de cooldown tras descarte.
    #[serde(default)]
    pub cooldowns: BTreeMap<String, u64>,
    /// Ediciones humanas de borradores pendientes antes de aprobar.
    #[serde(default)]
    pub draft_overrides: BTreeMap<String, DraftOverride>,
    /// Firma aprobada -> metadatos; expira por TTL y se puede liberar explícitamente.
    #[serde(default, deserialize_with = "deserialize_approved_signatures")]
    pub approved_signatures: BTreeMap<String, ApprovedSignature>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ApprovedSignaturesCompat {
    Map(BTreeMap<String, ApprovedSignature>),
    List(Vec<String>),
}

fn deserialize_approved_signatures<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, ApprovedSignature>, D::Error>
where
    D: Deserializer<'de>,
{
    let compat = ApprovedSignaturesCompat::deserialize(deserializer)?;
    Ok(match compat {
        ApprovedSignaturesCompat::Map(map) => map,
        ApprovedSignaturesCompat::List(list) => list
            .into_iter()
            .map(|signature| {
                (
                    signature,
                    ApprovedSignature {
                        skill_id: String::new(),
                        approved_at_ms: 0,
                    },
                )
            })
            .collect(),
    })
}

impl Default for LearnState {
    fn default() -> Self {
        Self {
            schema_version: LEARN_STATE_SCHEMA_VERSION,
            signals: Vec::new(),
            proposals: Vec::new(),
            cooldowns: BTreeMap::new(),
            draft_overrides: BTreeMap::new(),
            approved_signatures: BTreeMap::new(),
        }
    }
}

impl LearnState {
    pub fn pending_proposals(&self) -> &[SkillProposal] {
        &self.proposals
    }

    /// Incorpora señales, aplica ventana móvil y devuelve solo propuestas nuevas.
    pub fn ingest_signals(
        &mut self,
        incoming: &[FrictionSignal],
        now_unix_ms: u64,
        window_days: u32,
        skills: &[ActiveSkill],
        redactor: &Redactor,
    ) -> Vec<SkillProposal> {
        let cutoff = now_unix_ms.saturating_sub(u64::from(window_days) * DAY_MS);
        self.signals.retain(|signal| signal.ts_unix_ms >= cutoff);
        self.cooldowns.retain(|_, until| *until > now_unix_ms);
        self.approved_signatures.retain(|_, entry| {
            now_unix_ms.saturating_sub(entry.approved_at_ms) < APPROVED_SIGNATURE_TTL_MS
        });

        for raw in incoming {
            let signal = sanitize_signal(raw, redactor, now_unix_ms);
            if signal.ts_unix_ms < cutoff
                || signal.signature.is_empty()
                || self.is_approved(&signal.signature)
            {
                continue;
            }
            let duplicate = self.signals.iter().any(|existing| {
                existing.session_id == signal.session_id
                    && existing.seq == signal.seq
                    && existing.kind == signal.kind
            });
            if !duplicate {
                self.signals.push(signal);
            }
        }
        self.signals.sort_by(signal_order);

        let clusters = cluster_signals(&self.signals);
        let mut next_proposals = Vec::new();
        let mut new_proposals = Vec::new();

        for cluster in clusters.into_iter().filter(cluster_qualifies) {
            if self.is_cooled_down(&cluster.signature, now_unix_ms)
                || self.is_approved(&cluster.signature)
            {
                continue;
            }
            let candidate_id = proposal_id(&cluster.signature);
            let existing = self
                .proposals
                .iter()
                .find(|p| p.id == candidate_id || p.signature.is_similar(&cluster.signature))
                .cloned();
            let was_existing = existing.is_some();
            let proposal =
                build_proposal(&cluster, existing.as_ref(), skills, redactor, now_unix_ms);
            if !was_existing {
                new_proposals.push(proposal.clone());
            }
            next_proposals.push(proposal);
        }

        next_proposals.sort_by(|a, b| a.id.cmp(&b.id));
        new_proposals.sort_by(|a, b| a.id.cmp(&b.id));
        self.proposals = next_proposals;
        self.draft_overrides
            .retain(|id, _| self.proposals.iter().any(|proposal| &proposal.id == id));
        self.schema_version = LEARN_STATE_SCHEMA_VERSION;
        new_proposals
    }

    /// Descarta una propuesta pendiente e inicia cooldown de 30 días para su firma.
    pub fn dismiss_proposal(&mut self, proposal_id: &str, now_unix_ms: u64) -> bool {
        let Some(pos) = self.proposals.iter().position(|p| p.id == proposal_id) else {
            return false;
        };
        let removed = self.proposals.remove(pos);
        self.draft_overrides.remove(proposal_id);
        self.cooldowns.insert(
            removed.signature.0.clone(),
            now_unix_ms.saturating_add(COOLDOWN_DAYS * DAY_MS),
        );
        true
    }

    /// Retira una propuesta aprobada sin iniciar cooldown y purga su clúster de señales.
    pub fn take_proposal(&mut self, proposal_id: &str) -> Option<SkillProposal> {
        self.take_proposal_at(proposal_id, current_unix_ms())
    }

    pub fn take_proposal_at(&mut self, proposal_id: &str, now_ms: u64) -> Option<SkillProposal> {
        let pos = self.proposals.iter().position(|p| p.id == proposal_id)?;
        self.draft_overrides.remove(proposal_id);
        let removed = self.proposals.remove(pos);
        self.signals
            .retain(|signal| !removed.signature.is_similar(&signal.signature));
        self.approved_signatures
            .retain(|key, _| !SignatureKey(key.clone()).is_similar(&removed.signature));
        self.approved_signatures.insert(
            removed.signature.0.clone(),
            ApprovedSignature {
                skill_id: removed.id.clone(),
                approved_at_ms: now_ms,
            },
        );
        Some(removed)
    }

    /// Libera la supresión de firmas asociadas a una skill eliminada/desactivada.
    pub fn forget_approved_for_skill(&mut self, skill_id: &str) -> usize {
        let before = self.approved_signatures.len();
        self.approved_signatures
            .retain(|_, entry| entry.skill_id != skill_id);
        before - self.approved_signatures.len()
    }

    /// Libera una firma aprobada específica (o similar).
    pub fn forget_approved_signature(&mut self, signature: &str) -> bool {
        let target = SignatureKey::from_text(signature);
        let before = self.approved_signatures.len();
        self.approved_signatures
            .retain(|key, _| key != signature && !SignatureKey(key.clone()).is_similar(&target));
        self.approved_signatures.len() < before
    }

    fn is_cooled_down(&self, signature: &SignatureKey, now_unix_ms: u64) -> bool {
        self.cooldowns.iter().any(|(key, until)| {
            *until > now_unix_ms && SignatureKey(key.clone()).is_similar(signature)
        })
    }

    fn is_approved(&self, signature: &SignatureKey) -> bool {
        self.approved_signatures
            .keys()
            .any(|key| SignatureKey(key.clone()).is_similar(signature))
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn sanitize_signal(
    signal: &FrictionSignal,
    redactor: &Redactor,
    now_unix_ms: u64,
) -> FrictionSignal {
    let mut out = signal.clone();
    if out.ts_unix_ms == 0 {
        out.ts_unix_ms = now_unix_ms;
    }
    let sanitized_excerpt = sanitize_untrusted_text(&out.excerpt);
    let redacted_excerpt = redactor.redact(&sanitized_excerpt);
    let excerpt_changed = redacted_excerpt != out.excerpt;
    let collapsed = redacted_excerpt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let excerpt = truncate_chars(&collapsed, MAX_EXCERPT_CHARS);

    let sig_clean = sanitize_untrusted_text(out.signature.as_str());
    let sig_redacted = redactor.redact(&sig_clean);
    let sig_changed = sig_redacted != out.signature.as_str();
    if excerpt_changed || sig_changed {
        let source = if redacted_excerpt.trim().is_empty() {
            sig_redacted
        } else {
            redacted_excerpt
        };
        let truncated = truncate_chars(&source, 1024);
        out.signature = SignatureKey::from_text(&truncated);
    }
    out.session_id = sanitize_session_id(redactor, &out.session_id);
    out.excerpt = excerpt;
    out
}

fn signal_order(a: &FrictionSignal, b: &FrictionSignal) -> std::cmp::Ordering {
    (a.ts_unix_ms, &a.session_id, a.seq, a.kind).cmp(&(b.ts_unix_ms, &b.session_id, b.seq, b.kind))
}

/// Agrupa señales por firma canónica con similitud Jaccard `>= 0.70`.
pub fn cluster_signals(signals: &[FrictionSignal]) -> Vec<SignalCluster> {
    let mut sorted = signals.to_vec();
    sorted.sort_by(signal_order);
    let mut clusters: Vec<SignalCluster> = Vec::new();
    for signal in sorted {
        let matched = clusters.iter_mut().find(|cluster| {
            cluster.signature.is_similar(&signal.signature)
                || cluster
                    .signals
                    .iter()
                    .any(|member| member.signature.is_similar(&signal.signature))
        });
        if let Some(cluster) = matched {
            cluster.signals.push(signal);
        } else {
            clusters.push(SignalCluster {
                signature: signal.signature.clone(),
                signals: vec![signal],
            });
        }
    }
    clusters
}

/// Aplica el doble umbral duro `DP-004` sobre un clúster.
pub fn cluster_qualifies(cluster: &SignalCluster) -> bool {
    let sessions: BTreeSet<&str> = cluster
        .signals
        .iter()
        .map(|signal| signal.session_id.as_str())
        .collect();
    if sessions.len() < MIN_DISTINCT_SESSIONS {
        return false;
    }
    if cluster.signals.len() >= MIN_CONSISTENT_SIGNALS {
        return true;
    }
    let high_signal_sessions: BTreeSet<&str> = cluster
        .signals
        .iter()
        .filter(|signal| is_high_signal_correction(signal))
        .map(|signal| signal.session_id.as_str())
        .collect();
    high_signal_sessions.len() >= MIN_HIGH_SIGNAL_SESSIONS
}

pub fn is_high_signal_correction(signal: &FrictionSignal) -> bool {
    signal.high_signal
        && matches!(
            signal.kind,
            SignalKind::ExplicitCorrectionHighSignal | SignalKind::RepeatedErrorThenCorrection
        )
}

/// Identificador determinista de propuesta derivado de la firma normalizada.
pub fn proposal_id(signature: &SignatureKey) -> String {
    let digest = Sha256::digest(signature.0.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    format!("skill-{}", &hex[..16])
}

fn build_proposal(
    cluster: &SignalCluster,
    existing: Option<&SkillProposal>,
    skills: &[ActiveSkill],
    redactor: &Redactor,
    now_unix_ms: u64,
) -> SkillProposal {
    let mut evidence = Vec::new();
    let mut seen = BTreeSet::new();
    for signal in &cluster.signals {
        let session_id = sanitize_session_id(redactor, &signal.session_id);
        let key = (session_id.clone(), signal.seq, signal.kind);
        if !seen.insert(key) {
            continue;
        }
        let excerpt = redactor.redact(&sanitize_untrusted_text(&signal.excerpt));
        evidence.push(EvidenceRef {
            session_id,
            seq: signal.seq,
            ts_unix_ms: signal.ts_unix_ms,
            kind: signal.kind,
            excerpt: excerpt.split_whitespace().collect::<Vec<_>>().join(" "),
        });
    }
    evidence.sort_by(|a, b| {
        (a.ts_unix_ms, &a.session_id, a.seq, a.kind).cmp(&(
            b.ts_unix_ms,
            &b.session_id,
            b.seq,
            b.kind,
        ))
    });

    let sessions: BTreeSet<&str> = evidence
        .iter()
        .map(|item| item.session_id.as_str())
        .collect();
    let high_signal_count = cluster
        .signals
        .iter()
        .filter(|signal| is_high_signal_correction(signal))
        .count();
    let representative = evidence
        .first()
        .map(|item| item.excerpt.clone())
        .unwrap_or_default();
    let summary_excerpt = truncate_chars(&representative, 200);
    let problem_summary = sanitize_untrusted_text(&redactor.redact(&format!(
        "Corrección recurrente en {} sesiones ({} señales): {}",
        sessions.len(),
        evidence.len(),
        summary_excerpt
    )));
    let proposed_instruction = sanitize_untrusted_text(
        &redactor.redact(&format!("Evitar el patrón corregido: {summary_excerpt}")),
    );
    let mut triggers = cluster.signature.tokens();
    triggers.truncate(8);
    let conflicts_with = sanitize_conflicts(
        &detect_conflicts(&cluster.signature, &proposed_instruction, skills),
        redactor,
    );
    let id = existing
        .map(|proposal| proposal.id.clone())
        .unwrap_or_else(|| proposal_id(&cluster.signature));
    let created_at_ms = existing
        .map(|proposal| proposal.created_at_ms)
        .unwrap_or(now_unix_ms);

    SkillProposal {
        id,
        signature: cluster.signature.clone(),
        triggers,
        problem_summary,
        proposed_instruction,
        created_at_ms,
        updated_at_ms: now_unix_ms,
        signal_count: evidence.len(),
        session_count: sessions.len(),
        high_signal_count,
        evidence,
        conflicts_with,
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

/// Carga `learn-state.json` o devuelve estado vacío si aún no existe.
pub fn load_learn_state(path: &Path) -> Result<LearnState, LearnError> {
    ensure_private_state_parents(path)?;
    let lock_path = lock_path_for(path);
    let _lock = FileLockGuard::acquire(&lock_path, LOCK_TIMEOUT)?;
    load_learn_state_unlocked(path)
}

pub(crate) fn load_learn_state_unlocked(path: &Path) -> Result<LearnState, LearnError> {
    verify_private_state_path(path)?;
    if !path.exists() {
        return Ok(LearnState::default());
    }
    let bytes = fs::read(path)?;
    let state: LearnState = serde_json::from_slice(&bytes)?;
    Ok(state)
}

/// Persiste `learn-state.json` atómicamente con lock y permisos privados.
pub fn save_learn_state(path: &Path, state: &LearnState) -> Result<(), LearnError> {
    ensure_private_state_parents(path)?;
    let lock_path = lock_path_for(path);
    let _lock = FileLockGuard::acquire(&lock_path, LOCK_TIMEOUT)?;
    save_learn_state_unlocked(path, state)
}

pub(crate) fn save_learn_state_unlocked(path: &Path, state: &LearnState) -> Result<(), LearnError> {
    ensure_private_state_parents(path)?;
    let bytes = serde_json::to_vec_pretty(state)?;
    atomic_write_private(path, &bytes)?;
    verify_after_write(path)?;
    Ok(())
}

/// Elimina `learn-state.json` de forma atómica-coherente (`/learn reset`).
pub fn remove_learn_state(path: &Path) -> Result<(), LearnError> {
    if path.parent().is_none() {
        return Ok(());
    }
    ensure_private_state_parents(path)?;
    let lock_path = lock_path_for(path);
    let _lock = FileLockGuard::acquire(&lock_path, LOCK_TIMEOUT)?;
    remove_learn_state_unlocked(path)
}

pub(crate) fn remove_learn_state_unlocked(path: &Path) -> Result<(), LearnError> {
    verify_private_state_path(path)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(LearnError::Platform(PlatformError::Io(err))),
    }
}

pub(crate) fn learn_state_lock_path(path: &Path) -> std::path::PathBuf {
    lock_path_for(path)
}

fn lock_path_for(path: &Path) -> std::path::PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("learn-state.json");
    path.with_file_name(format!("{name}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(session: &str, seq: u64, ts: u64, text: &str, high: bool) -> FrictionSignal {
        FrictionSignal {
            kind: if high {
                SignalKind::ExplicitCorrectionHighSignal
            } else {
                SignalKind::SteeringRedirect
            },
            session_id: session.into(),
            seq,
            ts_unix_ms: ts,
            excerpt: text.into(),
            signature: SignatureKey::from_text(text),
            high_signal: high,
        }
    }

    #[test]
    fn requires_two_sessions_and_never_proposes_from_one() {
        let redactor = Redactor::from_key([1u8; 32]);
        let mut state = LearnState::default();
        let now = 1_000_000_000u64;
        let one_session = vec![
            signal("s1", 1, now - 1000, "No uses unwrap", true),
            signal("s1", 2, now - 900, "No uses unwrap nunca", true),
            signal("s1", 3, now - 800, "Corrige no uses unwrap", true),
            signal("s1", 4, now - 700, "No uses unwrap por favor", true),
        ];
        assert!(state
            .ingest_signals(&one_session, now, 30, &[], &redactor)
            .is_empty());
        assert!(state.pending_proposals().is_empty());
    }

    #[test]
    fn high_signal_pair_across_two_sessions_qualifies() {
        let redactor = Redactor::from_key([1u8; 32]);
        let mut state = LearnState::default();
        let now = 1_000_000_000u64;
        let pair = vec![
            signal("s1", 1, now - 1000, "No uses unwrap", true),
            signal("s2", 1, now - 900, "No uses unwrap", true),
        ];
        let proposals = state.ingest_signals(&pair, now, 30, &[], &redactor);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].session_count, 2);
        assert_eq!(proposals[0].high_signal_count, 2);
    }
}
