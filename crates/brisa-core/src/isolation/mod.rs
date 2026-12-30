//! Aislamiento de workspace en 2 niveles, admisión pre-escritura y Merge Gate atómico (`KB-022`, `DP-009`, `ADR-006`).

use crate::platform::{
    atomic_write_private, canonical_repo_hash, ensure_private_dir, open_file_nofollow,
    resolve_within_workspace, validate_relative_path,
};
use crate::tdd::glob::{glob_match, normalize_rel_path};
use crate::undo::{FileDeltaSnapshot, UndoStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const SHARED_SURFACE_PATTERNS: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "bun.lock",
    "**/migrations/**",
    "**/schema*",
    "**/contracts/**",
];

const IGNORED_WORKTREE_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "__pycache__",
    ".pytest_cache",
    ".venv",
    "venv",
    "dist",
    "build",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionRequest {
    pub order_id: String,
    pub target_paths: Vec<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    Admitted,
    Serialized {
        blocked_by: Vec<String>,
        reason: String,
    },
}

/// Compuerta pre-escritura (`ADR-006` adenda `ADR-010`): serializa órdenes con rutas o superficies compartidas solapadas.
#[derive(Debug, Default, Clone)]
pub struct PreWriteAdmissionGate {
    active_writes: BTreeMap<String, Vec<String>>,
}

impl PreWriteAdmissionGate {
    pub fn try_admit(&mut self, req: AdmissionRequest) -> AdmissionDecision {
        if req.read_only || req.target_paths.is_empty() {
            return AdmissionDecision::Admitted;
        }
        let mut norm_req = Vec::with_capacity(req.target_paths.len());
        for p in &req.target_paths {
            let rel = Path::new(p);
            if validate_relative_path(rel).is_err() {
                return AdmissionDecision::Serialized {
                    blocked_by: vec!["path-traversal".into()],
                    reason: format!("ruta inválida o con traversal en admisión: '{p}'"),
                };
            }
            let norm = normalize_rel_path(rel);
            if !norm.is_empty() {
                norm_req.push(norm);
            }
        }

        let mut blockers = Vec::new();
        for (other_id, other_paths) in &self.active_writes {
            if other_id == &req.order_id {
                continue;
            }
            if paths_overlap(&norm_req, other_paths) {
                blockers.push(other_id.clone());
            }
        }

        if !blockers.is_empty() {
            return AdmissionDecision::Serialized {
                reason: format!(
                    "solapamiento de rutas o superficie compartida con: {}",
                    blockers.join(", ")
                ),
                blocked_by: blockers,
            };
        }

        self.active_writes.insert(req.order_id, norm_req);
        AdmissionDecision::Admitted
    }

    pub fn release(&mut self, order_id: &str) {
        self.active_writes.remove(order_id);
    }
}

fn is_shared_surface(norm_path: &str) -> bool {
    SHARED_SURFACE_PATTERNS
        .iter()
        .any(|pat| glob_match(pat, norm_path))
}

fn paths_overlap(a: &[String], b: &[String]) -> bool {
    for pa in a {
        for pb in b {
            if pa == pb || is_ancestor_or_descendant(pa, pb) {
                return true;
            }
            if is_shared_surface(pa) && is_shared_surface(pb) {
                return true;
            }
        }
    }
    false
}

fn is_ancestor_or_descendant(a: &str, b: &str) -> bool {
    let a_trim = a.trim_end_matches('/');
    let b_trim = b.trim_end_matches('/');
    if a_trim.is_empty() || b_trim.is_empty() {
        return false;
    }
    let a_prefix = format!("{a_trim}/");
    let b_prefix = format!("{b_trim}/");
    b_trim.starts_with(&a_prefix) || a_trim.starts_with(&b_prefix)
}

/// Nivel 1 (`DP-009`): gestor de *path-leases* disjuntos para escrituras y lectores concurrentes.
#[derive(Debug, Default, Clone)]
pub struct PathLeaseManager {
    write_leases: BTreeMap<String, Vec<String>>,
    active_readers: BTreeSet<String>,
}

