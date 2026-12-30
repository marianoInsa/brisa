//! Almacenamiento JSONL *append-only* con CRC32, redacción `DP-013` y *crash recovery*.

use super::crc32::crc32;
use super::SessionError;
use crate::platform::{ensure_private_dir, ensure_private_file};
use crate::security::Redactor;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

pub const SESSION_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionEvent {
    SessionCreated {
        session_id: String,
        parent_id: Option<String>,
        provider: String,
        model: String,
        title: String,
    },
    MessageAppended {
        role: String,
        content: String,
    },
    ToolExecuted {
        tool_use_id: String,
        name: String,
        is_error: bool,
        duration_ms: u64,
        output_preview: String,
    },
    TurnSummary {
        requests: u32,
        input_tokens: u64,
        output_tokens: u64,
        cache_read_tokens: u64,
        cache_write_tokens: u64,
        ttft_ms: u64,
        tool_ms: u64,
        turn_ms: u64,
        estimated_cost_usd: f64,
    },
    HandoffRecorded {
        from_provider: String,
        to_provider: String,
        to_model: String,
        sha256: String,
        summary: String,
    },
    TddStateUpdated {
        phase: String,
        cycle: u32,
    },
    StepsUpdated {
        flow_id: Option<String>,
        revision: u64,
        progress_pct: u8,
        steps: Vec<crate::progress::ProgressStep>,
    },
    RecoveryTruncated {
        truncated_bytes: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecordEnvelope {
    pub schema_version: u32,
    pub seq: u64,
    pub ts_unix_ms: u64,
    pub crc32: u32,
    pub event: SessionEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    pub recovered_records: usize,
    pub truncated_bytes: u64,
}

/// Persiste un evento aplicando redacción `DP-013` antes de calcular CRC32 y escribir.
pub fn append_record(
    path: &Path,
    seq: u64,
    ts_unix_ms: u64,
    event: &SessionEvent,
    redactor: &Redactor,
) -> Result<u64, SessionError> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }

    let raw_event_json = serde_json::to_string(event)?;
    let redacted_json = redactor.redact(&raw_event_json);
    let redacted_event: SessionEvent = serde_json::from_str(&redacted_json)?;
    let canonical_event_bytes = serde_json::to_vec(&redacted_event)?;
    let checksum = crc32(&canonical_event_bytes);

    let env = SessionRecordEnvelope {
        schema_version: SESSION_SCHEMA_VERSION,
        seq,
        ts_unix_ms,
        crc32: checksum,
        event: redacted_event,
    };

    let mut line = serde_json::to_vec(&env)?;
    line.push(b'\n');

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(&line)?;
    file.sync_all()?;
    ensure_private_file(path)?;

    let total_len = file.metadata()?.len();
    Ok(total_len)
}

/// Lee todos los registros válidos y trunca cualquier cola corrupta por cierre abrupto.
pub fn open_and_recover(
    path: &Path,
) -> Result<(Vec<SessionRecordEnvelope>, RecoveryReport, u64), SessionError> {
    if !path.exists() {
        return Err(SessionError::NotFound(path.display().to_string()));
    }

    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)?;

    let total_len = raw.len() as u64;
    let mut records = Vec::new();
    let mut offset = 0usize;

    for chunk in raw.split_inclusive(|&b| b == b'\n') {
        if !chunk.ends_with(b"\n") {
            break;
        }
        let line_bytes = &chunk[..chunk.len() - 1];
        if line_bytes.is_empty() {
            offset += chunk.len();
            continue;
        }
        let Ok(line_str) = std::str::from_utf8(line_bytes) else {
            break;
        };
        let Ok(env) = serde_json::from_str::<SessionRecordEnvelope>(line_str) else {
            break;
        };
        if env.schema_version != SESSION_SCHEMA_VERSION {
            break;
        }
        let Ok(event_bytes) = serde_json::to_vec(&env.event) else {
            break;
        };
        if crc32(&event_bytes) != env.crc32 {
            break;
        }
        records.push(env);
        offset += chunk.len();
    }

    let valid_offset = offset as u64;
    let truncated_bytes = total_len.saturating_sub(valid_offset);
    if truncated_bytes > 0 {
        file.set_len(valid_offset)?;
        file.sync_all()?;
    }

    let report = RecoveryReport {
        recovered_records: records.len(),
        truncated_bytes,
    };
    Ok((records, report, valid_offset))
}

/// Copia los primeros `count` registros válidos a una nueva sesión (usado por `fork`).
pub fn write_fork_records(
    dst_path: &Path,
    records: &[SessionRecordEnvelope],
) -> Result<u64, SessionError> {
    if let Some(parent) = dst_path.parent() {
        ensure_private_dir(parent)?;
    }
    let mut buf = Vec::new();
    for rec in records {
        let mut line = serde_json::to_vec(rec)?;
        line.push(b'\n');
        buf.extend_from_slice(&line);
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(dst_path)?;
    f.write_all(&buf)?;
    f.sync_all()?;
    ensure_private_file(dst_path)?;
    Ok(fs::metadata(dst_path)?.len())
}
