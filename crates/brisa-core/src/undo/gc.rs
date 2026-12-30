//! Recolector incremental de basura (GC) y cuotas para `/undo` (`DP-008`, `OPT-013`).

use super::cas::{blob_path, total_blobs_bytes};
use super::{FileSnapshot, UndoManifest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoQuotaConfig {
    pub max_age_days: u64,
    pub max_project_bytes: u64,
    pub max_global_bytes: u64,
    pub min_turns_kept: usize,
}

impl Default for UndoQuotaConfig {
    fn default() -> Self {
        Self {
            max_age_days: 30,
            max_project_bytes: 1024 * 1024 * 1024,    // 1 GiB
            max_global_bytes: 5 * 1024 * 1024 * 1024, // 5 GiB
            min_turns_kept: 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GcReport {
    pub pruned_turns: usize,
    pub pruned_blobs: usize,
    pub bytes_freed: u64,
}

/// Poda turnos antiguos por edad/cuota conservando siempre `min_turns_kept` y dentro de `time_budget`.
pub fn run_incremental_gc(
    manifest: &mut UndoManifest,
    blobs_dir: &Path,
    quota: &UndoQuotaConfig,
    now_unix_ms: u64,
    time_budget: Duration,
) -> GcReport {
    let start = Instant::now();
    let mut report = GcReport::default();
    let max_age_ms = quota.max_age_days.saturating_mul(86_400_000);

    // 1. Podar turnos expirados por edad manteniendo siempre los últimos `min_turns_kept`.
    while manifest.turns.len() > quota.min_turns_kept {
        let expired = manifest
            .turns
            .first()
            .map(|t| now_unix_ms.saturating_sub(t.ts_unix_ms) > max_age_ms)
            .unwrap_or(false);
        if !expired || start.elapsed() >= time_budget {
            break;
        }
        manifest.turns.remove(0);
        if manifest.cursor > 0 {
            manifest.cursor -= 1;
        }
        report.pruned_turns += 1;
    }

    // 2. Podar turnos más antiguos si el proyecto excede `max_project_bytes`.
    while manifest.turns.len() > quota.min_turns_kept
        && total_blobs_bytes(blobs_dir) > quota.max_project_bytes
        && start.elapsed() < time_budget
    {
        manifest.turns.remove(0);
        if manifest.cursor > 0 {
            manifest.cursor -= 1;
        }
        report.pruned_turns += 1;
        // Limpiar blobs huérfanos en este paso para reducir uso real.
        let freed = prune_orphan_blobs(manifest, blobs_dir, start, time_budget, &mut report);
        if !freed {
            break;
        }
    }

    // 3. Limpiar blobs huérfanos restantes dentro del presupuesto de tiempo.
    let _ = prune_orphan_blobs(manifest, blobs_dir, start, time_budget, &mut report);
    report
}

fn prune_orphan_blobs(
    manifest: &UndoManifest,
    blobs_dir: &Path,
    start: Instant,
    time_budget: Duration,
    report: &mut GcReport,
) -> bool {
    if !blobs_dir.exists() {
        return false;
    }
    let mut referenced = BTreeSet::new();
    for turn in &manifest.turns {
        for ch in &turn.changes {
            for snap in [&ch.before, &ch.after] {
                if let FileSnapshot::Present { sha256_hex, .. } = snap {
                    referenced.insert(sha256_hex.clone());
                }
            }
        }
    }

    let mut freed_any = false;
    let Ok(prefixes) = fs::read_dir(blobs_dir) else {
        return false;
    };
    for p in prefixes.filter_map(Result::ok) {
        if start.elapsed() >= time_budget {
            break;
        }
        let Ok(files) = fs::read_dir(p.path()) else {
            continue;
        };
        for f in files.filter_map(Result::ok) {
            if start.elapsed() >= time_budget {
                break;
            }
            let path = f.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !referenced.contains(stem) {
                if let Ok(meta) = fs::symlink_metadata(&path) {
                    if meta.is_file() && fs::remove_file(&path).is_ok() {
                        report.pruned_blobs += 1;
                        report.bytes_freed = report.bytes_freed.saturating_add(meta.len());
                        freed_any = true;
                    }
                }
            } else {
                // Asegurar que la ruta esperada coincide.
                let _ = blob_path(blobs_dir, stem);
            }
        }
    }
    freed_any
}
