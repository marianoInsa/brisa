//! Motor TDD Estricto Anti-Trampa de Brisa (`ADR-011`, `RF-039`, `CA-017`).

pub mod anti_cheat;
pub mod glob;
pub mod holdout;
pub mod inline_rust;
pub mod manifest;
pub mod mutation;
pub mod policy;
pub mod runner;
pub mod sandbox;
pub mod state;

pub use holdout::{
    run_holdout_verification, HoldoutIsolationGate, HoldoutStore, HoldoutTestFile, HoldoutVerdict,
};
pub use manifest::{ManifestViolation, TestLockManifest, ViolationKind};
pub use mutation::{
    apply_two_room_and_mutation, generate_diff_scoped_mutants, run_mutation_lite, DiffHunk,
    MutantCandidate, MutantKind, MutantRunStatus, MutationReport,
};
pub use policy::{SharedTddWriteGate, TddWriteGatePolicy};
pub use runner::{RunnerKind, TestRunVerdict};
pub use state::{PhaseKind, TddSession};

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TddConfig {
    pub test_patterns: Vec<String>,
    pub fixture_patterns: Vec<String>,
    pub runner_configs: Vec<String>,
    pub extra_ignored_dirs: Vec<String>,
    pub max_ram_cache_bytes: usize,
    pub max_violations_per_cycle: u8,
    pub max_amendments_per_cycle: u8,
    pub strict_review_red: bool,
}

impl Default for TddConfig {
    fn default() -> Self {
        Self {
            test_patterns: vec![
                "**/tests/**".into(),
                "**/test/**".into(),
                "**/*_test.rs".into(),
                "**/*.test.ts".into(),
                "**/*.spec.ts".into(),
                "**/*.test.js".into(),
                "**/*.spec.js".into(),
                "**/test_*.py".into(),
                "**/*_test.py".into(),
                "**/*_test.go".into(),
            ],
            fixture_patterns: vec!["**/fixtures/**".into(), "**/__snapshots__/**".into()],
            runner_configs: vec![
                "Cargo.toml".into(),
                "Cargo.lock".into(),
                "package.json".into(),
                "tsconfig.json".into(),
                "vitest.config.*".into(),
                "jest.config.*".into(),
                "pytest.ini".into(),
                "pyproject.toml".into(),
                "go.mod".into(),
            ],
            extra_ignored_dirs: Vec::new(),
            max_ram_cache_bytes: 2 * 1024 * 1024, // 2 MiB (OPT-003)
            max_violations_per_cycle: 3,
            max_amendments_per_cycle: 2,
            strict_review_red: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TddEvent {
    StubModeEnabled {
        reason: String,
    },
    AwaitingRedApproval {
        failed: usize,
    },
    PhaseChanged {
        cycle: u32,
        phase: PhaseKind,
    },
    TamperHealed {
        violations: Vec<ManifestViolation>,
        strikes: u8,
    },
    CircuitBreakerTripped {
        cycle: u32,
        strikes: u8,
        reason: String,
    },
}

#[derive(Debug)]
pub enum TddError {
    Io(std::io::Error),
    WriteDenied(String),
    TransitionRejected(String),
    AntiCheat(String),
    PathSecurity(String),
    Persistence(String),
    Sandbox(String),
    CircuitBreakerOpen(String),
    Internal(String),
}

impl fmt::Display for TddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "error de E/S TDD: {e}"),
            Self::WriteDenied(r) => write!(f, "escritura denegada por TDD: {r}"),
            Self::TransitionRejected(r) => write!(f, "transición TDD rechazada: {r}"),
            Self::AntiCheat(r) => write!(f, "control anti-trampa TDD: {r}"),
            Self::PathSecurity(r) => write!(f, "ruta insegura en TDD: {r}"),
            Self::Persistence(r) => write!(f, "persistencia TDD: {r}"),
            Self::Sandbox(r) => write!(f, "sandbox TDD: {r}"),
            Self::CircuitBreakerOpen(r) => write!(f, "circuit breaker TDD activo: {r}"),
            Self::Internal(r) => write!(f, "error interno TDD: {r}"),
        }
    }
}

impl std::error::Error for TddError {}

impl From<std::io::Error> for TddError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<crate::platform::PlatformError> for TddError {
    fn from(err: crate::platform::PlatformError) -> Self {
        match err {
            crate::platform::PlatformError::Io(io) => Self::Io(io),
            other => Self::PathSecurity(other.to_string()),
        }
    }
}

/// Genera una nota append-only delimitada por nonce (`OPT-005`, `OPT-015`) sin alterar tools.
pub fn format_phase_note(nonce_hex: &str, phase: PhaseKind, cycle: u32, detail: &str) -> String {
    let tag = format!("brisa_ctx_{nonce_hex}");
    format!("<{tag}>\n[TDD cycle={cycle} phase={phase:?}] {detail}\n</{tag}>")
}
