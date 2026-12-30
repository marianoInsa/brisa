//! Extractor léxico de *outlines* / firmas sin C FFI ni `tree-sitter` (`OPT-009`).

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineItem {
    pub kind: &'static str,
    pub name: String,
    pub line: usize,
    pub signature: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    TsJs,
    Python,
    Go,
    Unknown,
}

fn detect_lang(path: &Path) -> Lang {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("rs") => Lang::Rust,
        Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs") => Lang::TsJs,
        Some("py") => Lang::Python,
        Some("go") => Lang::Go,
        _ => Lang::Unknown,
    }
}

/// Extrae símbolos principales (funciones, structs, clases, módulos) con sus líneas.
pub fn extract_outline(path: &Path, content: &str) -> Vec<OutlineItem> {
    let lang = detect_lang(path);
    if lang == Lang::Unknown {
        return Vec::new();
    }

    let mut items = Vec::new();
    let mut in_block_comment = false;

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if lang != Lang::Python {
            if in_block_comment {
                if let Some(end) = trimmed.find("*/") {
                    in_block_comment = false;
                    let after = trimmed[end + 2..].trim();
                    if after.is_empty() {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with("/*") {
                if !trimmed.contains("*/") {
                    in_block_comment = true;
                }
                continue;
            }
        } else if trimmed.starts_with('#') {
            continue;
        }

        if let Some(item) = match lang {
            Lang::Rust => parse_rust_line(trimmed, line_no),
            Lang::TsJs => parse_tsjs_line(trimmed, line_no),
            Lang::Python => parse_python_line(trimmed, line_no),
            Lang::Go => parse_go_line(trimmed, line_no),
            Lang::Unknown => None,
        } {
            items.push(item);
        }
    }

    items
}

fn parse_rust_line(t: &str, line: usize) -> Option<OutlineItem> {
    let rest = strip_rust_vis(t);
    let (kind, after) = if let Some(a) = rest.strip_prefix("async fn ") {
        ("fn", a)
    } else if let Some(a) = rest.strip_prefix("fn ") {
        ("fn", a)
    } else if let Some(a) = rest.strip_prefix("struct ") {
        ("struct", a)
    } else if let Some(a) = rest.strip_prefix("enum ") {
        ("enum", a)
    } else if let Some(a) = rest.strip_prefix("trait ") {
        ("trait", a)
    } else if let Some(a) = rest.strip_prefix("mod ") {
        ("mod", a)
    } else if let Some(a) = rest.strip_prefix("impl ") {
        ("impl", a)
    } else {
        ("impl", rest.strip_prefix("impl<")?)
    };

    let name = extract_ident(after);
    if name.is_empty() {
        return None;
    }
    Some(OutlineItem {
        kind,
        name,
        line,
        signature: compact_sig(t),
    })
}

fn strip_rust_vis(mut t: &str) -> &str {
    if let Some(r) = t.strip_prefix("pub(crate) ") {
        t = r.trim_start();
    } else if let Some(r) = t.strip_prefix("pub(super) ") {
        t = r.trim_start();
    } else if let Some(r) = t.strip_prefix("pub ") {
        t = r.trim_start();
    }
    t
}

fn parse_tsjs_line(t: &str, line: usize) -> Option<OutlineItem> {
    let rest = t
        .strip_prefix("export default ")
        .or_else(|| t.strip_prefix("export "))
        .unwrap_or(t)
        .trim_start();
    let (kind, after) = if let Some(a) = rest.strip_prefix("async function ") {
        ("function", a)
    } else if let Some(a) = rest.strip_prefix("function ") {
        ("function", a)
    } else if let Some(a) = rest.strip_prefix("class ") {
        ("class", a)
    } else if let Some(a) = rest.strip_prefix("interface ") {
        ("interface", a)
    } else if let Some(a) = rest.strip_prefix("type ") {
        ("type", a)
    } else {
        ("enum", rest.strip_prefix("enum ")?)
    };
    let name = extract_ident(after);
    if name.is_empty() {
        return None;
    }
    Some(OutlineItem {
        kind,
        name,
        line,
        signature: compact_sig(t),
    })
}

fn parse_python_line(t: &str, line: usize) -> Option<OutlineItem> {
    let (kind, after) = if let Some(a) = t.strip_prefix("async def ") {
        ("def", a)
    } else if let Some(a) = t.strip_prefix("def ") {
        ("def", a)
    } else {
        ("class", t.strip_prefix("class ")?)
    };
    let name = extract_ident(after);
    if name.is_empty() {
        return None;
    }
    Some(OutlineItem {
        kind,
        name,
        line,
        signature: compact_sig(t),
    })
}

fn parse_go_line(t: &str, line: usize) -> Option<OutlineItem> {
    let (kind, after) = if let Some(a) = t.strip_prefix("func ") {
        ("func", a)
    } else {
        ("type", t.strip_prefix("type ")?)
    };
    let name = if after.starts_with('(') {
        // Método con receptor: `func (r *Recv) Name(...)`
        after
            .find(')')
            .map(|p| extract_ident(after[p + 1..].trim_start()))
            .unwrap_or_default()
    } else {
        extract_ident(after)
    };
    if name.is_empty() {
        return None;
    }
    Some(OutlineItem {
        kind,
        name,
        line,
        signature: compact_sig(t),
    })
}

fn extract_ident(s: &str) -> String {
    s.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

fn compact_sig(s: &str) -> String {
    s.trim_end_matches('{').trim().chars().take(120).collect()
}
