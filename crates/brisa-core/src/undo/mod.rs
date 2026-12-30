//! Snapshots locales CAS para `/undo`, `/redo` y `/restore` sin modificar `.git` (`KB-019`, `OPT-013`, `CA-011`).

pub mod cas;
pub mod gc;

pub use cas::MAX_SNAPSHOT_FILE_BYTES;
pub use gc::{run_incremental_gc, GcReport, UndoQuotaConfig};

use crate::platform::{
    atomic_write_private, canonical_repo_hash, ensure_private_dir, open_file_nofollow,
    resolve_within_workspace, FileLockGuard,
};
use crate::security::is_sensitive_path;
use crate::session::now_unix_ms;
use crate::tdd::glob::normalize_rel_path;
use cas::{load_verified_blob, store_blob};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FileSnapshot {
    Missing,
    Present { sha256_hex: String, size_bytes: u64 },
    ExcludedTooLarge { size_bytes: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDeltaSnapshot {
    pub rel_path: String,
    pub before: FileSnapshot,
    pub after: FileSnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoTurn {
    pub turn_id: u64,
    pub ts_unix_ms: u64,
    pub label: String,
    pub changes: Vec<FileDeltaSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UndoManifest {
    pub schema_version: u32,
    pub next_turn_id: u64,
    /// Cantidad de turnos actualmente aplicados (`0..=turns.len()`).
    pub cursor: usize,
    pub turns: Vec<UndoTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoActionReport {
    pub turn_id: u64,
    pub restored_files: Vec<String>,
    pub warnings: Vec<String>,
}

/// Almacén local CAS `/undo`/`/redo`/`/restore` en `<brisa_data_dir>/projects/<repo-hash>/undo/`.
#[derive(Debug, Clone)]
pub struct UndoStore {
    pub undo_dir: PathBuf,
    pub blobs_dir: PathBuf,
    pub quota: UndoQuotaConfig,
}

impl UndoStore {
    pub fn for_workspace(
        brisa_data_dir: &Path,
        workspace_root: &Path,
        quota: UndoQuotaConfig,
    ) -> Result<Self, String> {
        let repo_hash = canonical_repo_hash(workspace_root).map_err(|e| e.to_string())?;
        let undo_dir = brisa_data_dir.join("projects").join(repo_hash).join("undo");
        let blobs_dir = undo_dir.join("blobs");
        ensure_private_dir(&undo_dir).map_err(|e| e.to_string())?;
        ensure_private_dir(&blobs_dir).map_err(|e| e.to_string())?;
        Ok(Self {
            undo_dir,
            blobs_dir,
            quota,
        })
    }

    fn manifest_path(&self) -> PathBuf {
        self.undo_dir.join("manifest.json")
    }

    fn lock_path(&self) -> PathBuf {
        self.undo_dir.join("manifest.lock")
    }

    fn load_manifest(&self) -> Result<UndoManifest, String> {
        let path = self.manifest_path();
        if !path.exists() {
            return Ok(UndoManifest {
                schema_version: 1,
                next_turn_id: 1,
                cursor: 0,
                turns: Vec::new(),
            });
        }
        let bytes = fs::read(&path).map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }

    fn save_manifest(&self, manifest: &UndoManifest) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?;
        atomic_write_private(&self.manifest_path(), &bytes).map_err(|e| e.to_string())
    }

    /// Captura un snapshot de archivo previo o posterior en CAS (excluyendo `> 25 MiB`).
    pub fn snapshot_bytes(
        &self,
        opt_bytes: Option<&[u8]>,
    ) -> Result<(FileSnapshot, Option<String>), String> {
        let Some(bytes) = opt_bytes else {
            return Ok((FileSnapshot::Missing, None));
        };
        let len = bytes.len() as u64;
        if len > MAX_SNAPSHOT_FILE_BYTES {
            return Ok((
                FileSnapshot::ExcludedTooLarge { size_bytes: len },
                Some(format!(
                    "archivo de {len} bytes excluido de /undo (límite 25 MiB)"
                )),
            ));
        }
        let (sha256_hex, size_bytes) = store_blob(&self.blobs_dir, bytes)?;
        Ok((
            FileSnapshot::Present {
                sha256_hex,
                size_bytes,
            },
            None,
        ))
    }

    /// Lee un archivo del workspace de forma segura para capturar su estado `before` o `after`.
    pub fn read_workspace_snapshot(
        &self,
        workspace_root: &Path,
        rel_path: &Path,
    ) -> Result<(FileSnapshot, Option<String>), String> {
        ensure_safe_undo_rel_path(rel_path)?;
        let resolved =
            resolve_within_workspace(workspace_root, rel_path, true).map_err(|e| e.to_string())?;
        if !resolved.exists() {
            return Ok((FileSnapshot::Missing, None));
        }
        let meta = fs::symlink_metadata(&resolved).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err("symlink rechazado al capturar snapshot /undo".into());
        }
        if meta.len() > MAX_SNAPSHOT_FILE_BYTES {
            return Ok((
                FileSnapshot::ExcludedTooLarge {
                    size_bytes: meta.len(),
                },
                Some(format!(
                    "'{}' ({} bytes) excede 25 MiB y fue excluido de /undo",
                    rel_path.display(),
                    meta.len()
                )),
            ));
        }
        let mut f = open_file_nofollow(&resolved).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        self.snapshot_bytes(Some(&buf))
    }

    /// Registra un turno completado (descartando rama redo si el cursor estaba atrás) y corre GC.
    pub fn record_turn(
        &self,
        label: impl Into<String>,
        changes: Vec<FileDeltaSnapshot>,
    ) -> Result<(u64, GcReport), String> {
        let _lock = FileLockGuard::acquire(&self.lock_path(), Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let mut manifest = self.load_manifest()?;
        if manifest.cursor < manifest.turns.len() {
            manifest.turns.truncate(manifest.cursor);
        }
        let turn_id = manifest.next_turn_id;
        manifest.next_turn_id += 1;
        let now = now_unix_ms();
        manifest.turns.push(UndoTurn {
            turn_id,
            ts_unix_ms: now,
            label: label.into(),
            changes,
        });
        manifest.cursor = manifest.turns.len();
        let gc = run_incremental_gc(
            &mut manifest,
            &self.blobs_dir,
            &self.quota,
            now,
            Duration::from_millis(10),
        );
        self.save_manifest(&manifest)?;
        Ok((turn_id, gc))
    }

    /// Revierte el último turno aplicado (`/undo`).
    pub fn undo(&self, workspace_root: &Path) -> Result<UndoActionReport, String> {
        let _lock = FileLockGuard::acquire(&self.lock_path(), Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let mut manifest = self.load_manifest()?;
        if manifest.cursor == 0 {
            return Err("no hay turnos para deshacer (/undo)".into());
        }
        let turn = manifest.turns[manifest.cursor - 1].clone();
        let mut restored_files = Vec::new();
        let mut warnings = Vec::new();

        for ch in turn.changes.iter().rev() {
            self.apply_snapshot(
                workspace_root,
                &ch.rel_path,
                &ch.before,
                &mut restored_files,
                &mut warnings,
            )?;
        }

        manifest.cursor -= 1;
        self.save_manifest(&manifest)?;
        Ok(UndoActionReport {
            turn_id: turn.turn_id,
            restored_files,
            warnings,
        })
    }

    /// Reaplica el siguiente turno revertido (`/redo`).
    pub fn redo(&self, workspace_root: &Path) -> Result<UndoActionReport, String> {
        let _lock = FileLockGuard::acquire(&self.lock_path(), Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let mut manifest = self.load_manifest()?;
        if manifest.cursor >= manifest.turns.len() {
            return Err("no hay turnos para rehacer (/redo)".into());
        }
        let turn = manifest.turns[manifest.cursor].clone();
        let mut restored_files = Vec::new();
        let mut warnings = Vec::new();

        for ch in &turn.changes {
            self.apply_snapshot(
                workspace_root,
                &ch.rel_path,
                &ch.after,
                &mut restored_files,
                &mut warnings,
            )?;
        }

        manifest.cursor += 1;
        self.save_manifest(&manifest)?;
        Ok(UndoActionReport {
            turn_id: turn.turn_id,
            restored_files,
            warnings,
        })
    }

    /// Restaura el workspace exactamente al estado posterior a `target_turn_id` (`/restore <id>`).
    pub fn restore(
        &self,
        workspace_root: &Path,
        target_turn_id: u64,
    ) -> Result<Vec<UndoActionReport>, String> {
        let _lock = FileLockGuard::acquire(&self.lock_path(), Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let mut manifest = self.load_manifest()?;
        let Some(pos) = manifest
            .turns
            .iter()
            .position(|t| t.turn_id == target_turn_id)
        else {
            return Err(format!("turno {target_turn_id} no encontrado en /undo"));
        };
        let target_cursor = pos + 1;
        let mut reports = Vec::new();

        while manifest.cursor > target_cursor {
            let turn = manifest.turns[manifest.cursor - 1].clone();
            let mut restored_files = Vec::new();
            let mut warnings = Vec::new();
            for ch in turn.changes.iter().rev() {
                self.apply_snapshot(
                    workspace_root,
                    &ch.rel_path,
                    &ch.before,
                    &mut restored_files,
                    &mut warnings,
                )?;
            }
            manifest.cursor -= 1;
            reports.push(UndoActionReport {
                turn_id: turn.turn_id,
                restored_files,
                warnings,
            });
        }
        while manifest.cursor < target_cursor {
            let turn = manifest.turns[manifest.cursor].clone();
            let mut restored_files = Vec::new();
            let mut warnings = Vec::new();
            for ch in &turn.changes {
                self.apply_snapshot(
                    workspace_root,
                    &ch.rel_path,
                    &ch.after,
                    &mut restored_files,
                    &mut warnings,
                )?;
            }
            manifest.cursor += 1;
            reports.push(UndoActionReport {
                turn_id: turn.turn_id,
                restored_files,
                warnings,
            });
        }

        self.save_manifest(&manifest)?;
        Ok(reports)
    }

    pub fn list_turns(&self) -> Result<(usize, Vec<UndoTurn>), String> {
        let manifest = self.load_manifest()?;
        Ok((manifest.cursor, manifest.turns))
    }

    fn apply_snapshot(
        &self,
        workspace_root: &Path,
        rel_path: &str,
        snap: &FileSnapshot,
        restored_files: &mut Vec<String>,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        ensure_safe_undo_rel_path(Path::new(rel_path))?;
        let resolved = resolve_within_workspace(workspace_root, Path::new(rel_path), true)
            .map_err(|e| e.to_string())?;
        match snap {
            FileSnapshot::Missing => {
                if resolved.exists() {
                    let meta = fs::symlink_metadata(&resolved).map_err(|e| e.to_string())?;
                    if meta.file_type().is_symlink() {
                        return Err("symlink rechazado durante /undo".into());
                    }
                    fs::remove_file(&resolved).map_err(|e| e.to_string())?;
                }
                restored_files.push(rel_path.to_string());
            }
            FileSnapshot::Present { sha256_hex, .. } => {
                let bytes = load_verified_blob(&self.blobs_dir, sha256_hex)?;
                atomic_write_private(&resolved, &bytes).map_err(|e| e.to_string())?;
                restored_files.push(rel_path.to_string());
            }
            FileSnapshot::ExcludedTooLarge { size_bytes } => {
                warnings.push(format!(
                    "'{rel_path}' ({size_bytes} bytes) fue excluido (> 25 MiB) y no se revierte"
                ));
            }
        }
        Ok(())
    }
}

fn ensure_safe_undo_rel_path(rel_path: &Path) -> Result<(), String> {
    let norm = normalize_rel_path(rel_path).to_ascii_lowercase();
    if norm == ".git" || norm.split('/').any(|seg| seg == ".git") {
        return Err("rechazada operación /undo dentro de .git".into());
    }
    if is_sensitive_path(rel_path, None) {
        return Err(format!(
            "rechazada operación /undo sobre ruta sensible: {}",
            rel_path.display()
        ));
    }
    Ok(())
}
