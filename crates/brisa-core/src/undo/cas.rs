//! Almacén CAS SHA-256 fuera del repo para snapshots `/undo` (`DP-008`, `OPT-013`).

use crate::platform::{atomic_write_private, ensure_private_dir, open_file_nofollow};
use crate::tdd::manifest::sha256_hex;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Límite máximo por archivo para snapshots CAS (25 MiB según `DP-008`).
pub const MAX_SNAPSHOT_FILE_BYTES: u64 = 25 * 1024 * 1024;

pub fn is_valid_sha256(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn blob_path(blobs_dir: &Path, sha_hex: &str) -> Result<PathBuf, String> {
    if !is_valid_sha256(sha_hex) {
        return Err("hash SHA-256 inválido en CAS /undo".into());
    }
    let prefix = &sha_hex[..2];
    Ok(blobs_dir.join(prefix).join(format!("{sha_hex}.blob")))
}

/// Almacena un blob por contenido SHA-256 bajo permisos `0700`/`0600` (o DACL NTFS).
pub fn store_blob(blobs_dir: &Path, bytes: &[u8]) -> Result<(String, u64), String> {
    if (bytes.len() as u64) > MAX_SNAPSHOT_FILE_BYTES {
        return Err(format!(
            "archivo excede límite de 25 MiB para snapshot /undo ({} bytes)",
            bytes.len()
        ));
    }
    let hash = sha256_hex(bytes);
    let path = blob_path(blobs_dir, &hash)?;
    if !path.exists() {
        if let Some(parent) = path.parent() {
            ensure_private_dir(parent).map_err(|e| e.to_string())?;
        }
        atomic_write_private(&path, bytes).map_err(|e| e.to_string())?;
    }
    Ok((hash, bytes.len() as u64))
}

/// Lee un blob y verifica su integridad SHA-256 antes de restaurar en el workspace.
pub fn load_verified_blob(blobs_dir: &Path, sha_hex: &str) -> Result<Vec<u8>, String> {
    let path = blob_path(blobs_dir, sha_hex)?;
    let mut file =
        open_file_nofollow(&path).map_err(|e| format!("error abriendo blob CAS {sha_hex}: {e}"))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| format!("error leyendo blob CAS {sha_hex}: {e}"))?;
    let actual = sha256_hex(&buf);
    if actual != sha_hex {
        return Err(format!(
            "corrupción CAS detectada para {sha_hex} (actual {actual})"
        ));
    }
    Ok(buf)
}

/// Calcula el tamaño total ocupado por blobs CAS en un directorio.
pub fn total_blobs_bytes(blobs_dir: &Path) -> u64 {
    if !blobs_dir.exists() {
        return 0;
    }
    let mut total = 0u64;
    let Ok(prefixes) = fs::read_dir(blobs_dir) else {
        return 0;
    };
    for p in prefixes.filter_map(Result::ok) {
        let Ok(files) = fs::read_dir(p.path()) else {
            continue;
        };
        for f in files.filter_map(Result::ok) {
            if let Ok(meta) = fs::symlink_metadata(f.path()) {
                if meta.is_file() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}
