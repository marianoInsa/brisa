//! Motor Mutation-Lite diff-scoped sobre líneas modificadas en `GREEN` (`KB-045`, `ADR-011`, `DP-024`).

use crate::factory::EvidenceArtifact;
use crate::isolation::IsolatedWorktree;
use crate::platform::{atomic_write_private, open_file_nofollow, resolve_within_workspace};
use crate::tdd::holdout::HoldoutVerdict;
use crate::tdd::inline_rust::extract_inline_test_spans;
use crate::tdd::runner::TestRunVerdict;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub rel_path: String,
    /// Números de línea 1-based modificados o añadidos en `GREEN`.
    pub modified_lines: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutantKind {
    RelationalFlip,
    BooleanFlip,
    BoundaryShift,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantCandidate {
    pub id: String,
    pub rel_path: String,
    pub line_number: usize,
    pub kind: MutantKind,
    pub original_line: String,
    pub mutated_line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutantRunStatus {
    Killed,
    Survived,
    TimedOut,
    CompileError,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MutationReport {
    pub total_mutants: usize,
    pub killed: usize,
    pub survived: usize,
    pub timed_out: usize,
    pub compile_errors: usize,
    pub surviving_locations: Vec<String>,
}

impl MutationReport {
    pub const fn is_gate_green(&self) -> bool {
        self.survived == 0
    }
}

/// Genera `1..=5` mutantes determinísticos (*parse-only*) exclusivamente sobre líneas del diff `GREEN`.
pub fn generate_diff_scoped_mutants(
    workspace_root: &Path,
    hunks: &[DiffHunk],
    max_mutants: usize,
) -> Result<Vec<MutantCandidate>, String> {
    let limit = max_mutants.clamp(1, 5);
    let mut out = Vec::new();

    for hunk in hunks {
        if out.len() >= limit {
            break;
        }
        let resolved = resolve_within_workspace(workspace_root, Path::new(&hunk.rel_path), false)
            .map_err(|e| e.to_string())?;
        let mut f = open_file_nofollow(&resolved).map_err(|e| e.to_string())?;
        let mut content = String::new();
        f.read_to_string(&mut content).map_err(|e| e.to_string())?;

        let inline_test_lines = if hunk.rel_path.ends_with(".rs") {
            inline_test_line_numbers(&content)
        } else {
            BTreeSet::new()
        };

        let lines: Vec<&str> = content.lines().collect();
        for &ln in &hunk.modified_lines {
            if out.len() >= limit {
                break;
            }
            if ln == 0 || ln > lines.len() || inline_test_lines.contains(&ln) {
                continue;
            }
            let orig = lines[ln - 1];
            let trimmed = orig.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("//")
                || trimmed.starts_with('#')
                || trimmed.starts_with("/*")
                || trimmed.starts_with('*')
            {
                continue;
            }

            if let Some((kind, mutated)) = mutate_single_line(orig) {
                out.push(MutantCandidate {
                    id: format!("M-{}", out.len() + 1),
                    rel_path: hunk.rel_path.clone(),
                    line_number: ln,
                    kind,
                    original_line: orig.to_string(),
                    mutated_line: mutated,
                });
            }
        }
    }

    Ok(out)
}

fn inline_test_line_numbers(src: &str) -> BTreeSet<usize> {
    let spans = extract_inline_test_spans(src);
    let mut excluded = BTreeSet::new();
    for sp in spans {
        let start_line = src[..sp.start.min(src.len())].matches('\n').count() + 1;
        let end_line = src[..sp.end.min(src.len())].matches('\n').count() + 1;
        for ln in start_line..=end_line {
            excluded.insert(ln);
        }
    }
    excluded
}

fn mutate_single_line(line: &str) -> Option<(MutantKind, String)> {
    // 1. Operadores relacionales
    for (from, to) in [
        (" == ", " != "),
        (" != ", " == "),
        (" <= ", " < "),
        (" >= ", " > "),
        (" < ", " <= "),
        (" > ", " >= "),
    ] {
        if let Some(pos) = line.find(from) {
            let mut mutated = String::with_capacity(line.len() + 2);
            mutated.push_str(&line[..pos]);
            mutated.push_str(to);
            mutated.push_str(&line[pos + from.len()..]);
            return Some((MutantKind::RelationalFlip, mutated));
        }
    }

    // 2. Operadores y literales booleanos
    for (from, to) in [(" && ", " || "), (" || ", " && ")] {
        if let Some(pos) = line.find(from) {
            let mut mutated = String::with_capacity(line.len() + 2);
            mutated.push_str(&line[..pos]);
            mutated.push_str(to);
            mutated.push_str(&line[pos + from.len()..]);
            return Some((MutantKind::BooleanFlip, mutated));
        }
    }
    for (from, to) in [("true", "false"), ("false", "true")] {
        if let Some(mutated) = replace_word_once(line, from, to) {
            return Some((MutantKind::BooleanFlip, mutated));
        }
    }

    // 3. Límites aritméticos (+ 1 <-> - 1)
    for (from, to) in [(" + 1", " - 1"), (" - 1", " + 1")] {
        if let Some(pos) = line.find(from) {
            let mut mutated = String::with_capacity(line.len() + 2);
            mutated.push_str(&line[..pos]);
            mutated.push_str(to);
            mutated.push_str(&line[pos + from.len()..]);
            return Some((MutantKind::BoundaryShift, mutated));
        }
    }

    None
}

fn replace_word_once(line: &str, needle: &str, replacement: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = line[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let left_ok = pos == 0 || !is_ident_char(bytes[pos - 1]);
        let right_ok = end == bytes.len() || !is_ident_char(bytes[end]);
        if left_ok && right_ok {
            let mut out = String::with_capacity(line.len() + replacement.len());
            out.push_str(&line[..pos]);
            out.push_str(replacement);
            out.push_str(&line[end..]);
            return Some(out);
        }
        start = end;
    }
    None
}

const fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

struct MutationWorktreeGuard(Option<IsolatedWorktree>);

impl Drop for MutationWorktreeGuard {
    fn drop(&mut self) {
        if let Some(wt) = self.0.take() {
            let _ = wt.cleanup();
        }
    }
}

/// Ejecuta los mutantes en una copia efímera aislada con timeout estricto por mutante (`<= 5 s`).
pub fn run_mutation_lite<F>(
    brisa_data_dir: &Path,
    workspace_root: &Path,
    order_id: &str,
    candidates: &[MutantCandidate],
    per_mutant_timeout: Duration,
    mut runner: F,
) -> Result<MutationReport, String>
where
    F: FnMut(&Path, Duration) -> Result<TestRunVerdict, String>,
{
    let wt = IsolatedWorktree::create(
        brisa_data_dir,
        workspace_root,
        &format!("mutation-lite-{order_id}"),
    )?;
    let guard = MutationWorktreeGuard(Some(wt));
    let wt_root = &guard.0.as_ref().expect("worktree activo").root;

    let mut report = MutationReport {
        total_mutants: candidates.len(),
        ..Default::default()
    };

    for m in candidates {
        let target = resolve_within_workspace(wt_root, Path::new(&m.rel_path), false)
            .map_err(|e| e.to_string())?;
        let mut f = open_file_nofollow(&target).map_err(|e| e.to_string())?;
        let mut orig_bytes = Vec::new();
        f.read_to_end(&mut orig_bytes).map_err(|e| e.to_string())?;
        let orig_str = String::from_utf8(orig_bytes).map_err(|e| e.to_string())?;

        let had_trailing_nl = orig_str.ends_with('\n');
        let mut lines: Vec<String> = orig_str.lines().map(ToString::to_string).collect();
        if m.line_number == 0 || m.line_number > lines.len() {
            return Err(format!(
                "line_number {} fuera de rango en {}",
                m.line_number, m.rel_path
            ));
        }
        lines[m.line_number - 1] = m.mutated_line.clone();
        let mut mutated_content = lines.join("\n");
        if had_trailing_nl {
            mutated_content.push('\n');
        }

        atomic_write_private(&target, mutated_content.as_bytes()).map_err(|e| e.to_string())?;
        let run_res = runner(wt_root, per_mutant_timeout);
        // Restaurar el archivo original en la copia efímera antes del siguiente mutante.
        atomic_write_private(&target, orig_str.as_bytes()).map_err(|e| e.to_string())?;

        match run_res {
            Ok(TestRunVerdict::TestsFailed { .. }) => {
                report.killed += 1;
            }
            Ok(TestRunVerdict::TestsPassed { .. })
            | Ok(TestRunVerdict::ZeroTestsExecuted { .. }) => {
                report.survived += 1;
                report
                    .surviving_locations
                    .push(format!("{}:{}", m.rel_path, m.line_number));
            }
            Ok(TestRunVerdict::CompileOrSetupError { .. }) => {
                report.compile_errors += 1;
            }
            Err(e) if e.to_ascii_lowercase().contains("timeout") => {
                report.timed_out += 1;
            }
            Err(e) => return Err(e),
        }
    }

    Ok(report)
}

/// Registra los resultados de Holdout y Mutation-Lite en `EvidenceArtifact` para el Gate de Fábrica.
pub fn apply_two_room_and_mutation(
    evidence: &mut EvidenceArtifact,
    holdout: &HoldoutVerdict,
    mutation: &MutationReport,
) {
    evidence.holdout_passed = Some(holdout.passed);
    evidence.mutation_survived = Some(mutation.survived as u32);
}
