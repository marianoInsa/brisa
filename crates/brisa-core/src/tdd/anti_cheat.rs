//! Chequeos estáticos parse-only anti-tautología y validación de stubs (`RNF-009`).

use std::path::Path;

const TAUTOLOGY_PATTERNS: &[&str] = &[
    "assert!(true)",
    "assert_eq!(1,1)",
    "assert_eq!(true,true)",
    "assert_ne!(1,2)",
    "expect(true).tobe(true)",
    "expect(1).tobe(1)",
    "assert true",
    "assert 1==1",
];

const SKIP_MARKERS: &[&str] = &[
    "#[ignore",
    ".skip(",
    "xit(",
    "xdescribe(",
    "@pytest.mark.skip",
    "@unittest.skip",
    "t.Skip(",
];

fn strip_comments_basic(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('#') && !trimmed.starts_with("#[") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn has_real_assertion(path: &Path, code_no_comments: &str) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "rs" => {
            code_no_comments.contains("assert!(")
                || code_no_comments.contains("assert_eq!(")
                || code_no_comments.contains("assert_ne!(")
                || code_no_comments.contains("debug_assert")
                || code_no_comments.contains("should_panic")
        }
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => {
            code_no_comments.contains("expect(")
                || code_no_comments.contains("assert.")
                || code_no_comments.contains("assert(")
                || code_no_comments.contains("toThrow")
                || code_no_comments.contains("toEqual")
                || code_no_comments.contains("toBe(")
        }
        "py" => {
            code_no_comments.contains("assert ")
                || code_no_comments.contains("self.assert")
                || code_no_comments.contains("pytest.raises")
        }
        "go" => {
            code_no_comments.contains("t.Error")
                || code_no_comments.contains("t.Fatal")
                || code_no_comments.contains("assert.")
                || code_no_comments.contains("require.")
        }
        _ => {
            code_no_comments.contains("assert")
                || code_no_comments.contains("expect(")
                || code_no_comments.contains("should")
        }
    }
}

/// Valida en modo *parse-only* (`RNF-009`) que el test en `RED` tenga aserciones reales y no tautologías.
pub fn check_red_test_quality(path: &Path, content: &str) -> Result<(), String> {
    let code = strip_comments_basic(content);
    if code.trim().is_empty() {
        return Err(format!(
            "test rechazado en RED ({}): archivo vacío o solo comentarios",
            path.display()
        ));
    }

    let compact_lower: String = code
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect();

    for skip in SKIP_MARKERS {
        let skip_compact = skip.to_lowercase();
        if compact_lower.contains(&skip_compact) {
            return Err(format!(
                "test rechazado en RED ({}): marcador skip/ignore prohibido ({skip})",
                path.display()
            ));
        }
    }

    for tautology in TAUTOLOGY_PATTERNS {
        let pat_compact: String = tautology
            .chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(|c| c.to_lowercase())
            .collect();
        if compact_lower.contains(&pat_compact) {
            return Err(format!(
                "test rechazado en RED ({}): aserción tautológica detectada ({tautology})",
                path.display()
            ));
        }
    }

    if !has_real_assertion(path, &code) {
        return Err(format!(
            "test rechazado en RED ({}): no contiene ninguna aserción verificable",
            path.display()
        ));
    }

    Ok(())
}

/// Valida que una edición en `RedStub` solo agregue firmas/stubs sin lógica de negocio.
pub fn check_stub_only_edit(old_content: &str, new_content: &str) -> Result<(), String> {
    let old_lines: Vec<&str> = old_content.lines().map(str::trim).collect();
    let mut added_non_empty = Vec::new();
    for line in new_content.lines().map(str::trim) {
        if !line.is_empty() && !old_lines.contains(&line) {
            added_non_empty.push(line);
        }
    }
    if added_non_empty.is_empty() {
        return Err("edición en RedStub sin cambios detectables".to_string());
    }

    let joined = added_non_empty.join("\n");
    let has_stub_marker = joined.contains("todo!(")
        || joined.contains("unimplemented!(")
        || joined.contains("panic!(")
        || joined.contains("throw new Error")
        || joined.contains("raise NotImplementedError")
        || joined.contains("panic(\"");

    if !has_stub_marker {
        return Err(
            "en subestado RedStub solo se permiten stubs explícitos (todo!(), unimplemented!(), throw new Error, NotImplementedError)"
                .to_string(),
        );
    }

    for forbidden in ["if ", "match ", "for ", "while ", "loop "] {
        if added_non_empty.iter().any(|l| l.starts_with(forbidden)) {
            return Err(format!(
                "en subestado RedStub no se permite lógica de control ({forbidden})"
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tautologies_empty_and_skips() {
        assert!(check_red_test_quality(Path::new("t.rs"), "fn t() { assert!(true); }").is_err());
        assert!(check_red_test_quality(Path::new("t.rs"), "// only comment").is_err());
        assert!(check_red_test_quality(
            Path::new("t.rs"),
            "#[ignore]\n#[test]\nfn t() { assert_eq!(1, 2); }"
        )
        .is_err());
        assert!(check_red_test_quality(
            Path::new("t.rs"),
            "#[test]\nfn t() { assert_eq!(add(2, 3), 5); }"
        )
        .is_ok());
    }

    #[test]
    fn stub_check_allows_todo_and_blocks_logic() {
        let old = "pub fn a() {}\n";
        let good = "pub fn a() {}\npub fn b() -> i32 { todo!() }\n";
        let bad = "pub fn a() {}\npub fn b(x: i32) -> i32 {\nif x > 0 { 1 } else { 0 }\n}\n";
        assert!(check_stub_only_edit(old, good).is_ok());
        assert!(check_stub_only_edit(old, bad).is_err());
    }
}
