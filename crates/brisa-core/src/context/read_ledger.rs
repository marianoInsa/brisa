//! *Read Ledger* SHA-256 + metadatos para omitir relecturas y bloquear sobreescrituras ciegas (`OPT-007`).

use crate::platform::{open_file_nofollow, resolve_within_workspace};
use crate::tdd::glob::normalize_rel_path;
use crate::tdd::manifest::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFingerprint {
    pub sha256_hex: String,
    pub len: u64,
    pub mtime_nanos: u128,
}

impl FileFingerprint {
    pub fn from_bytes_and_meta(bytes: &[u8], meta: Option<&Metadata>) -> Self {
        let mtime_nanos = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self {
            sha256_hex: sha256_hex(bytes),
            len: bytes.len() as u64,
            mtime_nanos,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub fingerprint: FileFingerprint,
    pub last_turn: u64,
    pub full_read: bool,
    pub ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Fresh {
        sha256_short: String,
    },
    Unchanged {
        last_turn: u64,
        sha256_short: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaleWriteError {
    BlindOverwrite { path: String },
    StaleRead { path: String, recorded_turn: u64 },
}

impl fmt::Display for StaleWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlindOverwrite { path } => write!(
                f,
                "sobreescritura ciega bloqueada: lee '{path}' antes de editarlo"
            ),
            Self::StaleRead {
                path,
                recorded_turn,
            } => write!(
                f,
                "lectura obsoleta (stale read) en '{path}': modificado externamente desde el turno {recorded_turn}"
            ),
        }
    }
}

impl std::error::Error for StaleWriteError {}

/// Registro por sesión de archivos leídos con huella SHA-256 (`OPT-007`).
#[derive(Debug, Default, Clone)]
pub struct ReadLedger {
    entries: BTreeMap<String, LedgerEntry>,
}

impl ReadLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra una lectura e indica si el contenido y rango siguen idénticos desde un turno previo.
    pub fn record_read(
        &mut self,
        rel_path: &Path,
        bytes: &[u8],
        meta: Option<&Metadata>,
        start_line: Option<usize>,
        end_line: Option<usize>,
        turn: u64,
    ) -> ReadOutcome {
        let key = normalize_rel_path(rel_path);
        let fp = FileFingerprint::from_bytes_and_meta(bytes, meta);
        let sha256_short: String = fp.sha256_hex.chars().take(12).collect();
        let is_full = start_line.is_none() && end_line.is_none();
        let req_range = start_line.map(|s| (s, end_line.unwrap_or(usize::MAX)));

        if let Some(existing) = self.entries.get_mut(&key) {
            if existing.fingerprint.sha256_hex == fp.sha256_hex
                && existing.fingerprint.len == fp.len
            {
                let covered = if existing.full_read {
                    true
                } else if let Some((rs, re)) = req_range {
                    existing.ranges.iter().any(|&(es, ee)| rs >= es && re <= ee)
                } else {
                    false
                };
                if covered {
                    return ReadOutcome::Unchanged {
                        last_turn: existing.last_turn,
                        sha256_short,
                    };
                }
                existing.last_turn = turn;
                if is_full {
                    existing.full_read = true;
                } else if let Some(r) = req_range {
                    existing.ranges.push(r);
                }
                return ReadOutcome::Fresh { sha256_short };
            }
        }

        let mut ranges = Vec::new();
        if let Some(r) = req_range {
            ranges.push(r);
        }
        self.entries.insert(
            key,
            LedgerEntry {
                fingerprint: fp,
                last_turn: turn,
                full_read: is_full,
                ranges,
            },
        );
        ReadOutcome::Fresh { sha256_short }
    }

    /// Verifica antes de escribir que el archivo fue leído y no cambió externamente.
    pub fn verify_before_write(
        &self,
        rel_path: &Path,
        current_bytes: &[u8],
        require_prior_read: bool,
    ) -> Result<(), StaleWriteError> {
        let key = normalize_rel_path(rel_path);
        let Some(entry) = self.entries.get(&key) else {
            if require_prior_read {
                return Err(StaleWriteError::BlindOverwrite { path: key });
            }
            return Ok(());
        };
        let current_sha = sha256_hex(current_bytes);
        if current_sha != entry.fingerprint.sha256_hex {
            return Err(StaleWriteError::StaleRead {
                path: key,
                recorded_turn: entry.last_turn,
            });
        }
        Ok(())
    }

    /// Actualiza la huella tras una escritura propia exitosa (evita falsos *stale reads*).
    pub fn record_own_write(
        &mut self,
        rel_path: &Path,
        new_bytes: &[u8],
        meta: Option<&Metadata>,
        turn: u64,
    ) {
        let key = normalize_rel_path(rel_path);
        let fp = FileFingerprint::from_bytes_and_meta(new_bytes, meta);
        self.entries.insert(
            key,
            LedgerEntry {
                fingerprint: fp,
                last_turn: turn,
                full_read: true,
                ranges: Vec::new(),
            },
        );
    }

    /// Detecta archivos rastreados cuyo contenido cambió en disco (fallback `DegradedLstat`).
    pub fn detect_stale_files(&self, workspace_root: &Path) -> Vec<PathBuf> {
        let mut stale = Vec::new();
        for (rel, entry) in &self.entries {
            let rel_path = Path::new(rel);
            let Ok(resolved) = resolve_within_workspace(workspace_root, rel_path, false) else {
                stale.push(rel_path.to_path_buf());
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(&resolved) else {
                stale.push(rel_path.to_path_buf());
                continue;
            };
            if meta.len() != entry.fingerprint.len {
                stale.push(rel_path.to_path_buf());
                continue;
            }
            let Ok(mut file) = open_file_nofollow(&resolved) else {
                stale.push(rel_path.to_path_buf());
                continue;
            };
            let mut buf = Vec::new();
            if file.read_to_end(&mut buf).is_err()
                || sha256_hex(&buf) != entry.fingerprint.sha256_hex
            {
                stale.push(rel_path.to_path_buf());
            }
        }
        stale
    }

    pub fn tracked_len(&self) -> usize {
        self.entries.len()
    }
}
