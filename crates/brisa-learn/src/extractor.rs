//! Extractor determinista de señales de fricción sobre historial JSONL local (`KB-025`).
//!
//! Lectura 100% *read-only* y offline: no trunca ni reescribe sesiones, tolera líneas corruptas
//! y redacta todo extracto antes de exponerlo (`DP-013`, `RNF-006`).

use crate::error::LearnError;
use crate::signature::{normalize_match_text, SignatureKey};
use brisa_core::security::{sanitize_untrusted_text, Redactor};
use brisa_core::session::SessionEvent;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub const DAY_MS: u64 = 86_400_000;
pub const MAX_SESSION_SCAN_BYTES: usize = 4 * 1024 * 1024;
const MAX_EXCERPT_CHARS: usize = 280;
const MAX_SIGNATURE_CHARS: usize = 1024;
const MAX_SESSION_ID_CHARS: usize = 80;

/// Tipos deterministas de señal de fricción (`ADR-005`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    SteeringRedirect,
    ExplicitPauseAdjustment,
    ApprovalRejectionWithFeedback,
    RepeatedErrorThenCorrection,
    ExplicitCorrectionHighSignal,
}

/// Evidencia de fricción detectada en un turno concreto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrictionSignal {
    pub kind: SignalKind,
    pub session_id: String,
    pub seq: u64,
    pub ts_unix_ms: u64,
    pub excerpt: String,
    pub signature: SignatureKey,
    pub high_signal: bool,
}

#[derive(Debug, Deserialize)]
struct RawSessionRecord {
    #[serde(default)]
    schema_version: Option<u32>,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    ts_unix_ms: u64,
    #[serde(default)]
    event: Option<SessionEvent>,
}

const STRONG_CORRECTION_PHRASES: &[&str] = &[
    "no es",
    "no era",
    "incorrecto",
    "corrige",
    "corregir",
    "en realidad",
    "te dije",
    "esta mal",
    "vuelve",
    "error",
    "equivocado",
    "equivocaste",
    "no me entendiste",
    "no era eso",
    "no es asi",
    "de nuevo",
    "otra vez",
];

const APPROVAL_REJECTION_PHRASES: &[&str] = &[
    "no apruebo",
    "rechazo",
    "rechazado",
    "denegado",
    "no autorizo",
    "no permitas",
    "no confirmo",
    "cancela la aprobacion",
    "cancela esa aprobacion",
    "no acepto el cambio",
];

const PAUSE_PHRASES: &[&str] = &[
    "pausa",
    "pausar",
    "pausalo",
    "detente",
    "espera un momento",
    "alto",
    "ajusta el paso",
    "cambia el paso",
    "reanuda",
    "reanudar",
    "continua desde",
];

const STEERING_PHRASES: &[&str] = &[
    "mejor",
    "en vez de",
    "en lugar de",
    "usa",
    "haz",
    "cambia",
    "detente",
    "espera",
    "sino",
    "reinicia",
    "deshaz",
    "vuelve atras",
];

/// Escanea un directorio de sesiones `*.jsonl` sin mutarlo y devuelve señales dentro de la ventana.
pub fn scan_sessions_dir(
    sessions_dir: &Path,
    now_unix_ms: u64,
    window_days: u32,
    redactor: &Redactor,
) -> Result<Vec<FrictionSignal>, LearnError> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }

    let mut files: Vec<PathBuf> = fs::read_dir(sessions_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("jsonl"))
        .collect();
    files.sort();

    let mut signals = Vec::new();
    for path in files {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > MAX_SESSION_SCAN_BYTES as u64
        {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        if raw.len() > MAX_SESSION_SCAN_BYTES {
            continue;
        }
        let text = String::from_utf8_lossy(&raw);
        let fallback_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        signals.extend(extract_signals_from_jsonl(
            fallback_id,
            &text,
            now_unix_ms,
            window_days,
            redactor,
        ));
    }

    signals.sort_by(|a, b| {
        (a.ts_unix_ms, &a.session_id, a.seq, a.kind).cmp(&(
            b.ts_unix_ms,
            &b.session_id,
            b.seq,
            b.kind,
        ))
    });
    Ok(signals)
}

