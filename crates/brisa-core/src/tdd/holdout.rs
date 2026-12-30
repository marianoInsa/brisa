//! TDD Asimétrico Two-Room: tests Holdout privados en `<brisa_data_dir>` ejecutados por `verifier` (`KB-045`, `ADR-011`, `DP-024`).

use crate::isolation::IsolatedWorktree;
use crate::platform::{
    atomic_write_private, canonical_repo_hash, ensure_private_dir, open_file_nofollow,
    resolve_within_workspace, validate_relative_path, verify_private_permissions,
};
use crate::security::{is_sensitive_path, WriteGatePolicy};
use crate::tdd::glob::normalize_rel_path;
use crate::tdd::runner::TestRunVerdict;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldoutTestFile {
    pub rel_target_path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldoutVerdict {
    pub order_id: String,
    pub head_sha: String,
    pub passed: bool,
    pub executed_count: usize,
    pub failed_count: usize,
    pub summary: String,
}

/// Almacén privado Two-Room en `<brisa_data_dir>/projects/<repo-hash>/tdd/<order-id>/holdout/` (`0700`/`0600`).
#[derive(Debug, Clone)]
pub struct HoldoutStore {
    pub order_id: String,
    pub holdout_dir: PathBuf,
}

impl HoldoutStore {
    pub fn for_order(
        brisa_data_dir: &Path,
        workspace_root: &Path,
        order_id: &str,
    ) -> Result<Self, String> {
        validate_single_normal_segment(order_id)?;
        let repo_hash = canonical_repo_hash(workspace_root).map_err(|e| e.to_string())?;
        let holdout_dir = brisa_data_dir
            .join("projects")
            .join(repo_hash)
            .join("tdd")
            .join(order_id)
            .join("holdout");
        ensure_private_dir(&holdout_dir).map_err(|e| e.to_string())?;
        Ok(Self {
            order_id: order_id.to_string(),
            holdout_dir,
        })
    }

    pub fn save_tests(&self, tests: &[HoldoutTestFile]) -> Result<(), String> {
        if tests.is_empty() || tests.len() > 4 {
            return Err("Holdout requiere entre 1 y 4 archivos de test".into());
        }
        ensure_private_dir(&self.holdout_dir).map_err(|e| e.to_string())?;
        for t in tests {
            validate_holdout_target_rel_path(&t.rel_target_path)?;
        }
        let manifest_bytes = serde_json::to_vec_pretty(tests).map_err(|e| e.to_string())?;
        atomic_write_private(&self.holdout_dir.join("manifest.json"), &manifest_bytes)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn load_tests(&self) -> Result<Vec<HoldoutTestFile>, String> {
        let manifest_path = self.holdout_dir.join("manifest.json");
        verify_private_permissions(&self.holdout_dir).map_err(|e| e.to_string())?;
        verify_private_permissions(&manifest_path).map_err(|e| e.to_string())?;
        let mut f = open_file_nofollow(&manifest_path).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        let tests: Vec<HoldoutTestFile> =
            serde_json::from_slice(&buf).map_err(|e| e.to_string())?;
        for t in &tests {
            validate_holdout_target_rel_path(&t.rel_target_path)?;
        }
        Ok(tests)
    }
}

/// Gate de aislamiento Two-Room inyectado en el `SecurityEngine` del `implementer` (`ADR-011`).
#[derive(Debug, Clone)]
pub struct HoldoutIsolationGate {
    brisa_data_dir: PathBuf,
}

impl HoldoutIsolationGate {
    pub fn new(brisa_data_dir: PathBuf) -> Self {
        Self { brisa_data_dir }
    }

    pub fn is_holdout_path(&self, candidate: &Path) -> bool {
        let collapsed = collapse_path_lexical(candidate);
        let norm_cand = collapsed.to_ascii_lowercase();
        let norm_data = collapse_path_lexical(&self.brisa_data_dir).to_ascii_lowercase();
        if !norm_data.is_empty() && norm_cand.starts_with(&norm_data) && norm_cand.contains("/tdd/")
        {
            return true;
        }
        norm_cand == "holdout"
            || norm_cand.starts_with("holdout/")
            || norm_cand.contains("/holdout/")
            || norm_cand.ends_with("/holdout")
            || norm_cand.contains("..")
    }
}

impl WriteGatePolicy for HoldoutIsolationGate {
    fn evaluate_write(
        &self,
        _workspace_root: &Path,
        rel_path: &Path,
        _old_content: Option<&str>,
        _new_content: &str,
    ) -> Result<(), String> {
        if self.is_holdout_path(rel_path) {
            return Err("acceso denegado por aislamiento de entorno".into());
        }
        Ok(())
    }

    fn evaluate_shell(&self, command: &str) -> Result<(), String> {
        let dequoted: String = command
            .chars()
            .filter(|&c| c != '\'' && c != '"' && c != '`')
            .collect();
        let lower = dequoted.replace('\\', "/").to_ascii_lowercase();
        let data_str = collapse_path_lexical(&self.brisa_data_dir).to_ascii_lowercase();
        if lower.contains("holdout")
            || lower.contains("xdg_data_home")
            || lower.contains("localappdata")
            || lower.contains(".local/share/brisa")
            || lower.contains("/tdd/")
            || (!data_str.is_empty() && lower.contains(&data_str))
        {
            return Err("acceso denegado por aislamiento de entorno".into());
        }
        Ok(())
    }
}

fn collapse_path_lexical(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('\\', "/");
    let abs = raw.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if !stack.is_empty() && stack.last() != Some(&"..") {
                    stack.pop();
                } else if !abs {
                    stack.push("..");
                }
            }
            s => stack.push(s),
        }
    }
    if abs {
        format!("/{}", stack.join("/"))
    } else {
        stack.join("/")
    }
}

