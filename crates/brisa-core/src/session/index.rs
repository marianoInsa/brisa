//! Índice secundario atómico `sessions.idx` con `FileLockGuard` y reconstrucción (`DP-002`).

use super::store::{open_and_recover, SessionEvent};
use super::SessionError;
use crate::platform::{atomic_write_private, ensure_private_dir, FileLockGuard};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionIndexEntry {
    pub session_id: String,
    pub parent_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub turns: u32,
    pub last_valid_offset: u64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionIndex {
    pub schema_version: u32,
    pub sessions: BTreeMap<String, SessionIndexEntry>,
}

impl SessionIndex {
    fn index_path(sessions_dir: &Path) -> PathBuf {
        sessions_dir.join("sessions.idx")
    }

    fn lock_path(sessions_dir: &Path) -> PathBuf {
        sessions_dir.join("sessions.idx.lock")
    }

    /// Carga `sessions.idx` o lo reconstruye determinísticamente desde `*.jsonl` si falta/corrupto.
    pub fn load_or_rebuild(sessions_dir: &Path) -> Result<Self, SessionError> {
        ensure_private_dir(sessions_dir)?;
        let idx_path = Self::index_path(sessions_dir);
        if idx_path.exists() {
            if let Ok(bytes) = fs::read(&idx_path) {
                if let Ok(idx) = serde_json::from_slice::<Self>(&bytes) {
                    if idx.schema_version == 1 {
                        return Ok(idx);
                    }
                }
            }
        }
        Self::rebuild_locked(sessions_dir)
    }

    pub fn upsert(sessions_dir: &Path, entry: SessionIndexEntry) -> Result<(), SessionError> {
        ensure_private_dir(sessions_dir)?;
        let _lock = FileLockGuard::acquire(&Self::lock_path(sessions_dir), LOCK_TIMEOUT)?;
        let mut idx = Self::load_unlocked_or_rebuild(sessions_dir)?;
        idx.sessions.insert(entry.session_id.clone(), entry);
        let bytes = serde_json::to_vec_pretty(&idx)?;
        atomic_write_private(&Self::index_path(sessions_dir), &bytes)?;
        Ok(())
    }

    pub fn remove(sessions_dir: &Path, session_id: &str) -> Result<bool, SessionError> {
        ensure_private_dir(sessions_dir)?;
        let _lock = FileLockGuard::acquire(&Self::lock_path(sessions_dir), LOCK_TIMEOUT)?;
        let mut idx = Self::load_unlocked_or_rebuild(sessions_dir)?;
        let existed = idx.sessions.remove(session_id).is_some();
        let bytes = serde_json::to_vec_pretty(&idx)?;
        atomic_write_private(&Self::index_path(sessions_dir), &bytes)?;
        Ok(existed)
    }

    pub fn rebuild_locked(sessions_dir: &Path) -> Result<Self, SessionError> {
        ensure_private_dir(sessions_dir)?;
        let _lock = FileLockGuard::acquire(&Self::lock_path(sessions_dir), LOCK_TIMEOUT)?;
        let idx = Self::scan_jsonl(sessions_dir)?;
        let bytes = serde_json::to_vec_pretty(&idx)?;
        atomic_write_private(&Self::index_path(sessions_dir), &bytes)?;
        Ok(idx)
    }

    fn load_unlocked_or_rebuild(sessions_dir: &Path) -> Result<Self, SessionError> {
        let idx_path = Self::index_path(sessions_dir);
        if idx_path.exists() {
            if let Ok(bytes) = fs::read(&idx_path) {
                if let Ok(idx) = serde_json::from_slice::<Self>(&bytes) {
                    if idx.schema_version == 1 {
                        return Ok(idx);
                    }
                }
            }
        }
        Self::scan_jsonl(sessions_dir)
    }

    fn scan_jsonl(sessions_dir: &Path) -> Result<Self, SessionError> {
        let mut sessions = BTreeMap::new();
        for entry in fs::read_dir(sessions_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok((records, _, offset)) = open_and_recover(&path) else {
                continue;
            };
            if records.is_empty() {
                continue;
            }

            let mut parent_id = None;
            let mut provider = "unknown".to_string();
            let mut model = "unknown".to_string();
            let mut title = stem.to_string();
            let created_at_ms = records.first().map(|r| r.ts_unix_ms).unwrap_or(0);
            let updated_at_ms = records
                .last()
                .map(|r| r.ts_unix_ms)
                .unwrap_or(created_at_ms);
            let mut turns = 0u32;

            for rec in &records {
                match &rec.event {
                    SessionEvent::SessionCreated {
                        parent_id: p,
                        provider: pr,
                        model: m,
                        title: t,
                        ..
                    } => {
                        parent_id = p.clone();
                        provider = pr.clone();
                        model = m.clone();
                        if !t.is_empty() {
                            title = t.clone();
                        }
                    }
                    SessionEvent::TurnSummary { .. } => {
                        turns = turns.saturating_add(1);
                    }
                    SessionEvent::HandoffRecorded {
                        to_provider,
                        to_model,
                        ..
                    } => {
                        provider = to_provider.clone();
                        model = to_model.clone();
                    }
                    _ => {}
                }
            }

            sessions.insert(
                stem.to_string(),
                SessionIndexEntry {
                    session_id: stem.to_string(),
                    parent_id,
                    provider,
                    model,
                    created_at_ms,
                    updated_at_ms,
                    turns,
                    last_valid_offset: offset,
                    title,
                },
            );
        }

        Ok(Self {
            schema_version: 1,
            sessions,
        })
    }
}
