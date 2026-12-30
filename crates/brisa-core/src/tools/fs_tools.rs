//! Herramientas de sistema de archivos (`read_file`, `edit_file`, `write_file`) con confinamiento anti-symlink.

use super::ToolContext;
use crate::platform::{atomic_write_private, open_file_nofollow, resolve_within_workspace};
use crate::security::{sanitize_untrusted_text, ActionDecision, ToolAction};
use std::io::Read;
use std::path::Path;

pub const MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;

pub fn read_file_tool(
    ctx: &ToolContext,
    raw_path: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> Result<String, String> {
    let path = Path::new(raw_path);
    match ctx.security.evaluate(&ToolAction::ReadFile { path }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return Err(format!(
                "confirmación requerida para read_file ({reason}): {impact}"
            ));
        }
        ActionDecision::Deny { reason } => return Err(format!("read_file denegado: {reason}")),
    }

    let resolved = resolve_within_workspace(&ctx.security.workspace_root, path, false)
        .map_err(|e| format!("ruta inválida en read_file: {e}"))?;
    let mut file = open_file_nofollow(&resolved)
        .map_err(|e| format!("no se pudo abrir {}: {e}", resolved.display()))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| format!("error leyendo {}: {e}", resolved.display()))?;

    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let start = start_line.unwrap_or(1).max(1);
    let end = end_line.unwrap_or(total_lines).min(total_lines);

    let mut out = String::new();
    if start <= end && total_lines > 0 {
        for (idx, line) in lines[start - 1..end].iter().enumerate() {
            use std::fmt::Write as _;
            let _ = writeln!(&mut out, "{}: {line}", start + idx);
            if out.len() >= MAX_TOOL_OUTPUT_BYTES {
                out.truncate(truncate_utf8_boundary(&out, MAX_TOOL_OUTPUT_BYTES));
                out.push_str("\n[output truncated at 64 KiB]");
                break;
            }
        }
    }

    let redacted = ctx.redactor.redact(&out);
    Ok(sanitize_untrusted_text(&redacted))
}

pub fn write_file_tool(ctx: &ToolContext, raw_path: &str, content: &str) -> Result<String, String> {
    let path = Path::new(raw_path);
    match ctx.security.evaluate(&ToolAction::WriteFile {
        path,
        new_content: content,
    }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return Err(format!(
                "confirmación requerida para write_file ({reason}): {impact}"
            ));
        }
        ActionDecision::Deny { reason } => return Err(format!("write_file denegado: {reason}")),
    }

    let resolved = resolve_within_workspace(&ctx.security.workspace_root, path, true)
        .map_err(|e| format!("ruta inválida en write_file: {e}"))?;

    atomic_write_private(&resolved, content.as_bytes())
        .map_err(|e| format!("error escribiendo {}: {e}", resolved.display()))?;

    Ok(format!("escrito {} ({} bytes)", raw_path, content.len()))
}

pub fn edit_file_tool(
    ctx: &ToolContext,
    raw_path: &str,
    old_text: Option<&str>,
    new_text: Option<&str>,
    patch: Option<&str>,
) -> Result<String, String> {
    let path = Path::new(raw_path);
    if ctx.security.mode == crate::security::ApprovalMode::Read {
        return Err("edit_file denegado: modo read prohíbe escrituras en disco".into());
    }
    let resolved = resolve_within_workspace(&ctx.security.workspace_root, path, false)
        .map_err(|e| format!("ruta inválida en edit_file: {e}"))?;

    let mut file = open_file_nofollow(&resolved)
        .map_err(|e| format!("no se pudo abrir {}: {e}", resolved.display()))?;
    let mut current_bytes = Vec::new();
    file.read_to_end(&mut current_bytes)
        .map_err(|e| format!("error leyendo {}: {e}", resolved.display()))?;
    let current = String::from_utf8(current_bytes)
        .map_err(|_| format!("archivo no es UTF-8 válido: {raw_path}"))?;

    let updated = if let Some(patch_str) = patch {
        apply_unified_patch(&current, patch_str)?
    } else if let (Some(old), Some(new)) = (old_text, new_text) {
        if old.is_empty() {
            return Err("old_text no puede estar vacío en edit_file".into());
        }
        let count = current.matches(old).count();
        if count == 0 {
            return Err(format!("no se encontró old_text en {raw_path}"));
        }
        if count > 1 {
            return Err(format!(
                "old_text coincide {count} veces en {raw_path}; aporta más contexto"
            ));
        }
        current.replacen(old, new, 1)
    } else {
        return Err("edit_file requiere (old_text + new_text) o patch".into());
    };

    match ctx.security.evaluate(&ToolAction::EditFile {
        path,
        old_content: Some(&current),
        new_content: &updated,
    }) {
        ActionDecision::Allow => {}
        ActionDecision::RequireConfirmation { reason, impact, .. } => {
            return Err(format!(
                "confirmación requerida para edit_file ({reason}): {impact}"
            ));
        }
        ActionDecision::Deny { reason } => return Err(format!("edit_file denegado: {reason}")),
    }

    atomic_write_private(&resolved, updated.as_bytes())
        .map_err(|e| format!("error guardando {}: {e}", resolved.display()))?;

    Ok(format!("editado {raw_path} ({} bytes)", updated.len()))
}

