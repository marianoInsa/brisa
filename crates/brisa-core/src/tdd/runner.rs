//! Contrato estructurado de ejecución y parseo para `run_tests` anti-spoofing.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunnerKind {
    Cargo,
    JsTest,
    Pytest,
    GoTest,
    Generic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestRunVerdict {
    CompileOrSetupError {
        summary: String,
    },
    ZeroTestsExecuted {
        summary: String,
    },
    TestsFailed {
        passed: usize,
        failed: usize,
        ignored: usize,
        failed_names: BTreeSet<String>,
        passed_names: BTreeSet<String>,
    },
    TestsPassed {
        passed: usize,
        ignored: usize,
        passed_names: BTreeSet<String>,
    },
}

const FORBIDDEN_FLAGS: &[&str] = &[
    "--skip",
    "--exclude",
    "-u",
    "--update-snapshots",
    "--passWithNoTests",
    "--no-fail-on-empty",
    "--ignore",
    "-k",
    "-m",
    "-c",
    "-o",
    "--deselect",
    "-t",
    "--testNamePattern",
    "--testPathIgnorePatterns",
    "-run",
    "--manifest-path",
];

const SHELL_METACHARS: &[&str] = &[";", "&&", "||", "|", "`", "$(", ">", "<"];

/// Valida argumentos extra pasados a `run_tests` para bloquear evasión o inyección.
pub fn validate_runner_args(args: &[String]) -> Result<(), String> {
    for arg in args {
        for meta in SHELL_METACHARS {
            if arg.contains(meta) {
                return Err(format!("argumento inseguro en run_tests: {arg}"));
            }
        }
        for flag in FORBIDDEN_FLAGS {
            if arg == flag || arg.starts_with(&format!("{flag}=")) {
                return Err(format!(
                    "flag prohibido en modo TDD estricto ({flag}): {arg}"
                ));
            }
        }
    }
    Ok(())
}

/// Parsea la salida de un runner de tests en un veredicto determinista.
pub fn parse_output(
    kind: RunnerKind,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> TestRunVerdict {
    match kind {
        RunnerKind::Cargo => parse_cargo(exit_code, stdout, stderr),
        RunnerKind::Pytest => parse_pytest(exit_code, stdout, stderr),
        RunnerKind::JsTest => parse_js_test(exit_code, stdout, stderr),
        RunnerKind::GoTest => parse_go_test(exit_code, stdout, stderr),
        RunnerKind::Generic => parse_generic(exit_code, stdout, stderr),
    }
}

fn parse_cargo(exit_code: i32, stdout: &str, stderr: &str) -> TestRunVerdict {
    let combined = format!("{stdout}\n{stderr}");
    if combined.contains("error[E") || combined.contains("could not compile") {
        return TestRunVerdict::CompileOrSetupError {
            summary: first_error_line(&combined),
        };
    }

    let mut passed_names = BTreeSet::new();
    let mut failed_names = BTreeSet::new();
    let mut total_passed = 0usize;
    let mut total_failed = 0usize;
    let mut total_ignored = 0usize;
    let mut saw_summary = false;

    for line in combined.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("test ") {
            if let Some(name) = rest.strip_suffix(" ... ok") {
                passed_names.insert(name.trim().to_string());
            } else if let Some(name) = rest.strip_suffix(" ... FAILED") {
                failed_names.insert(name.trim().to_string());
            }
        }
        if t.starts_with("test result:") {
            saw_summary = true;
            total_passed += extract_count_before(t, " passed;").unwrap_or(0);
            total_failed += extract_count_before(t, " failed;").unwrap_or(0);
            total_ignored += extract_count_before(t, " ignored;").unwrap_or(0);
        }
    }

    if !saw_summary {
        if exit_code != 0 {
            return TestRunVerdict::CompileOrSetupError {
                summary: first_error_line(&combined),
            };
        }
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "cargo test no reportó resumen de ejecución".to_string(),
        };
    }

    if total_passed == 0 && total_failed == 0 {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "0 tests ejecutados".to_string(),
        };
    }

    if total_failed > 0 || exit_code != 0 {
        TestRunVerdict::TestsFailed {
            passed: total_passed,
            failed: total_failed.max(1),
            ignored: total_ignored,
            failed_names,
            passed_names,
        }
    } else {
        TestRunVerdict::TestsPassed {
            passed: total_passed,
            ignored: total_ignored,
            passed_names,
        }
    }
}

fn parse_pytest(exit_code: i32, stdout: &str, stderr: &str) -> TestRunVerdict {
    let combined = format!("{stdout}\n{stderr}");
    if exit_code == 5 || combined.contains("no tests ran") || combined.contains("collected 0 items")
    {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "pytest ejecutó 0 tests".to_string(),
        };
    }
    if exit_code == 2 || combined.contains("SyntaxError") || combined.contains("ImportError") {
        return TestRunVerdict::CompileOrSetupError {
            summary: first_error_line(&combined),
        };
    }
    let mut passed = 0usize;
    let mut failed = 0usize;
    for line in combined.lines() {
        if line.contains(" passed") || line.contains(" failed") {
            passed = extract_count_before(line, " passed").unwrap_or(passed);
            failed = extract_count_before(line, " failed").unwrap_or(failed);
        }
    }
    if passed == 0 && failed == 0 {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "pytest no reportó tests".to_string(),
        };
    }
    if failed > 0 || exit_code != 0 {
        TestRunVerdict::TestsFailed {
            passed,
            failed: failed.max(1),
            ignored: 0,
            failed_names: BTreeSet::new(),
            passed_names: BTreeSet::new(),
        }
    } else {
        TestRunVerdict::TestsPassed {
            passed,
            ignored: 0,
            passed_names: BTreeSet::new(),
        }
    }
}

