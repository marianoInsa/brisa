//! Traspaso limpio `/handoff` entre familias de proveedores acotado a `<= 60 KiB` (`ADR-002`, `DP-013`).

use crate::canonical::{CanonicalMessage, ContentBlock, Role};
use crate::ProviderFamily;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

/// Límite máximo en bytes (60 KiB ≈ 15k tokens) para el resumen de `/handoff` (`ADR-002`).
pub const HANDOFF_MAX_BYTES: usize = 60 * 1024;

/// Paquete sanitizado y acotado para transferir contexto a otro proveedor/modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffPackage {
    pub source_family: ProviderFamily,
    pub target_family: ProviderFamily,
    pub summary: String,
    pub original_messages: usize,
    pub truncated: bool,
    pub sha256: String,
}

/// Construye un paquete `/handoff` aplicando `redactor` a todo texto y omitiendo `Thinking` entre familias.
pub fn build_handoff_package<F>(
    messages: &[CanonicalMessage],
    from_family: ProviderFamily,
    to_family: ProviderFamily,
    redactor: F,
) -> HandoffPackage
where
    F: Fn(&str) -> String,
{
    let same_family = from_family == to_family;
    let mut raw = String::new();
    let _ = writeln!(
        &mut raw,
        "# Handoff ({from_family:?} -> {to_family:?}, messages={})",
        messages.len()
    );

    for (idx, msg) in messages.iter().enumerate() {
        let role_label = match msg.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let _ = writeln!(&mut raw, "\n## [{idx}] {role_label}");
        for block in &msg.blocks {
            match block {
                ContentBlock::Text { text } => {
                    let clean = redactor(text);
                    let _ = writeln!(&mut raw, "{clean}");
                }
                ContentBlock::Thinking { text, family, .. } => {
                    // Los bloques `Thinking` opacos/firmados no son portables entre familias (`SPIKE-02`).
                    if same_family && *family == to_family {
                        let clean = redactor(text);
                        let _ = writeln!(&mut raw, "[thinking] {clean}");
                    }
                }
                ContentBlock::ToolUse { id, name, input } => {
                    let input_str = serde_json::to_string(input).unwrap_or_else(|_| "{}".into());
                    let clean = redactor(&input_str);
                    let _ = writeln!(&mut raw, "[tool_use {id} {name}] {clean}");
                }
                ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                } => {
                    let clean = redactor(content);
                    let _ = writeln!(
                        &mut raw,
                        "[tool_result {tool_use_id} err={is_error}] {clean}"
                    );
                }
            }
        }
    }

    let (summary, truncated) = truncate_utf8_to_bytes(&raw, HANDOFF_MAX_BYTES);
    let digest = Sha256::digest(summary.as_bytes());
    let mut sha256 = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut sha256, "{byte:02x}");
    }

    HandoffPackage {
        source_family: from_family,
        target_family: to_family,
        summary,
        original_messages: messages.len(),
        truncated,
        sha256,
    }
}

fn truncate_utf8_to_bytes(input: &str, max_bytes: usize) -> (String, bool) {
    if input.len() <= max_bytes {
        return (input.to_string(), false);
    }
    const MARKER: &str = "\n[handoff truncated]";
    let budget = max_bytes.saturating_sub(MARKER.len());
    let mut end = budget.min(input.len());
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + MARKER.len());
    out.push_str(&input[..end]);
    out.push_str(MARKER);
    (out, true)
}