/// Aplica un patch unificado estándar (`@@ -start,count +start,count @@`) sobre texto en memoria.
fn apply_unified_patch(original: &str, patch: &str) -> Result<String, String> {
    let had_trailing_nl = original.ends_with('\n');
    let orig_lines: Vec<&str> = original.lines().collect();
    let patch_lines: Vec<&str> = patch.lines().collect();

    let mut out: Vec<String> = Vec::with_capacity(orig_lines.len());
    let mut orig_idx = 0usize;
    let mut i = 0usize;
    let mut applied_hunks = 0usize;

    while i < patch_lines.len() {
        let line = patch_lines[i];
        if !line.starts_with("@@") {
            i += 1;
            continue;
        }
        let old_start = parse_hunk_old_start(line)?;
        let target_idx = old_start.saturating_sub(1);
        if target_idx < orig_idx || target_idx > orig_lines.len() {
            return Err(format!("hunk fuera de rango en línea {old_start}"));
        }
        while orig_idx < target_idx {
            out.push(orig_lines[orig_idx].to_string());
            orig_idx += 1;
        }
        applied_hunks += 1;
        i += 1;

        while i < patch_lines.len() && !patch_lines[i].starts_with("@@") {
            let h = patch_lines[i];
            if let Some(ctx) = h.strip_prefix(' ') {
                if orig_idx >= orig_lines.len() || orig_lines[orig_idx] != ctx {
                    return Err(format!(
                        "contexto de hunk no coincide cerca de línea {}",
                        orig_idx + 1
                    ));
                }
                out.push(orig_lines[orig_idx].to_string());
                orig_idx += 1;
            } else if let Some(del) = h.strip_prefix('-') {
                if orig_idx >= orig_lines.len() || orig_lines[orig_idx] != del {
                    return Err(format!(
                        "línea a eliminar no coincide en línea {}",
                        orig_idx + 1
                    ));
                }
                orig_idx += 1;
            } else if let Some(add) = h.strip_prefix('+') {
                out.push(add.to_string());
            } else if h.starts_with("\\ No newline") {
                // Ignorar marcador estándar diff.
            } else {
                return Err(format!("prefijo inválido en hunk: {h}"));
            }
            i += 1;
        }
    }

    if applied_hunks == 0 {
        return Err("patch unificado sin bloques @@ válidos".into());
    }
    while orig_idx < orig_lines.len() {
        out.push(orig_lines[orig_idx].to_string());
        orig_idx += 1;
    }

    let mut result = out.join("\n");
    if had_trailing_nl || !result.is_empty() {
        result.push('\n');
    }
    Ok(result)
}

fn parse_hunk_old_start(header: &str) -> Result<usize, String> {
    let minus_pos = header
        .find('-')
        .ok_or_else(|| format!("cabecera hunk inválida: {header}"))?;
    let after = &header[minus_pos + 1..];
    let num_str: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    num_str
        .parse::<usize>()
        .map_err(|_| format!("número de línea inválido en hunk: {header}"))
}

pub fn truncate_utf8_boundary(s: &str, max_bytes: usize) -> usize {
    let mut end = max_bytes.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}
