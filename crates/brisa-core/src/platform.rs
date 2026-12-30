//! Abstracción de plataforma (Linux y Windows Tier 1; extensible a macOS).

use sha2::{Digest, Sha256};
use std::env;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub enum PlatformError {
    MissingHomeDir,
    InvalidPath(&'static str),
    Io(std::io::Error),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHomeDir => write!(f, "no se pudo resolver el directorio de usuario"),
            Self::InvalidPath(reason) => write!(f, "ruta inválida: {reason}"),
            Self::Io(err) => write!(f, "error de E/S de plataforma: {err}"),
        }
    }
}

impl std::error::Error for PlatformError {}

impl From<std::io::Error> for PlatformError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Resuelve `<brisa_data_dir>` fuera de repositorios según el sistema operativo.
pub fn data_dir() -> Result<PathBuf, PlatformError> {
    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(local).join("brisa"));
        }
        if let Some(profile) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("brisa"));
        }
        Err(PlatformError::MissingHomeDir)
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg).join("brisa"));
        }
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or(PlatformError::MissingHomeDir)?;
        Ok(PathBuf::from(home).join(".local/share/brisa"))
    }
}

/// Resuelve el directorio de configuración de usuario de Brisa.
pub fn config_dir() -> Result<PathBuf, PlatformError> {
    #[cfg(windows)]
    {
        if let Some(roaming) = env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(roaming).join("brisa"));
        }
        if let Some(profile) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("brisa"));
        }
        Err(PlatformError::MissingHomeDir)
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg).join("brisa"));
        }
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or(PlatformError::MissingHomeDir)?;
        Ok(PathBuf::from(home).join(".config/brisa"))
    }
}

/// Calcula el `<repo-hash>` SHA-256 sobre la ruta canonicalizada del workspace.
pub fn canonical_repo_hash(workspace_root: &Path) -> Result<String, PlatformError> {
    let canonical = fs::canonicalize(workspace_root)?;
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

/// Valida que una ruta relativa no escape del workspace ni contenga bytes nulos.
pub fn validate_relative_path(rel: &Path) -> Result<(), PlatformError> {
    if rel.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath("ruta vacía"));
    }
    if rel.to_string_lossy().contains('\0') {
        return Err(PlatformError::InvalidPath("byte nulo no permitido"));
    }
    if rel.is_absolute() {
        return Err(PlatformError::InvalidPath("ruta absoluta no permitida"));
    }
    for comp in rel.components() {
        match comp {
            Component::ParentDir => {
                return Err(PlatformError::InvalidPath(
                    "navegación padre (..) no permitida",
                ));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(PlatformError::InvalidPath("prefijo o raíz no permitidos"));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(())
}

/// Crea un directorio privado (`0700` en Unix; DACL NTFS pendiente en KB-014 para Windows).
pub fn ensure_private_dir(path: &Path) -> Result<(), PlatformError> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_data_and_config_dirs() {
        assert!(data_dir().expect("data_dir").ends_with("brisa"));
        assert!(config_dir().expect("config_dir").ends_with("brisa"));
    }

    #[test]
    fn rejects_unsafe_relative_paths() {
        assert!(validate_relative_path(Path::new("../secret")).is_err());
        assert!(validate_relative_path(Path::new("a/../../b")).is_err());
        assert!(validate_relative_path(Path::new("")).is_err());
        assert!(validate_relative_path(Path::new("src/main.rs")).is_ok());
    }

    #[test]
    fn computes_stable_repo_hash_and_private_dir() {
        let tmp = env::temp_dir().join(format!("brisa-core-test-{}", std::process::id()));
        ensure_private_dir(&tmp).expect("ensure_private_dir");
        let h1 = canonical_repo_hash(&tmp).expect("hash1");
        let h2 = canonical_repo_hash(&tmp).expect("hash2");
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
