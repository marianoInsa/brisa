//! Sandboxing ligero multiplataforma y trampolín safe Landlock en Linux.

use super::TddError;
use std::fs;
use std::path::{Path, PathBuf};

/// Aplica o retira atributo de solo lectura sobre archivos concretos (Linux y Windows Tier 1).
pub fn set_files_readonly(
    workspace_root: &Path,
    rel_paths: &[PathBuf],
    readonly: bool,
) -> Result<(), TddError> {
    for rel in rel_paths {
        let abs = workspace_root.join(rel);
        if let Ok(meta) = fs::symlink_metadata(&abs) {
            if meta.is_file() && !meta.file_type().is_symlink() {
                let mut perms = meta.permissions();
                perms.set_readonly(readonly);
                fs::set_permissions(&abs, perms)?;
            }
        }
    }
    Ok(())
}

fn resolve_for_overlap(p: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(p) {
        return canon;
    }
    let mut missing = Vec::new();
    let mut cur = p.to_path_buf();
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            missing.push(name.to_os_string());
        } else {
            break;
        }
        if !cur.pop() {
            break;
        }
    }
    let mut base = fs::canonicalize(&cur).unwrap_or(cur);
    for seg in missing.into_iter().rev() {
        base.push(seg);
    }
    base
}

/// Verifica el invariante aditivo de Landlock (`SPIKE-08`):
/// ningún directorio `rw` puede ser igual o ancestro de un directorio `ro`.
pub fn can_apply_landlock(ro_dirs: &[PathBuf], rw_dirs: &[PathBuf]) -> bool {
    if ro_dirs.is_empty() {
        return false;
    }
    let ro_norm: Vec<PathBuf> = ro_dirs.iter().map(|p| resolve_for_overlap(p)).collect();
    let rw_norm: Vec<PathBuf> = rw_dirs.iter().map(|p| resolve_for_overlap(p)).collect();

    for ro in &ro_norm {
        for rw in &rw_norm {
            if ro == rw || ro.starts_with(rw) {
                return false;
            }
        }
    }
    true
}

/// Ejecuta un subproceso con Landlock LSM (`#![forbid(unsafe_code)]`, 100% safe Rust).
#[cfg(target_os = "linux")]
pub fn exec_with_landlock(
    ro_dirs: &[PathBuf],
    rw_dirs: &[PathBuf],
    cmd: &[String],
) -> Result<(), TddError> {
    use landlock::{
        Access, AccessFs, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr, ABI,
    };
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    if cmd.is_empty() {
        return Err(TddError::Sandbox(
            "comando vacío para trampolín Landlock".into(),
        ));
    }
    if !can_apply_landlock(ro_dirs, rw_dirs) {
        return Err(TddError::Sandbox(
            "conflicto aditivo Landlock: un directorio rw es ancestro de ro".into(),
        ));
    }

    let abi = ABI::V3;
    let ro_access = AccessFs::from_read(abi);
    let rw_access = AccessFs::from_all(abi);

    let mut ruleset = Ruleset::default()
        .handle_access(rw_access)
        .map_err(|e| TddError::Sandbox(format!("landlock handle_access: {e}")))?
        .create()
        .map_err(|e| TddError::Sandbox(format!("landlock create: {e}")))?;

    for sys_ro in ["/usr", "/lib", "/lib64", "/bin", "/etc", "/proc", "/dev"] {
        if Path::new(sys_ro).exists() {
            if let Ok(fd) = PathFd::new(sys_ro) {
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, ro_access))
                    .map_err(|e| TddError::Sandbox(format!("landlock sys rule: {e}")))?;
            }
        }
    }

    for ro in ro_dirs {
        let fd = PathFd::new(ro)
            .map_err(|e| TddError::Sandbox(format!("landlock ro path ({}): {e}", ro.display())))?;
        ruleset = ruleset
            .add_rule(PathBeneath::new(fd, ro_access))
            .map_err(|e| TddError::Sandbox(format!("landlock ro rule: {e}")))?;
    }

    for rw in rw_dirs {
        let fd = PathFd::new(rw)
            .map_err(|e| TddError::Sandbox(format!("landlock rw path ({}): {e}", rw.display())))?;
        ruleset = ruleset
            .add_rule(PathBeneath::new(fd, rw_access))
            .map_err(|e| TddError::Sandbox(format!("landlock rw rule: {e}")))?;
    }

    let _status = ruleset
        .restrict_self()
        .map_err(|e| TddError::Sandbox(format!("landlock restrict_self: {e}")))?;

    let err = Command::new(&cmd[0]).args(&cmd[1..]).exec();
    Err(TddError::Sandbox(format!("exec falló: {err}")))
}

#[cfg(not(target_os = "linux"))]
pub fn exec_with_landlock(
    _ro_dirs: &[PathBuf],
    _rw_dirs: &[PathBuf],
    _cmd: &[String],
) -> Result<(), TddError> {
    Err(TddError::Sandbox(
        "Landlock solo está disponible en Linux".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_rw_ancestor_of_ro() {
        assert!(!can_apply_landlock(
            &[PathBuf::from("/tmp/repo/tests")],
            &[PathBuf::from("/tmp/repo")]
        ));
        assert!(can_apply_landlock(
            &[PathBuf::from("/tmp/repo/tests")],
            &[PathBuf::from("/tmp/repo/src")]
        ));
    }
}
