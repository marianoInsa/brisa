//! Sesiones persistentes *append-only* (`resume`/`fork`/`handoff`), crash recovery y `usage.jsonl` (`KB-013`).

pub mod crc32;
pub mod index;
pub mod store;
pub mod usage;

pub use index::{SessionIndex, SessionIndexEntry};
pub use store::{
    append_record, open_and_recover, RecoveryReport, SessionEvent, SessionRecordEnvelope,
    SESSION_SCHEMA_VERSION,
};
pub use usage::{UsageLog, UsageRecord};

use crate::platform::{canonical_repo_hash, ensure_private_dir, random_bytes, PlatformError};
use crate::security::Redactor;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub enum SessionError {
    NotFound(String),
    InvalidSessionId(String),
    Io(std::io::Error),
    Json(serde_json::Error),
    Platform(PlatformError),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "sesión no encontrada: {id}"),
            Self::InvalidSessionId(id) => write!(f, "identificador de sesión inválido: {id}"),
            Self::Io(e) => write!(f, "error de E/S de sesión: {e}"),
            Self::Json(e) => write!(f, "error JSON en sesión: {e}"),
            Self::Platform(e) => write!(f, "error de plataforma en sesión: {e}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<std::io::Error> for SessionError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for SessionError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

impl From<PlatformError> for SessionError {
    fn from(err: PlatformError) -> Self {
        Self::Platform(err)
    }
}

#[derive(Debug, Clone)]
pub struct LoadedSession {
    pub session_id: String,
    pub records: Vec<SessionRecordEnvelope>,
    pub recovery: RecoveryReport,
    pub next_seq: u64,
}

/// Gestor de sesiones locales por repositorio bajo `<brisa_data_dir>/projects/<repo-hash>/sessions/`.
#[derive(Debug, Clone)]
pub struct SessionManager {
    pub brisa_data_dir: PathBuf,
    pub repo_hash: String,
    pub sessions_dir: PathBuf,
}

impl SessionManager {
    pub fn for_workspace(
        brisa_data_dir: PathBuf,
        workspace_root: &Path,
    ) -> Result<Self, SessionError> {
        let repo_hash = canonical_repo_hash(workspace_root)?;
        let sessions_dir = brisa_data_dir
            .join("projects")
            .join(&repo_hash)
            .join("sessions");
        ensure_private_dir(&sessions_dir)?;
        Ok(Self {
            brisa_data_dir,
            repo_hash,
            sessions_dir,
        })
    }

    pub fn session_file(&self, session_id: &str) -> Result<PathBuf, SessionError> {
        validate_session_id(session_id)?;
        Ok(self.sessions_dir.join(format!("{session_id}.jsonl")))
    }

    pub fn create_session(
        &self,
        provider: &str,
        model: &str,
        title: &str,
        redactor: &Redactor,
    ) -> Result<String, SessionError> {
        let session_id = generate_session_id()?;
        let now = now_unix_ms();
        let path = self.session_file(&session_id)?;
        let event = SessionEvent::SessionCreated {
            session_id: session_id.clone(),
            parent_id: None,
            provider: provider.to_string(),
            model: model.to_string(),
            title: title.to_string(),
        };
        let offset = append_record(&path, 1, now, &event, redactor)?;
        SessionIndex::upsert(
            &self.sessions_dir,
            SessionIndexEntry {
                session_id: session_id.clone(),
                parent_id: None,
                provider: provider.to_string(),
                model: model.to_string(),
                created_at_ms: now,
                updated_at_ms: now,
                turns: 0,
                last_valid_offset: offset,
                title: title.to_string(),
            },
        )?;
        Ok(session_id)
    }

    pub fn append_event(
        &self,
        session_id: &str,
        seq: u64,
        event: &SessionEvent,
        redactor: &Redactor,
    ) -> Result<u64, SessionError> {
        let path = self.session_file(session_id)?;
        if !path.exists() {
            return Err(SessionError::NotFound(session_id.to_string()));
        }
        let now = now_unix_ms();
        let offset = append_record(&path, seq, now, event, redactor)?;

        let mut idx = SessionIndex::load_or_rebuild(&self.sessions_dir)?;
        if let Some(mut entry) = idx.sessions.remove(session_id) {
            entry.updated_at_ms = now;
            entry.last_valid_offset = offset;
            if matches!(event, SessionEvent::TurnSummary { .. }) {
                entry.turns = entry.turns.saturating_add(1);
            }
            if let SessionEvent::HandoffRecorded {
                to_provider,
                to_model,
                ..
            } = event
            {
                entry.provider = to_provider.clone();
                entry.model = to_model.clone();
            }
            SessionIndex::upsert(&self.sessions_dir, entry)?;
        }
        Ok(offset)
    }

    pub fn resume_session(&self, session_id: &str) -> Result<LoadedSession, SessionError> {
        let path = self.session_file(session_id)?;
        let (records, recovery, _) = open_and_recover(&path)?;
        let next_seq = records.last().map(|r| r.seq + 1).unwrap_or(1);
        Ok(LoadedSession {
            session_id: session_id.to_string(),
            records,
            recovery,
            next_seq,
        })
    }

    pub fn fork_session(
        &self,
        parent_session_id: &str,
        redactor: &Redactor,
    ) -> Result<String, SessionError> {
        let loaded = self.resume_session(parent_session_id)?;
        let new_id = generate_session_id()?;
        let dst = self.session_file(&new_id)?;
        let now = now_unix_ms();

        let mut cloned = loaded.records;
        let mut provider = "unknown".to_string();
        let mut model = "unknown".to_string();
        let mut title = format!("fork:{parent_session_id}");
        if let Some(first) = cloned.first_mut() {
            if let SessionEvent::SessionCreated {
                provider: pr,
                model: m,
                title: t,
                ..
            } = &first.event
            {
                provider = pr.clone();
                model = m.clone();
                title = format!("{t} (fork)");
            }
            first.event = SessionEvent::SessionCreated {
                session_id: new_id.clone(),
                parent_id: Some(parent_session_id.to_string()),
                provider: provider.clone(),
                model: model.clone(),
                title: title.clone(),
            };
            // Recalcular CRC32 de la cabecera modificada.
            let raw = serde_json::to_string(&first.event)?;
            let redacted = redactor.redact(&raw);
            let ev: SessionEvent = serde_json::from_str(&redacted)?;
            let bytes = serde_json::to_vec(&ev)?;
            first.crc32 = crc32::crc32(&bytes);
            first.event = ev;
        }

        let offset = store::write_fork_records(&dst, &cloned)?;
        let turns = cloned
            .iter()
            .filter(|r| matches!(r.event, SessionEvent::TurnSummary { .. }))
            .count() as u32;

        SessionIndex::upsert(
            &self.sessions_dir,
            SessionIndexEntry {
                session_id: new_id.clone(),
                parent_id: Some(parent_session_id.to_string()),
                provider,
                model,
                created_at_ms: now,
                updated_at_ms: now,
                turns,
                last_valid_offset: offset,
                title,
            },
        )?;
        Ok(new_id)
    }

    pub fn delete_session(&self, session_id: &str) -> Result<bool, SessionError> {
        let path = self.session_file(session_id)?;
        let removed_file = if path.exists() {
            fs::remove_file(&path)?;
            true
        } else {
            false
        };
        let removed_idx = SessionIndex::remove(&self.sessions_dir, session_id)?;
        Ok(removed_file || removed_idx)
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionIndexEntry>, SessionError> {
        let idx = SessionIndex::load_or_rebuild(&self.sessions_dir)?;
        let mut entries: Vec<_> = idx.sessions.into_values().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.updated_at_ms));
        Ok(entries)
    }
}

fn validate_session_id(id: &str) -> Result<(), SessionError> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SessionError::InvalidSessionId(id.to_string()));
    }
    Ok(())
}

fn generate_session_id() -> Result<String, SessionError> {
    let bytes = random_bytes::<8>()?;
    let mut hex = String::with_capacity(16);
    for b in bytes {
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(format!("ses_{}_{hex}", now_unix_ms()))
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
