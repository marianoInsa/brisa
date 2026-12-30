//! Política de Zonas Protegidas con desvío obligatorio a decisión humana (`ADR-010`, `RF-038`).

use crate::security::is_sensitive_path;
use crate::tdd::glob::{glob_match, normalize_rel_path};
use std::path::Path;

const DEFAULT_PROTECTED_PATTERNS: &[&str] = &[
    "auth/**",
    "**/auth/**",
    "payments/**",
    "**/payments/**",
    "billing/**",
    "**/billing/**",
    "migrations/**",
    "**/migrations/**",
    "security/**",
    "**/security/**",
    ".github/workflows/**",
    ".agents/skills/**",
    "**/.env*",
    "**/*.pem",
    "**/*.key",
    ".git/hooks/**",
    ".git/config",
];

#[derive(Debug, Clone)]
pub struct ProtectedZonesPolicy {
    patterns: Vec<String>,
}

impl Default for ProtectedZonesPolicy {
    fn default() -> Self {
        Self {
            patterns: DEFAULT_PROTECTED_PATTERNS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

impl ProtectedZonesPolicy {
    pub fn with_extra_patterns(extra: Vec<String>) -> Self {
        let mut policy = Self::default();
        for pat in extra {
            if !pat.trim().is_empty() {
                policy.patterns.push(pat);
            }
        }
        policy
    }

    pub fn is_protected(&self, rel_path: &str) -> bool {
        if crate::platform::validate_relative_path(Path::new(rel_path)).is_err() {
            // Fail-closed: cualquier ruta con traversal (..) o absoluta se desvía a decisión humana.
            return true;
        }
        let norm = normalize_rel_path(Path::new(rel_path)).to_ascii_lowercase();
        if is_sensitive_path(Path::new(&norm), None) {
            return true;
        }
        self.patterns
            .iter()
            .any(|pat| glob_match(&pat.to_ascii_lowercase(), &norm))
    }

    pub fn matched_paths(&self, paths: &[String]) -> Vec<String> {
        paths
            .iter()
            .filter(|p| self.is_protected(p))
            .cloned()
            .collect()
    }
}
