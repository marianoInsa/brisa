//! Verificación fail-closed de permisos privados en estado local (`DP-013`, `RNF-006`).

use crate::error::LearnError;
use brisa_core::platform::{ensure_private_dir, verify_private_permissions};
use std::path::{Path, PathBuf};

pub(crate) fn verify_private_dir_if_exists(path: &Path) -> Result<(), LearnError> {
    if path.exists() {
        verify_private_permissions(path)?;
    }
    Ok(())
}

/// Verifica el archivo (si existe), su directorio padre y la raíz de datos inferida.
pub(crate) fn verify_private_state_path(path: &Path) -> Result<(), LearnError> {
    if path.exists() {
        verify_private_permissions(path)?;
    }
    if let Some(parent) = path.parent() {
        if parent.exists() {
            verify_private_permissions(parent)?;
        }
    }
    if let Some(root) = infer_data_root(path) {
        if root.exists() {
            verify_private_permissions(&root)?;
            if let Some(parent) = path.parent() {
                if let Ok(rel) = parent.strip_prefix(&root) {
                    let mut cur = root;
                    for component in rel.components() {
                        cur.push(component.as_os_str());
                        if !cur.exists() {
                            break;
                        }
                        verify_private_permissions(&cur)?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn ensure_private_state_parents(path: &Path) -> Result<(), LearnError> {
    verify_private_state_path(path)?;
    if let Some(root) = infer_data_root(path) {
        if !root.exists() {
            ensure_private_dir(&root)?;
            verify_private_permissions(&root)?;
        }
        if let Some(parent) = path.parent() {
            if let Ok(rel) = parent.strip_prefix(&root) {
                let mut cur = root;
                for component in rel.components() {
                    cur.push(component.as_os_str());
                    if !cur.exists() {
                        ensure_private_dir(&cur)?;
                    }
                    verify_private_permissions(&cur)?;
                }
            }
        }
    } else if let Some(parent) = path.parent() {
        if !parent.exists() {
            ensure_private_dir(parent)?;
        }
        verify_private_permissions(parent)?;
    }
    Ok(())
}

pub(crate) fn verify_after_write(path: &Path) -> Result<(), LearnError> {
    verify_private_state_path(path)
}

fn infer_data_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.file_name().and_then(|name| name.to_str()) == Some("projects") {
            return dir.parent().map(Path::to_path_buf);
        }
        cur = dir.parent();
    }
    None
}