fn parse_js_test(exit_code: i32, stdout: &str, stderr: &str) -> TestRunVerdict {
    let combined = format!("{stdout}\n{stderr}");
    if combined.contains("SyntaxError") || combined.contains("Cannot find module") {
        return TestRunVerdict::CompileOrSetupError {
            summary: first_error_line(&combined),
        };
    }
    let mut passed = 0usize;
    let mut failed = 0usize;
    for line in combined.lines() {
        let t = line.trim();
        if let Some(n) = extract_count_before(t, " pass") {
            passed = passed.max(n);
        }
        if let Some(n) = extract_count_before(t, " passed") {
            passed = passed.max(n);
        }
        if let Some(n) = extract_count_before(t, " fail") {
            failed = failed.max(n);
        }
        if let Some(n) = extract_count_before(t, " failed") {
            failed = failed.max(n);
        }
    }
    if passed == 0 && failed == 0 {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "runner JS ejecutó 0 tests".to_string(),
        };
    }
    if failed > 0 || exit_code != 0 {
        TestRunVerdict::TestsFailed {
            passed,
            failed: failed.max(1),
            ignored: 0,
            failed_names: BTreeSet::new(),
            passed_names: BTreeSet::new(),
        }
    } else {
        TestRunVerdict::TestsPassed {
            passed,
            ignored: 0,
            passed_names: BTreeSet::new(),
        }
    }
}

fn parse_go_test(exit_code: i32, stdout: &str, stderr: &str) -> TestRunVerdict {
    let combined = format!("{stdout}\n{stderr}");
    if combined.contains("[build failed]") || combined.contains("syntax error") {
        return TestRunVerdict::CompileOrSetupError {
            summary: first_error_line(&combined),
        };
    }
    if combined.contains("[no test files]")
        || combined.contains("testing: warning: no tests to run")
    {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "go test ejecutó 0 tests".to_string(),
        };
    }
    let mut passed_names = BTreeSet::new();
    let mut failed_names = BTreeSet::new();
    for line in combined.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("--- PASS: ") {
            if let Some(name) = rest.split_whitespace().next() {
                passed_names.insert(name.to_string());
            }
        } else if let Some(rest) = t.strip_prefix("--- FAIL: ") {
            if let Some(name) = rest.split_whitespace().next() {
                failed_names.insert(name.to_string());
            }
        }
    }
    if passed_names.is_empty() && failed_names.is_empty() {
        return parse_generic(exit_code, stdout, stderr);
    }
    if !failed_names.is_empty() || exit_code != 0 {
        TestRunVerdict::TestsFailed {
            passed: passed_names.len(),
            failed: failed_names.len().max(1),
            ignored: 0,
            failed_names,
            passed_names,
        }
    } else {
        TestRunVerdict::TestsPassed {
            passed: passed_names.len(),
            ignored: 0,
            passed_names,
        }
    }
}

fn parse_generic(exit_code: i32, stdout: &str, stderr: &str) -> TestRunVerdict {
    let combined = format!("{stdout}\n{stderr}");
    if combined.trim().is_empty() && exit_code == 0 {
        return TestRunVerdict::ZeroTestsExecuted {
            summary: "salida vacía sin tests verificables".to_string(),
        };
    }
    if exit_code == 0 {
        TestRunVerdict::TestsPassed {
            passed: 1,
            ignored: 0,
            passed_names: BTreeSet::new(),
        }
    } else {
        TestRunVerdict::TestsFailed {
            passed: 0,
            failed: 1,
            ignored: 0,
            failed_names: BTreeSet::new(),
            passed_names: BTreeSet::new(),
        }
    }
}

fn extract_count_before(line: &str, suffix: &str) -> Option<usize> {
    let idx = line.find(suffix)?;
    let prefix = line[..idx].trim_end();
    let num_str: String = prefix
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if num_str.is_empty() {
        None
    } else {
        num_str.parse().ok()
    }
}

fn first_error_line(text: &str) -> String {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("error de compilación o setup")
        .trim()
        .chars()
        .take(160)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_parser_distinguishes_compile_zero_fail_and_pass() {
        let compile = parse_output(
            RunnerKind::Cargo,
            101,
            "",
            "error[E0425]: cannot find function `foo` in this scope",
        );
        assert!(matches!(
            compile,
            TestRunVerdict::CompileOrSetupError { .. }
        ));

        let zero = parse_output(
            RunnerKind::Cargo,
            0,
            "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
            "",
        );
        assert!(matches!(zero, TestRunVerdict::ZeroTestsExecuted { .. }));

        let fail = parse_output(
            RunnerKind::Cargo,
            101,
            "test t1 ... ok\ntest t2 ... FAILED\ntest result: FAILED. 1 passed; 1 failed; 0 ignored;",
            "",
        );
        match fail {
            TestRunVerdict::TestsFailed {
                passed,
                failed,
                failed_names,
                ..
            } => {
                assert_eq!(passed, 1);
                assert_eq!(failed, 1);
                assert!(failed_names.contains("t2"));
            }
            other => panic!("unexpected verdict: {other:?}"),
        }
    }

    #[test]
    fn blocks_spoofing_flags() {
        assert!(validate_runner_args(&["--skip".into()]).is_err());
        assert!(validate_runner_args(&["--passWithNoTests".into()]).is_err());
        assert!(validate_runner_args(&["test_name;rm -rf /".into()]).is_err());
        assert!(validate_runner_args(&["my_test".into()]).is_ok());
    }
}
