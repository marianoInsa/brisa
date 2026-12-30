//! Plegado de salidas envejecidas (*aged-output folding*), previews de logs y compactación (`OPT-008`).

use std::fmt::Write as _;

/// Estima tokens aproximados (heurística determinista ~4 bytes/token).
pub const fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(4)
}

/// Indica si el uso de ventana supera el umbral para disparar compactación automática.
pub fn should_compact(used_tokens: usize, context_window: usize, threshold_pct: u8) -> bool {
    if context_window == 0 {
        return false;
    }
    let limit = (context_window as u128 * threshold_pct as u128) / 100;
    (used_tokens as u128) >= limit
}

/// Pliega resultados de herramientas envejecidos conservando referencia compacta (`OPT-008`).
pub fn fold_aged_tool_output(
    tool_name: &str,
    content: &str,
    age_turns: u32,
    max_preview_chars: usize,
) -> String {
    if age_turns < 3 || content.len() <= max_preview_chars {
        return content.to_string();
    }
    let head: String = content.chars().take(max_preview_chars).collect();
    let lines = content.lines().count();
    format!(
        "[folded {tool_name}: age={age_turns} turns, lines={lines}, bytes={}]\n{head}...",
        content.len()
    )
}

/// Construye un preview compacto de logs (inicio + errores/warnings + fin + ruta al log completo).
pub fn build_log_preview(content: &str, full_log_path: Option<&str>, max_bytes: usize) -> String {
    if content.len() <= max_bytes {
        return content.to_string();
    }
    let lines: Vec<&str> = content.lines().collect();
    let mut out = String::new();

    for l in lines.iter().take(5) {
        let _ = writeln!(&mut out, "{l}");
    }

    let mut highlights = Vec::new();
    for (idx, l) in lines.iter().enumerate() {
        let lower = l.to_ascii_lowercase();
        if lower.contains("error")
            || lower.contains("warn")
            || lower.contains("panic")
            || lower.contains("failed")
        {
            highlights.push((idx + 1, *l));
            if highlights.len() >= 12 {
                break;
            }
        }
    }
    if !highlights.is_empty() {
        out.push_str("--- errores/warnings ---\n");
        for (ln, txt) in highlights {
            let _ = writeln!(&mut out, "L{ln}: {txt}");
        }
    }

    if lines.len() > 10 {
        out.push_str("--- cola ---\n");
        for l in &lines[lines.len().saturating_sub(5)..] {
            let _ = writeln!(&mut out, "{l}");
        }
    }

    if let Some(p) = full_log_path {
        let _ = writeln!(&mut out, "[log completo: {p}]");
    }

    if out.len() > max_bytes {
        let mut end = max_bytes;
        while end > 0 && !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}
