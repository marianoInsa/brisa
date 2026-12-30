//! Matcher glob sin dependencias, filtro `.gitignore` y clasificador de rutas TDD.

use serde::{Deserialize, Serialize};
use std::path::Path;

const MAX_BRACE_EXPANSIONS: usize = 32;

const DEFAULT_IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    "dist",
    "build",
    ".venv",
    "venv",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathClass {
    TestFile,
    FixtureFile,
    RunnerConfig,
    InlineRustCandidate,
    ProductionCode,
    IgnoredCache,
}

/// Normaliza separadores `\` a `/` para portabilidad Linux/Windows (`DP-001`).
pub fn normalize_rel_path(rel_path: &Path) -> String {
    let raw = rel_path.to_string_lossy();
    let replaced = raw.replace('\\', "/");
    replaced
        .strip_prefix("./")
        .unwrap_or(&replaced)
        .trim_start_matches('/')
        .to_string()
}

/// Evaluador glob ligero con soporte para `*`, `?`, `**` y `{a,b}` acotado.
pub fn glob_match(pattern: &str, rel_path: &str) -> bool {
    let norm_pat = pattern.replace('\\', "/");
    let pat_segs: Vec<&str> = norm_pat.split('/').filter(|s| !s.is_empty()).collect();
    let txt_segs: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    match_segments(&pat_segs, &txt_segs)
}

fn match_segments(pat: &[&str], txt: &[&str]) -> bool {
    if pat.is_empty() {
        return txt.is_empty();
    }
    if pat[0] == "**" {
        if pat.len() == 1 {
            return true;
        }
        for i in 0..=txt.len() {
            if match_segments(&pat[1..], &txt[i..]) {
                return true;
            }
        }
        return false;
    }
    if txt.is_empty() {
        return false;
    }
    match_segment_with_braces(pat[0], txt[0], 0) && match_segments(&pat[1..], &txt[1..])
}

fn match_segment_with_braces(pat: &str, txt: &str, depth: usize) -> bool {
    if depth >= 4 {
        return wildcard_match(pat.as_bytes(), txt.as_bytes());
    }
    if let (Some(open), Some(close)) = (pat.find('{'), pat.find('}')) {
        if open < close {
            let prefix = &pat[..open];
            let suffix = &pat[close + 1..];
            for (idx, alt) in pat[open + 1..close].split(',').enumerate() {
                if idx >= MAX_BRACE_EXPANSIONS {
                    break;
                }
                let expanded = format!("{prefix}{alt}{suffix}");
                if match_segment_with_braces(&expanded, txt, depth + 1) {
                    return true;
                }
            }
            return false;
        }
    }
    wildcard_match(pat.as_bytes(), txt.as_bytes())
}

fn wildcard_match(pat: &[u8], txt: &[u8]) -> bool {
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while t < txt.len() {
        if p < pat.len() && (pat[p] == b'?' || pat[p] == txt[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == b'*' {
            star_p = Some(p);
            p += 1;
            star_t = t;
        } else if let Some(sp) = star_p {
            p = sp + 1;
            star_t += 1;
            t = star_t;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == b'*' {
        p += 1;
    }
    p == pat.len()
}

#[derive(Debug, Clone)]
struct GitignoreRule {
    negated: bool,
    dir_only: bool,
    anchored: bool,
    pattern: String,
}

/// Filtro ligero para `.gitignore` y directorios de caché de build/test.
#[derive(Debug, Clone, Default)]
pub struct GitignoreFilter {
    rules: Vec<GitignoreRule>,
    extra_ignored_dirs: Vec<String>,
}

impl GitignoreFilter {
    pub fn from_gitignore_str(content: &str, extra_ignored_dirs: Vec<String>) -> Self {
        let mut rules = Vec::new();
        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (negated, rest) = if let Some(r) = line.strip_prefix('!') {
                (true, r)
            } else {
                (false, line)
            };
            let dir_only = rest.ends_with('/');
            let trimmed = rest.trim_end_matches('/');
            let anchored = trimmed.contains('/');
            let pattern = trimmed.trim_start_matches('/').to_string();
            if !pattern.is_empty() {
                rules.push(GitignoreRule {
                    negated,
                    dir_only,
                    anchored,
                    pattern,
                });
            }
        }
        Self {
            rules,
            extra_ignored_dirs,
        }
    }

    pub fn is_ignored(&self, rel_path: &Path, is_dir: bool) -> bool {
        let norm = normalize_rel_path(rel_path);
        for seg in norm.split('/') {
            if DEFAULT_IGNORED_DIRS.contains(&seg)
                || self.extra_ignored_dirs.iter().any(|d| d == seg)
            {
                return true;
            }
        }
        let mut ignored = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            let matched = if rule.anchored {
                glob_match(&rule.pattern, &norm)
                    || (is_dir && glob_match(&format!("{}/**", rule.pattern), &norm))
            } else {
                let pat_all = format!("**/{}", rule.pattern);
                glob_match(&rule.pattern, &norm) || glob_match(&pat_all, &norm)
            };
            if matched {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

/// Clasificador determinista de rutas dentro del workspace.
#[derive(Debug, Clone)]
pub struct PathClassifier {
    pub test_patterns: Vec<String>,
    pub fixture_patterns: Vec<String>,
    pub runner_configs: Vec<String>,
    pub filter: GitignoreFilter,
}

impl PathClassifier {
    pub fn classify(&self, rel_path: &Path) -> PathClass {
        if self.filter.is_ignored(rel_path, false) {
            return PathClass::IgnoredCache;
        }
        let norm = normalize_rel_path(rel_path);
        let file_name = norm.rsplit('/').next().unwrap_or(&norm);

        if self
            .runner_configs
            .iter()
            .any(|p| glob_match(p, &norm) || glob_match(p, file_name))
        {
            return PathClass::RunnerConfig;
        }
        if self.fixture_patterns.iter().any(|p| glob_match(p, &norm)) {
            return PathClass::FixtureFile;
        }
        if self.test_patterns.iter().any(|p| glob_match(p, &norm)) {
            return PathClass::TestFile;
        }
        if norm.ends_with(".rs") {
            return PathClass::InlineRustCandidate;
        }
        PathClass::ProductionCode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_common_test_and_config_patterns() {
        assert!(glob_match("**/tests/**", "crates/brisa/tests/cli_smoke.rs"));
        assert!(glob_match("**/*_test.rs", "src/foo_test.rs"));
        assert!(glob_match("**/*.spec.{ts,tsx,js}", "web/app.spec.ts"));
        assert!(!glob_match("**/tests/**", "crates/brisa-core/src/lib.rs"));
    }

    #[test]
    fn gitignore_and_cache_dirs_are_excluded() {
        let filter = GitignoreFilter::from_gitignore_str("*.log\n!keep.log\n", vec![]);
        assert!(filter.is_ignored(Path::new("target/debug/test_bin"), false));
        assert!(filter.is_ignored(Path::new("__pycache__/test_mod.pyc"), false));
        assert!(filter.is_ignored(Path::new("out.log"), false));
        assert!(!filter.is_ignored(Path::new("keep.log"), false));
    }
}
