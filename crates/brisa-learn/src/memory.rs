//! Ciclo de memoria (`reflect`/`ruminate`/`meditate`) e higiene de comentarios (`RF-037`, `ADR-010`).

use crate::conflict::{detect_conflicts, sanitize_conflicts, ConflictKind};
use crate::error::LearnError;
use crate::extractor::{scan_sessions_dir, FrictionSignal, DAY_MS};
use crate::private_fs::{
    ensure_private_state_parents, verify_after_write, verify_private_state_path,
};
use crate::signature::{normalize_match_text, tokenize_filtered, SignatureKey};
use crate::skill_parser::ActiveSkill;
use brisa_core::platform::{atomic_write_private, canonical_repo_hash, FileLockGuard};
use brisa_core::security::{sanitize_untrusted_text, Redactor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MEMORY_NOTES_SCHEMA_VERSION: u32 = 1;
pub const NOTE_OBSOLETE_DAYS: u64 = 60;
pub const PRINCIPLE_PROMOTION_OCCURRENCES: u32 = 3;

const MAX_NOTE_CHARS: usize = 280;
const MAX_SESSION_CHARS: usize = 80;
const MAX_EVIDENCE_PER_NOTE: usize = 16;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteOrigin {
    Reflect,
    Ruminate,
    Meditation,
}

/// Nota privada de memoria local, siempre redactada antes de persistir (`DP-013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryNote {
    pub id: String,
    pub signature: String,
    pub text: String,
    pub occurrences: u32,
    pub sessions: Vec<String>,
    pub evidence: Vec<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub last_seen_ms: u64,
    pub origin: NoteOrigin,
    pub promoted: bool,
    /// Principio recurrente detectado por `/meditate`, pendiente de aprobación humana explícita.
    #[serde(default)]
    pub promotion_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryNotesState {
    #[serde(default = "default_memory_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub notes: Vec<MemoryNote>,
}

fn default_memory_schema() -> u32 {
    MEMORY_NOTES_SCHEMA_VERSION
}

impl Default for MemoryNotesState {
    fn default() -> Self {
        Self {
            schema_version: MEMORY_NOTES_SCHEMA_VERSION,
            notes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryContradiction {
    pub note_id: String,
    pub skill_id: String,
    pub kind: ConflictKind,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeditationReport {
    pub pruned: Vec<String>,
    /// Principios ya aprobados explícitamente (no se activan en `meditate`).
    pub promoted: Vec<String>,
    /// Principios recurrentes detectados como propuesta pendiente, no ejecutables aún.
    #[serde(default)]
    pub promotion_pending: Vec<String>,
    pub contradictions: Vec<MemoryContradiction>,
    pub remaining_notes: usize,
}

/// Almacén local privado `<brisa_data_dir>/projects/<repo-hash>/memory-notes.json`.
pub struct MemoryStore {
    brisa_data_dir: PathBuf,
    workspace_root: PathBuf,
    repo_hash: String,
    state: MemoryNotesState,
}

impl MemoryStore {
    pub fn new(
        brisa_data_dir: impl Into<PathBuf>,
        workspace_root: &Path,
    ) -> Result<Self, LearnError> {
        let brisa_data_dir = brisa_data_dir.into();
        let repo_hash = canonical_repo_hash(workspace_root)?;
        let path = memory_notes_path_for(&brisa_data_dir, &repo_hash);
        let state = load_memory_state(&path)?;
        Ok(Self {
            brisa_data_dir,
            workspace_root: workspace_root.to_path_buf(),
            repo_hash,
            state,
        })
    }

    pub fn path(&self) -> PathBuf {
        memory_notes_path_for(&self.brisa_data_dir, &self.repo_hash)
    }

    pub fn repo_hash(&self) -> &str {
        &self.repo_hash
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    pub fn notes(&self) -> &[MemoryNote] {
        &self.state.notes
    }

    pub fn note(&self, id: &str) -> Option<&MemoryNote> {
        self.state.notes.iter().find(|note| note.id == id)
    }

    pub fn reload(&mut self) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()
    }

    fn lock_path(&self) -> PathBuf {
        self.path().with_file_name("memory-notes.json.lock")
    }

    fn lock(&self) -> Result<FileLockGuard, LearnError> {
        ensure_private_state_parents(&self.path())?;
        Ok(FileLockGuard::acquire(&self.lock_path(), LOCK_TIMEOUT)?)
    }

    fn reload_locked(&mut self) -> Result<(), LearnError> {
        verify_private_state_path(&self.path())?;
        self.state = load_memory_state_unlocked(&self.path())?;
        Ok(())
    }

    /// Captura post-sesión desde señales/eventos ya extraídos.
    pub fn reflect(
        &mut self,
        signals: &[FrictionSignal],
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<Vec<MemoryNote>, LearnError> {
        self.ingest_with_lock(signals, NoteOrigin::Reflect, now_ms, redactor)
    }

    /// Minado retrospectivo sobre un directorio de sesiones JSONL (`read-only`).
    pub fn ruminate(
        &mut self,
        sessions_dir: &Path,
        now_ms: u64,
        window_days: u32,
        redactor: &Redactor,
    ) -> Result<Vec<MemoryNote>, LearnError> {
        let signals = scan_sessions_dir(sessions_dir, now_ms, window_days, redactor)?;
        self.ingest_with_lock(&signals, NoteOrigin::Ruminate, now_ms, redactor)
    }

    /// Minado retrospectivo desde señales ya extraídas (útil en pruebas deterministas).
    pub fn ruminate_signals(
        &mut self,
        signals: &[FrictionSignal],
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<Vec<MemoryNote>, LearnError> {
        self.ingest_with_lock(signals, NoteOrigin::Ruminate, now_ms, redactor)
    }

    fn ingest_with_lock(
        &mut self,
        signals: &[FrictionSignal],
        origin: NoteOrigin,
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<Vec<MemoryNote>, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let touched = self.ingest_signals_unlocked(signals, origin, now_ms, redactor)?;
        self.save_unlocked(redactor)?;
        Ok(touched)
    }

    /// Auditoría periódica: contradicciones con habilidades activas, poda y propuesta de principios.
    pub fn meditate(
        &mut self,
        active_skills: &[ActiveSkill],
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<MeditationReport, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let mut report = MeditationReport::default();
        let obsolete_ms = NOTE_OBSOLETE_DAYS * DAY_MS;

        for note in &mut self.state.notes {
            if note.promoted {
                report.promoted.push(note.id.clone());
            } else if !note.promotion_pending && note.occurrences >= PRINCIPLE_PROMOTION_OCCURRENCES
            {
                // No se activa automáticamente: queda como propuesta pendiente de HITL.
                note.promotion_pending = true;
                note.updated_at_ms = now_ms;
                report.promotion_pending.push(note.id.clone());
            }
        }

        let mut kept = Vec::with_capacity(self.state.notes.len());
        for note in std::mem::take(&mut self.state.notes) {
            let empty = note.text.trim().is_empty();
            let stale = !note.promoted
                && !note.promotion_pending
                && now_ms > note.last_seen_ms.saturating_add(obsolete_ms)
                && note.occurrences < PRINCIPLE_PROMOTION_OCCURRENCES;
            if empty || stale {
                report.pruned.push(note.id);
            } else {
                kept.push(note);
            }
        }
        kept.sort_by(|a, b| a.id.cmp(&b.id));
        self.state.notes = kept;

        let mut contradictions = Vec::new();
        for note in &self.state.notes {
            let signature = SignatureKey::from_text(&note.text);
            let conflicts = sanitize_conflicts(
                &detect_conflicts(&signature, &note.text, active_skills),
                redactor,
            );
            for conflict in conflicts {
                contradictions.push(MemoryContradiction {
                    note_id: note.id.clone(),
                    skill_id: conflict.skill_id,
                    kind: conflict.kind,
                    detail: conflict.detail,
                });
            }
        }
        contradictions.sort_by(|a, b| {
            (&a.note_id, &a.skill_id, a.kind as u8).cmp(&(&b.note_id, &b.skill_id, b.kind as u8))
        });
        contradictions.dedup();
        report.contradictions = contradictions;
        report.pruned.sort();
        report.pruned.dedup();
        report.promoted.sort();
        report.promoted.dedup();
        report.promotion_pending.sort();
        report.promotion_pending.dedup();
        report.remaining_notes = self.state.notes.len();

        self.save_unlocked(redactor)?;
        Ok(report)
    }

    /// Aprueba explícitamente un principio recurrente pendiente (HITL).
    pub fn approve_principle(
        &mut self,
        note_id: &str,
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<MemoryNote, LearnError> {
        let _lock = self.lock()?;
        self.reload_locked()?;
        let note = self
            .state
            .notes
            .iter_mut()
            .find(|note| note.id == note_id)
            .ok_or_else(|| LearnError::NotFound(format!("nota de memoria {note_id}")))?;
        if !note.promotion_pending && !note.promoted {
            return Err(LearnError::Validation(format!(
                "nota {note_id} no tiene un principio pendiente de aprobación"
            )));
        }
        note.promoted = true;
        note.promotion_pending = false;
        note.updated_at_ms = now_ms;
        let result = note.clone();
        self.save_unlocked(redactor)?;
        Ok(result)
    }

    /// Redacta todas las notas y persiste atómicamente con permisos privados.
    pub fn save(&mut self, redactor: &Redactor) -> Result<(), LearnError> {
        let _lock = self.lock()?;
        self.save_unlocked(redactor)
    }

    fn save_unlocked(&mut self, redactor: &Redactor) -> Result<(), LearnError> {
        ensure_private_state_parents(&self.path())?;
        self.state.schema_version = MEMORY_NOTES_SCHEMA_VERSION;
        for note in &mut self.state.notes {
            note.signature = clean_redacted(redactor, &note.signature, 1024);
            note.text = clean_redacted(redactor, &note.text, MAX_NOTE_CHARS);
            note.sessions = note
                .sessions
                .iter()
                .map(|session| clean_redacted(redactor, session, MAX_SESSION_CHARS))
                .filter(|session| !session.is_empty())
                .collect();
            note.sessions.sort();
            note.sessions.dedup();
            note.evidence = note
                .evidence
                .iter()
                .map(|evidence| clean_redacted(redactor, evidence, MAX_NOTE_CHARS))
                .filter(|evidence| !evidence.is_empty())
                .collect();
            note.evidence.truncate(MAX_EVIDENCE_PER_NOTE);
        }
        self.state.notes.sort_by(|a, b| a.id.cmp(&b.id));

        let path = self.path();
        let bytes = serde_json::to_vec_pretty(&self.state)?;
        atomic_write_private(&path, &bytes)?;
        verify_after_write(&path)?;
        Ok(())
    }

    fn ingest_signals_unlocked(
        &mut self,
        signals: &[FrictionSignal],
        origin: NoteOrigin,
        now_ms: u64,
        redactor: &Redactor,
    ) -> Result<Vec<MemoryNote>, LearnError> {
        let mut touched_ids = BTreeSet::new();
        for signal in signals {
            let text = clean_redacted(redactor, &signal.excerpt, MAX_NOTE_CHARS);
            if text.is_empty() {
                continue;
            }
            let signature = {
                let raw_sig = signal.signature.as_str().trim();
                if raw_sig.is_empty() {
                    SignatureKey::from_text(&text).as_str().to_string()
                } else {
                    clean_redacted(redactor, raw_sig, 1024)
                }
            };
            if signature.is_empty() {
                continue;
            }
            let session = clean_redacted(redactor, &signal.session_id, MAX_SESSION_CHARS);
            let evidence = format!(
                "session={} seq={} ts={}",
                if session.is_empty() {
                    "unknown"
                } else {
                    &session
                },
                signal.seq,
                signal.ts_unix_ms
            );
            let evidence = clean_redacted(redactor, &evidence, MAX_NOTE_CHARS);
            let seen = if signal.ts_unix_ms > 0 {
                signal.ts_unix_ms.min(now_ms)
            } else {
                now_ms
            };

            if let Some(existing) = self
                .state
                .notes
                .iter_mut()
                .find(|note| note.signature == signature)
            {
                let new_evidence = !existing.evidence.iter().any(|item| item == &evidence);
                if new_evidence {
                    existing.occurrences = existing.occurrences.saturating_add(1);
                    if existing.evidence.len() < MAX_EVIDENCE_PER_NOTE {
                        existing.evidence.push(evidence);
                    }
                    if !session.is_empty() && !existing.sessions.contains(&session) {
                        existing.sessions.push(session);
                    }
                }
                existing.last_seen_ms = existing.last_seen_ms.max(seen);
                existing.updated_at_ms = now_ms;
                existing.origin = origin;
                if existing.text.is_empty() {
                    existing.text = text;
                }
                touched_ids.insert(existing.id.clone());
            } else {
                let id = note_id_for(&signature);
                let note = MemoryNote {
                    id: id.clone(),
                    signature,
                    text,
                    occurrences: 1,
                    sessions: if session.is_empty() {
                        Vec::new()
                    } else {
                        vec![session]
                    },
                    evidence: vec![evidence],
                    created_at_ms: now_ms,
                    updated_at_ms: now_ms,
                    last_seen_ms: seen,
                    origin,
                    promoted: false,
                    promotion_pending: false,
                };
                self.state.notes.push(note);
                touched_ids.insert(id);
            }
        }
        self.state.notes.sort_by(|a, b| a.id.cmp(&b.id));
        let mut touched: Vec<MemoryNote> = self
            .state
            .notes
            .iter()
            .filter(|note| touched_ids.contains(&note.id))
            .cloned()
            .collect();
        touched.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(touched)
    }
}

pub fn memory_notes_path_for(brisa_data_dir: &Path, repo_hash: &str) -> PathBuf {
    brisa_data_dir
        .join("projects")
        .join(repo_hash)
        .join("memory-notes.json")
}

fn load_memory_state(path: &Path) -> Result<MemoryNotesState, LearnError> {
    verify_private_state_path(path)?;
    load_memory_state_unlocked(path)
}

fn load_memory_state_unlocked(path: &Path) -> Result<MemoryNotesState, LearnError> {
    if !path.exists() {
        return Ok(MemoryNotesState::default());
    }
    let bytes = fs::read(path)?;
    let mut state: MemoryNotesState = serde_json::from_slice(&bytes)?;
    state.schema_version = MEMORY_NOTES_SCHEMA_VERSION;
    state.notes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(state)
}

fn note_id_for(signature: &str) -> String {
    let digest = Sha256::digest(signature.as_bytes());
    let mut out = String::with_capacity(12);
    for byte in &digest[..6] {
        let _ = write!(&mut out, "{byte:02x}");
    }
    format!("note-{out}")
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

fn clean_redacted(redactor: &Redactor, text: &str, max_chars: usize) -> String {
    let sanitized = sanitize_untrusted_text(text);
    let redacted = redactor.redact(&sanitized);
    let clean = sanitize_untrusted_text(&redacted);
    truncate_chars(&collapse(&clean), max_chars)
}

// ---------------------------------------------------------------------------
// Higiene de comentarios (auditoría read-only, sin editar archivos del usuario)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentFindingKind {
    RedundantNarrative,
    StaleTodo,
    NarrativeProse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HygienePreference {
    Type,
    Linter,
    ContractTest,
    StaticRule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentFinding {
    pub line: usize,
    pub kind: CommentFindingKind,
    pub comment: String,
    pub preference: HygienePreference,
    pub suggestion: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentHygieneReport {
    pub findings: Vec<CommentFinding>,
}

impl CommentHygieneReport {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
}

/// Audita comentarios narrativos redundantes y TODOs obsoletos sin modificar el archivo.
pub fn audit_comment_hygiene(source: &str) -> CommentHygieneReport {
    let lines: Vec<&str> = source.lines().collect();
    let mut findings = Vec::new();
    for (idx, raw_line) in lines.iter().enumerate() {
        let Some(comment) = extract_comment(raw_line) else {
            continue;
        };
        if comment.is_empty() {
            continue;
        }
        let upper = comment.to_ascii_uppercase();
        let line_no = idx + 1;
        if ["TODO", "FIXME", "HACK", "XXX"]
            .iter()
            .any(|marker| upper.contains(marker))
        {
            if !has_todo_reference(&comment) {
                findings.push(CommentFinding {
                    line: line_no,
                    kind: CommentFindingKind::StaleTodo,
                    comment: comment.clone(),
                    preference: HygienePreference::Linter,
                    suggestion:
                        "Reemplaza el TODO sin referencia por una regla de linter o un ticket verificable"
                            .to_string(),
                });
            }
            continue;
        }

        let next_code = lines[idx + 1..]
            .iter()
            .map(|line| line.trim())
            .find(|line| !line.is_empty() && extract_comment(line).is_none());
        let comment_tokens: BTreeSet<String> = tokenize_filtered(&comment).into_iter().collect();
        let code_tokens: BTreeSet<String> = next_code
            .map(|code| tokenize_filtered(code).into_iter().collect())
            .unwrap_or_default();
        let overlap = comment_tokens.intersection(&code_tokens).count();
        let normalized = normalize_match_text(&comment);
        let narrative_marker = [
            "esto ",
            "simplemente",
            "basicamente",
            "aqui ",
            "nota:",
            "explicacion",
        ]
        .iter()
        .any(|marker| normalized.contains(marker));
        let redundant = !comment_tokens.is_empty()
            && (overlap >= 2
                || (overlap >= 1 && overlap * 2 >= comment_tokens.len())
                || narrative_marker);
        let long_prose = comment.chars().count() > 100;
        let preference = hygiene_preference(&normalized);
        let contract_comment = preference == HygienePreference::ContractTest;
        if !redundant && !long_prose && !contract_comment {
            continue;
        }
        let kind = if redundant {
            CommentFindingKind::RedundantNarrative
        } else {
            CommentFindingKind::NarrativeProse
        };
        findings.push(CommentFinding {
            line: line_no,
            kind,
            comment: comment.clone(),
            preference,
            suggestion: suggestion_for(preference),
        });
    }
    CommentHygieneReport { findings }
}

fn extract_comment(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("#!") {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(
            rest.trim_start_matches('/')
                .trim_start_matches('!')
                .trim()
                .to_string(),
        );
    }
    if let Some(rest) = trimmed.strip_prefix('#') {
        return Some(rest.trim_start_matches('#').trim().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("/*") {
        return Some(rest.trim_end_matches("*/").trim().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix('*') {
        if trimmed != "*/" {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn has_todo_reference(comment: &str) -> bool {
    if comment.contains("http://") || comment.contains("https://") || comment.contains("KB-") {
        return true;
    }
    let chars: Vec<char> = comment.chars().collect();
    for idx in 0..chars.len() {
        if chars[idx] == '#'
            && chars
                .get(idx + 1)
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        {
            return true;
        }
    }
    if let Some(open) = comment.find('(') {
        if let Some(close) = comment[open + 1..].find(')') {
            if close > 0 {
                return true;
            }
        }
    }
    false
}

fn hygiene_preference(normalized: &str) -> HygienePreference {
    if [
        "nunca",
        "siempre",
        "debe",
        "invariante",
        "must",
        "never",
        "always",
        "garantiza",
        "requiere",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
    {
        return HygienePreference::ContractTest;
    }
    if [
        "tipo", "type", "struct", "enum", "nullable", "option", "result", "tipado",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
    {
        return HygienePreference::Type;
    }
    if [
        "lint", "formato", "estilo", "unused", "import", "clippy", "warning",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
    {
        return HygienePreference::Linter;
    }
    HygienePreference::StaticRule
}

fn suggestion_for(preference: HygienePreference) -> String {
    match preference {
        HygienePreference::Type => {
            "Expresa la restricción con tipos en lugar de un comentario narrativo".to_string()
        }
        HygienePreference::Linter => {
            "Convierte la nota en una regla de linter/estilo ejecutable".to_string()
        }
        HygienePreference::ContractTest => {
            "Reemplaza el comentario por un test de contrato invariante".to_string()
        }
        HygienePreference::StaticRule => {
            "Prefiere una regla estática o test verificable en lugar del comentario".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_hygiene_flags_narrative_and_todo_without_editing() {
        let source = "// esto simplemente suma uno a i\ni += 1;\n// TODO arreglar esto\n// nunca debe persistirse una sesión vacía\nassert!(!empty);\n";
        let report = audit_comment_hygiene(source);
        assert!(!report.is_clean());
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == CommentFindingKind::RedundantNarrative));
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.kind == CommentFindingKind::StaleTodo));
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.preference == HygienePreference::ContractTest));
    }

    #[test]
    fn comment_hygiene_ignores_clean_code() {
        let report = audit_comment_hygiene("fn main() {\n    let x = 1;\n}\n");
        assert!(report.is_clean());
    }
}