/// Extrae señales de un JSONL en memoria (útil para pruebas y trazas sintéticas).
pub fn extract_signals_from_jsonl(
    fallback_session_id: &str,
    jsonl: &str,
    now_unix_ms: u64,
    window_days: u32,
    redactor: &Redactor,
) -> Vec<FrictionSignal> {
    let cutoff = now_unix_ms.saturating_sub(u64::from(window_days) * DAY_MS);
    let mut session_id = sanitize_session_id(redactor, fallback_session_id);
    let mut signals = Vec::new();
    let mut activity_seen = false;
    let mut error_count_since_user = 0u32;

    for (line_idx, line) in jsonl.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<RawSessionRecord>(trimmed) else {
            continue; // línea corrupta o incompatible: tolerar sin abortar
        };
        if let Some(version) = record.schema_version {
            if version != 1 {
                continue;
            }
        }
        let Some(event) = record.event else {
            continue;
        };
        let ts = if record.ts_unix_ms == 0 {
            now_unix_ms
        } else {
            record.ts_unix_ms
        };
        let seq = if record.seq == 0 {
            (line_idx + 1) as u64
        } else {
            record.seq
        };

        match event {
            SessionEvent::SessionCreated {
                session_id: sid, ..
            } => {
                if !sid.is_empty() {
                    session_id = sanitize_session_id(redactor, &sid);
                }
            }
            SessionEvent::MessageAppended { role, content } => {
                let role_norm = role.to_ascii_lowercase();
                if role_norm == "assistant" {
                    activity_seen = true;
                } else if role_norm == "user" || role_norm == "human" {
                    let phrase_text = phrase_text(&content);
                    let strong = contains_any(&phrase_text, STRONG_CORRECTION_PHRASES);
                    let classification = classify(
                        &phrase_text,
                        strong,
                        error_count_since_user > 0,
                        activity_seen,
                    );
                    if let Some((kind, high_signal)) = classification {
                        if ts >= cutoff && ts <= now_unix_ms {
                            let excerpt = sanitized_excerpt(redactor, &content);
                            let sig_source = truncated_sig_source(redactor, &content);
                            let signature = SignatureKey::from_text(&sig_source);
                            if !signature.is_empty() {
                                signals.push(FrictionSignal {
                                    kind,
                                    session_id: session_id.clone(),
                                    seq,
                                    ts_unix_ms: ts,
                                    excerpt,
                                    signature,
                                    high_signal,
                                });
                            }
                        }
                    }
                    activity_seen = false;
                    error_count_since_user = 0;
                }
            }
            SessionEvent::ToolExecuted { is_error, .. } => {
                activity_seen = true;
                if is_error {
                    error_count_since_user = error_count_since_user.saturating_add(1);
                }
            }
            _ => {}
        }
    }

    signals
}

fn classify(
    phrase_text: &str,
    strong: bool,
    error_before: bool,
    activity_seen: bool,
) -> Option<(SignalKind, bool)> {
    if !activity_seen && !error_before {
        return None;
    }
    if contains_any(phrase_text, APPROVAL_REJECTION_PHRASES) {
        return Some((SignalKind::ApprovalRejectionWithFeedback, strong));
    }
    if contains_any(phrase_text, PAUSE_PHRASES) {
        return Some((SignalKind::ExplicitPauseAdjustment, strong));
    }
    if error_before && (strong || contains_any(phrase_text, STEERING_PHRASES)) {
        return Some((SignalKind::RepeatedErrorThenCorrection, strong));
    }
    if strong {
        return Some((SignalKind::ExplicitCorrectionHighSignal, true));
    }
    if contains_any(phrase_text, STEERING_PHRASES) {
        return Some((SignalKind::SteeringRedirect, false));
    }
    None
}

fn phrase_text(input: &str) -> String {
    normalize_match_text(input)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains_any(phrase_text: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {phrase_text} ");
    phrases
        .iter()
        .any(|phrase| padded.contains(&format!(" {phrase} ")))
}

/// Sanea/redacta `session_id` y lo normaliza a slug seguro o hash determinista.
pub fn sanitize_session_id(redactor: &Redactor, raw: &str) -> String {
    let sanitized = sanitize_untrusted_text(raw);
    let redacted = redactor.redact(&sanitized);
    let clean = sanitize_untrusted_text(&redacted);
    let trimmed = clean.trim();
    if !trimmed.is_empty()
        && trimmed.chars().count() <= MAX_SESSION_ID_CHARS
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
        && !trimmed.contains("..")
    {
        return trimmed.to_string();
    }
    let digest = Sha256::digest(clean.as_bytes());
    let mut out = String::with_capacity(8 + 16);
    out.push_str("session-");
    for byte in &digest[..8] {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn redacted_text(redactor: &Redactor, content: &str) -> String {
    let sanitized = sanitize_untrusted_text(content);
    redactor.redact(&sanitized)
}

fn truncated_sig_source(redactor: &Redactor, content: &str) -> String {
    truncate_chars(&redacted_text(redactor, content), MAX_SIGNATURE_CHARS)
}

fn sanitized_excerpt(redactor: &Redactor, content: &str) -> String {
    let redacted = redacted_text(redactor, content);
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, MAX_EXCERPT_CHARS)
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_redactor() -> Redactor {
        Redactor::from_key([5u8; 32])
    }

    #[test]
    fn skips_corrupt_lines_without_failing() {
        let jsonl = "not json\n{\"schema_version\":1,\"seq\":1,\"ts_unix_ms\":1000,\"event\":{\"type\":\"message_appended\",\"role\":\"assistant\",\"content\":\"hola\"}}\n{broken\n";
        let signals = extract_signals_from_jsonl("s1", jsonl, 10_000, 30, &test_redactor());
        assert!(signals.is_empty());
    }

    #[test]
    fn detects_strong_correction_after_assistant() {
        let redactor = test_redactor();
        let jsonl = r#"{"schema_version":1,"seq":1,"ts_unix_ms":1000,"event":{"type":"message_appended","role":"assistant","content":"listo"}}
{"schema_version":1,"seq":2,"ts_unix_ms":2000,"event":{"type":"message_appended","role":"user","content":"En realidad no es así, corrige el puerto"}}
"#;
        let signals = extract_signals_from_jsonl("s1", jsonl, 10_000, 30, &redactor);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::ExplicitCorrectionHighSignal);
        assert!(signals[0].high_signal);
    }
}
