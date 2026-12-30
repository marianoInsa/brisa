//! Extractor léxico sin dependencias para bloques `#[cfg(test)]` y `#[test]` en Rust.

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineTestKind {
    CfgTest,
    TestFn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTestSpan {
    pub start: usize,
    pub end: usize,
    pub kind: InlineTestKind,
    pub sha256_hex: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn skip_ws_and_comments(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < b.len() && depth > 0 {
                if b[i] == b'/' && b[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else {
            break;
        }
    }
    i
}

fn skip_string_or_char(b: &[u8], i: usize) -> Option<usize> {
    // Byte string b"..."
    if b[i] == b'b' && i + 1 < b.len() && b[i + 1] == b'"' {
        return skip_quoted_string(b, i + 1);
    }
    // Byte raw string br"..." or br#"..."#
    if b[i] == b'b' && i + 2 < b.len() && b[i + 1] == b'r' && (b[i + 2] == b'"' || b[i + 2] == b'#')
    {
        return skip_raw_string(b, i + 2);
    }
    if b[i] == b'"' {
        return skip_quoted_string(b, i);
    }
    if b[i] == b'r' && i + 1 < b.len() && (b[i + 1] == b'"' || b[i + 1] == b'#') {
        return skip_raw_string(b, i + 1);
    }
    // Char literal 'x', '\n', '\u{1234}' (evita confundir lifetimes 'a)
    if b[i] == b'\'' && i + 2 < b.len() {
        if b[i + 1] == b'\\' {
            let mut j = i + 2;
            while j < b.len() && b[j] != b'\'' && b[j] != b'\n' && j - i < 16 {
                j += 1;
            }
            if j < b.len() && b[j] == b'\'' {
                return Some(j + 1);
            }
        } else if b[i + 2] == b'\'' {
            return Some(i + 3);
        }
    }
    None
}

fn skip_quoted_string(b: &[u8], quote_idx: usize) -> Option<usize> {
    let mut j = quote_idx + 1;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if b[j] == b'"' {
            return Some(j + 1);
        }
        j += 1;
    }
    Some(b.len())
}

fn skip_raw_string(b: &[u8], mut j: usize) -> Option<usize> {
    let mut hashes = 0usize;
    while j < b.len() && b[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j < b.len() && b[j] == b'"' {
        j += 1;
        while j < b.len() {
            if b[j] == b'"' {
                let mut k = 0usize;
                while k < hashes && j + 1 + k < b.len() && b[j + 1 + k] == b'#' {
                    k += 1;
                }
                if k == hashes {
                    return Some(j + 1 + hashes);
                }
            }
            j += 1;
        }
        return Some(b.len());
    }
    None
}

fn find_matching_brace(b: &[u8], open_brace_idx: usize) -> Option<usize> {
    let mut i = open_brace_idx + 1;
    let mut depth = 1usize;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if i + 1 < b.len() && b[i] == b'/' && (b[i + 1] == b'/' || b[i + 1] == b'*') {
            i = skip_ws_and_comments(b, i);
            continue;
        }
        if let Some(next_i) = skip_string_or_char(b, i) {
            i = next_i;
            continue;
        }
        if b[i] == b'{' {
            depth += 1;
        } else if b[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

fn classify_attr(attr: &str) -> Option<InlineTestKind> {
    let compact: String = attr.chars().filter(|c| !c.is_whitespace()).collect();
    if compact == "#[cfg(test)]" {
        Some(InlineTestKind::CfgTest)
    } else if compact == "#[test]"
        || compact == "#[tokio::test]"
        || compact == "#[async_std::test]"
        || compact.ends_with("::test]")
    {
        Some(InlineTestKind::TestFn)
    } else {
        None
    }
}

/// Extrae todos los bloques `#[cfg(test)]` y funciones `#[test]` de nivel superior en `src`.
pub fn extract_inline_test_spans(src: &str) -> Vec<InlineTestSpan> {
    let b = src.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;

    while i < b.len() {
        if i + 1 < b.len() && b[i] == b'/' && (b[i + 1] == b'/' || b[i + 1] == b'*') {
            i = skip_ws_and_comments(b, i);
            continue;
        }
        if let Some(next_i) = skip_string_or_char(b, i) {
            i = next_i;
            continue;
        }
        if b[i] == b'#' && i + 1 < b.len() && b[i + 1] == b'[' {
            let attr_start = i;
            let mut j = i + 2;
            let mut bdepth = 1usize;
            while j < b.len() && bdepth > 0 {
                if b[j] == b'[' {
                    bdepth += 1;
                } else if b[j] == b']' {
                    bdepth -= 1;
                }
                j += 1;
            }
            if let Some(attr_slice) = src.get(attr_start..j) {
                if let Some(kind) = classify_attr(attr_slice) {
                    let mut k = skip_ws_and_comments(b, j);
                    let mut found_end = None;
                    while k < b.len() {
                        if k + 1 < b.len() && b[k] == b'/' && (b[k + 1] == b'/' || b[k + 1] == b'*')
                        {
                            k = skip_ws_and_comments(b, k);
                            continue;
                        }
                        if let Some(next_k) = skip_string_or_char(b, k) {
                            k = next_k;
                            continue;
                        }
                        if b[k] == b'{' {
                            found_end = find_matching_brace(b, k);
                            break;
                        } else if b[k] == b';' {
                            found_end = Some(k + 1);
                            break;
                        }
                        k += 1;
                    }
                    if let Some(end) = found_end {
                        spans.push(InlineTestSpan {
                            start: attr_start,
                            end,
                            kind,
                            sha256_hex: sha256_hex(&b[attr_start..end]),
                        });
                        i = end;
                        continue;
                    }
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }

    spans
}

/// Verifica en `GREEN`/`REFACTOR` que los spans de test inline de `src/*.rs` no hayan cambiado.
pub fn verify_inline_spans_unchanged(
    locked_hashes: &[String],
    new_src: &str,
) -> Result<(), String> {
    let mut new_hashes: Vec<String> = extract_inline_test_spans(new_src)
        .into_iter()
        .map(|s| s.sha256_hex)
        .collect();
    let mut expected = locked_hashes.to_vec();
    new_hashes.sort();
    expected.sort();
    if new_hashes != expected {
        return Err(
            "violación TDD: los bloques #[cfg(test)] / #[test] en código Rust son inmutables fuera de RED"
                .to_string(),
        );
    }
    Ok(())
}

/// Verifica en `RED` que la edición en `src/*.rs` no modificó el código productivo fuera de tests inline.
pub fn verify_red_only_edited_inline_tests(old_src: &str, new_src: &str) -> Result<(), String> {
    let new_spans = extract_inline_test_spans(new_src);
    if new_spans.is_empty() {
        return Err(
            "en fase RED solo puedes editar archivos de test o bloques #[cfg(test)] / #[test]"
                .to_string(),
        );
    }
    let old_prod = strip_spans_normalized(old_src, &extract_inline_test_spans(old_src));
    let new_prod = strip_spans_normalized(new_src, &new_spans);
    if old_prod != new_prod {
        return Err(
            "violación TDD en RED: no se permite modificar código productivo fuera de #[cfg(test)]"
                .to_string(),
        );
    }
    Ok(())
}

fn strip_spans_normalized(src: &str, spans: &[InlineTestSpan]) -> String {
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for span in spans {
        if span.start >= cursor && span.end <= src.len() {
            out.push_str(&src[cursor..span.start]);
            cursor = span.end;
        }
    }
    if cursor < src.len() {
        out.push_str(&src[cursor..]);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_hash_when_production_code_changes_above_cfg_test() {
        let orig = "pub fn add(a: i32, b: i32) -> i32 { a + b }\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() { let s = \"}\"; let _ = s; assert_eq!(add(1, 2), 3); }\n}\n";
        let spans_orig = extract_inline_test_spans(orig);
        assert_eq!(spans_orig.len(), 1);
        let hashes: Vec<String> = spans_orig.iter().map(|s| s.sha256_hex.clone()).collect();

        let prod_edited =
            format!("// extra line\npub fn sub(a: i32, b: i32) -> i32 {{ a - b }}\n{orig}");
        assert!(verify_inline_spans_unchanged(&hashes, &prod_edited).is_ok());

        let tampered = orig.replace("assert_eq!(add(1, 2), 3)", "assert!(true)");
        assert!(verify_inline_spans_unchanged(&hashes, &tampered).is_err());
    }

    #[test]
    fn red_allows_adding_inline_test_only() {
        let old_src = "pub fn mul(a: i32, b: i32) -> i32 { todo!() }\n";
        let new_src = "pub fn mul(a: i32, b: i32) -> i32 { todo!() }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() { assert_eq!(super::mul(2, 3), 6); }\n}\n";
        assert!(verify_red_only_edited_inline_tests(old_src, new_src).is_ok());

        let sneaky = "pub fn mul(a: i32, b: i32) -> i32 { a * b }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() { assert_eq!(super::mul(2, 3), 6); }\n}\n";
        assert!(verify_red_only_edited_inline_tests(old_src, sneaky).is_err());
    }
}