impl PathLeaseManager {
    pub fn acquire_read(&mut self, task_id: impl Into<String>) {
        self.active_readers.insert(task_id.into());
    }

    pub fn acquire_write(
        &mut self,
        task_id: impl Into<String>,
        rel_paths: &[String],
    ) -> Result<(), String> {
        let tid = task_id.into();
        let mut norm_paths = Vec::with_capacity(rel_paths.len());
        for p in rel_paths {
            let rel = Path::new(p);
            validate_relative_path(rel).map_err(|e| e.to_string())?;
            norm_paths.push(normalize_rel_path(rel));
        }
        for (owner, owner_paths) in &self.write_leases {
            if owner != &tid && paths_overlap(&norm_paths, owner_paths) {
                return Err(format!(
                    "conflicto de path-lease con tarea activa '{owner}'"
                ));
            }
        }
        self.write_leases.insert(tid, norm_paths);
        Ok(())
    }

    pub fn release(&mut self, task_id: &str) {
        self.write_leases.remove(task_id);
        self.active_readers.remove(task_id);
    }

    pub fn reader_count(&self) -> usize {
        self.active_readers.len()
    }
}

/// Nivel 2 (`DP-009`): copia aislada fuera de `.git/` en `<brisa_data_dir>/worktrees/<repo-hash>/<task-id>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsolatedWorktree {
    pub task_id: String,
    pub root: PathBuf,
    pub base_hashes: BTreeMap<String, String>,
}

pub fn worktrees_base_dir(brisa_data_dir: &Path, workspace_root: &Path) -> Result<PathBuf, String> {
    let repo_hash = canonical_repo_hash(workspace_root).map_err(|e| e.to_string())?;
    Ok(brisa_data_dir.join("worktrees").join(repo_hash))
}

impl IsolatedWorktree {
    pub fn create(
        brisa_data_dir: &Path,
        workspace_root: &Path,
        task_id: &str,
    ) -> Result<Self, String> {
        let mut comps = Path::new(task_id).components();
        match (comps.next(), comps.next()) {
            (Some(std::path::Component::Normal(_)), None) => {}
            _ => {
                return Err(format!(
                    "task_id inválido para worktree aislado: '{task_id}'"
                ));
            }
        }
        let base = worktrees_base_dir(brisa_data_dir, workspace_root)?;
        ensure_private_dir(&base).map_err(|e| e.to_string())?;
        let wt_root = base.join(task_id);
        if wt_root.exists() {
            fs::remove_dir_all(&wt_root).map_err(|e| e.to_string())?;
        }
        ensure_private_dir(&wt_root).map_err(|e| e.to_string())?;

        let mut base_hashes = BTreeMap::new();
        copy_tree_no_symlinks(workspace_root, workspace_root, &wt_root, &mut base_hashes)?;
        Ok(Self {
            task_id: task_id.to_string(),
            root: wt_root,
            base_hashes,
        })
    }