struct EphemeralWorktreeGuard(Option<IsolatedWorktree>);

impl Drop for EphemeralWorktreeGuard {
    fn drop(&mut self) {
        if let Some(wt) = self.0.take() {
            let _ = wt.cleanup();
        }
    }
}

/// Ejecuta los tests Holdout privados en una copia efímera aislada y devuelve dictamen compacto sin filtrar código holdout.
pub fn run_holdout_verification<F>(
    brisa_data_dir: &Path,
    workspace_root: &Path,
    order_id: &str,
    head_sha: &str,
    runner: F,
) -> Result<HoldoutVerdict, String>
where
    F: FnOnce(&Path) -> Result<TestRunVerdict, String>,
{
    validate_single_normal_segment(order_id)?;
    let store = HoldoutStore::for_order(brisa_data_dir, workspace_root, order_id)?;
    let tests = store.load_tests()?;

    let wt = IsolatedWorktree::create(
        brisa_data_dir,
        workspace_root,
        &format!("holdout-verify-{order_id}"),
    )?;
    let guard = EphemeralWorktreeGuard(Some(wt));
    let wt_root = &guard.0.as_ref().expect("worktree activo").root;

    for t in &tests {
        let target = resolve_within_workspace(wt_root, Path::new(&t.rel_target_path), true)
            .map_err(|e| e.to_string())?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        atomic_write_private(&target, t.content.as_bytes()).map_err(|e| e.to_string())?;
    }

    let verdict = runner(wt_root)?;
    let out = match verdict {
        TestRunVerdict::TestsPassed { passed, .. } if passed > 0 => HoldoutVerdict {
            order_id: order_id.to_string(),
            head_sha: head_sha.to_string(),
            passed: true,
            executed_count: passed,
            failed_count: 0,
            summary: format!("Holdout verificado: {passed} test(s) en verde"),
        },
        TestRunVerdict::TestsFailed { passed, failed, .. } => HoldoutVerdict {
            order_id: order_id.to_string(),
            head_sha: head_sha.to_string(),
            passed: false,
            executed_count: passed.saturating_add(failed),
            failed_count: failed,
            summary: format!("Holdout fallido: {failed} falla(s) detectadas"),
        },
        TestRunVerdict::ZeroTestsExecuted { .. } => HoldoutVerdict {
            order_id: order_id.to_string(),
            head_sha: head_sha.to_string(),
            passed: false,
            executed_count: 0,
            failed_count: 1,
            summary: "Holdout rechazado: 0 tests ejecutados".into(),
        },
        TestRunVerdict::CompileOrSetupError { .. } => HoldoutVerdict {
            order_id: order_id.to_string(),
            head_sha: head_sha.to_string(),
            passed: false,
            executed_count: 0,
            failed_count: 1,
            summary: "Holdout fallido por error de compilación/setup".into(),
        },
        TestRunVerdict::TestsPassed { .. } => HoldoutVerdict {
            order_id: order_id.to_string(),
            head_sha: head_sha.to_string(),
            passed: false,
            executed_count: 0,
            failed_count: 1,
            summary: "Holdout rechazado: 0 tests ejecutados".into(),
        },
    };
    Ok(out)
}

fn validate_single_normal_segment(id: &str) -> Result<(), String> {
    let mut comps = Path::new(id).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(format!("identificador de orden inválido: '{id}'")),
    }
}

fn validate_holdout_target_rel_path(rel_path: &str) -> Result<(), String> {
    let p = Path::new(rel_path);
    validate_relative_path(p).map_err(|e| e.to_string())?;
    let norm = normalize_rel_path(p).to_ascii_lowercase();
    if norm == ".git" || norm.starts_with(".git/") || is_sensitive_path(Path::new(&norm), None) {
        return Err(format!("ruta destino holdout prohibida: '{rel_path}'"));
    }
    Ok(())
}