    pub fn cleanup(self) -> Result<(), String> {
        if self.root.exists() {
            fs::remove_dir_all(&self.root).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

pub fn cleanup_orphaned_worktrees(
    brisa_data_dir: &Path,
    workspace_root: &Path,
    active_task_ids: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
    let base = worktrees_base_dir(brisa_data_dir, workspace_root)?;
    if !base.exists() {
        return Ok(Vec::new());
    }
    let mut removed = Vec::new();
    for entry in fs::read_dir(&base).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !active_task_ids.contains(&name) {
            let p = entry.path();
            if p.is_dir() {
                fs::remove_dir_all(&p).map_err(|e| e.to_string())?;
                removed.push(name);
            }
        }
    }
    Ok(removed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged {
        undo_turn_id: u64,
        changed_files: Vec<String>,
    },
    EscalateInputRequired {
        reason: String,
        conflicts: Vec<String>,
    },
    RejectedSecurity(String),
}

/// Merge Gate atómico (`DP-009`, `ADR-006`): bloquea symlinks, `.git/hooks/**`, escala `.agents/skills/**` y conflictos 3-way.
pub struct MergeGate;

impl MergeGate {
    pub fn integrate_worktree(
        workspace_root: &Path,
        worktree: &IsolatedWorktree,
        undo_store: &UndoStore,
        label: &str,
    ) -> Result<MergeOutcome, String> {
        let mut wt_files = BTreeMap::new();
        if let Err(sec_err) = scan_tree_for_merge(&worktree.root, &worktree.root, &mut wt_files) {
            return Ok(MergeOutcome::RejectedSecurity(sec_err));
        }

        let mut all_paths: BTreeSet<String> = worktree.base_hashes.keys().cloned().collect();
        all_paths.extend(wt_files.keys().cloned());

        let mut changed: Vec<(String, Option<Vec<u8>>)> = Vec::new();
        let mut skill_changes = Vec::new();
        let mut conflicts = Vec::new();

        for rel in all_paths {
            let base_hash = worktree.base_hashes.get(&rel);
            let new_bytes = wt_files.get(&rel);
            let new_hash = new_bytes.map(|b| sha256_hex(b));

            if base_hash == new_hash.as_ref() {
                continue;
            }

            let lower = rel.to_ascii_lowercase();
            if lower.starts_with(".git/") || lower == ".git" {
                return Ok(MergeOutcome::RejectedSecurity(format!(
                    "escritura prohibida sobre metadata Git: '{rel}'"
                )));
            }
            if lower.starts_with(".agents/skills/") {
                skill_changes.push(rel.clone());
            }

            // Verificar si el workspace cambió desde la creación del worktree (conflicto 3-way).
            let ws_resolved = match resolve_within_workspace(workspace_root, Path::new(&rel), true)
            {
                Ok(p) => p,
                Err(e) => {
                    return Ok(MergeOutcome::RejectedSecurity(format!(
                        "ruta inválida en merge '{rel}': {e}"
                    )));
                }
            };
            let current_ws_hash = read_hash_if_present(&ws_resolved)?;
            if current_ws_hash.as_ref() != base_hash {
                conflicts.push(rel.clone());
            }

            changed.push((rel, new_bytes.cloned()));
        }

        if !skill_changes.is_empty() {
            return Ok(MergeOutcome::EscalateInputRequired {
                reason:
                    "cambios en .agents/skills/ requieren re-pinning SHA-256 y aprobación humana"
                        .into(),
                conflicts: skill_changes,
            });
        }
        if !conflicts.is_empty() {
            return Ok(MergeOutcome::EscalateInputRequired {
                reason: "conflicto concurrente detectado durante Merge Gate".into(),
                conflicts,
            });
        }
        if changed.is_empty() {
            return Ok(MergeOutcome::Merged {
                undo_turn_id: 0,
                changed_files: Vec::new(),
            });
        }

        // Pre-capturar todos los snapshots before/after antes de mutar cualquier archivo en el workspace.
        struct StagedMergeEntry {
            rel: String,
            target: PathBuf,
            orig_bytes: Option<Vec<u8>>,
            new_opt: Option<Vec<u8>>,
            delta: FileDeltaSnapshot,
        }
        let mut staged: Vec<StagedMergeEntry> = Vec::with_capacity(changed.len());
        for (rel, new_opt) in changed {
            let rel_path = Path::new(&rel);
            let (before, _) = undo_store.read_workspace_snapshot(workspace_root, rel_path)?;
            let target = resolve_within_workspace(workspace_root, rel_path, true)
                .map_err(|e| e.to_string())?;
            let orig_bytes = if target.exists() {
                let mut f = open_file_nofollow(&target).map_err(|e| e.to_string())?;
                let mut b = Vec::new();
                f.read_to_end(&mut b).map_err(|e| e.to_string())?;
                Some(b)
            } else {
                None
            };
            let (after, _) = undo_store.snapshot_bytes(new_opt.as_deref())?;
            let delta = FileDeltaSnapshot {
                rel_path: rel.clone(),
                before,
                after,
            };
            staged.push(StagedMergeEntry {
                rel,
                target,
                orig_bytes,
                new_opt,
                delta,
            });
        }

        let mut applied_backups: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::with_capacity(staged.len());
        let mut deltas = Vec::with_capacity(staged.len());
        let mut applied_paths = Vec::with_capacity(staged.len());

        for entry in staged {
            let StagedMergeEntry {
                rel,
                target,
                orig_bytes,
                new_opt,
                delta,
            } = entry;
            let step_res: Result<(), String> = (|| {
                match new_opt {
                    Some(bytes) => {
                        if let Some(parent) = target.parent() {
                            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                        atomic_write_private(&target, &bytes).map_err(|e| e.to_string())?;
                    }
                    None => {
                        if target.exists() {
                            fs::remove_file(&target).map_err(|e| e.to_string())?;
                        }
                    }
                }
                Ok(())
            })();

            if let Err(err) = step_res {
                for (rb_path, rb_bytes) in applied_backups.into_iter().rev() {
                    match rb_bytes {
                        Some(b) => {
                            let _ = atomic_write_private(&rb_path, &b);
                        }
                        None => {
                            let _ = fs::remove_file(&rb_path);
                        }
                    }
                }
                return Err(format!("fallo en Merge Gate (rollback aplicado): {err}"));
            }

            applied_backups.push((target, orig_bytes));
            deltas.push(delta);
            applied_paths.push(rel);
        }

        let (turn_id, _) = undo_store.record_turn(label, deltas)?;
        Ok(MergeOutcome::Merged {
            undo_turn_id: turn_id,
            changed_files: applied_paths,
        })
    }
}

fn copy_tree_no_symlinks(
    ws_root: &Path,
    cur_dir: &Path,
    wt_root: &Path,
    hashes: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    for entry in fs::read_dir(cur_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if IGNORED_WORKTREE_DIRS.contains(&name.as_str()) {
            continue;
        }
        let src = entry.path();
        let meta = fs::symlink_metadata(&src).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = src.strip_prefix(ws_root).map_err(|e| e.to_string())?;
        let norm_rel = normalize_rel_path(rel);
        let dst = wt_root.join(rel);
        if meta.is_dir() {
            ensure_private_dir(&dst).map_err(|e| e.to_string())?;
            copy_tree_no_symlinks(ws_root, &src, wt_root, hashes)?;
        } else if meta.is_file() {
            let mut f = open_file_nofollow(&src).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if let Some(parent) = dst.parent() {
                ensure_private_dir(parent).map_err(|e| e.to_string())?;
            }
            atomic_write_private(&dst, &bytes).map_err(|e| e.to_string())?;
            hashes.insert(norm_rel, sha256_hex(&bytes));
        }
    }
    Ok(())
}

fn scan_tree_for_merge(
    wt_root: &Path,
    cur_dir: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    for entry in fs::read_dir(cur_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src = entry.path();
        let meta = fs::symlink_metadata(&src).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "symlink detectado en worktree aislado: {}",
                src.display()
            ));
        }
        let rel = src.strip_prefix(wt_root).map_err(|e| e.to_string())?;
        let norm = normalize_rel_path(rel);
        let norm_lower = norm.to_ascii_lowercase();
        if meta.is_dir() {
            if norm_lower == ".git" || norm_lower.starts_with(".git/") {
                return Err(format!("directorio .git prohibido en worktree: {norm}"));
            }
            scan_tree_for_merge(wt_root, &src, files)?;
        } else if meta.is_file() {
            let mut f = open_file_nofollow(&src).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            files.insert(norm, bytes);
        }
    }
    Ok(())
}

fn read_hash_if_present(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err("symlink detectado en workspace destino".into());
            }
            let mut f = open_file_nofollow(path).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            Ok(Some(sha256_hex(&bytes)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
