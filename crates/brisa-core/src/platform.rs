//! Abstracción de plataforma (Linux y Windows Tier 1; extensible a macOS).

use sha2::{Digest, Sha256};
use std::env;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub enum PlatformError {
    MissingHomeDir,
    InvalidPath(&'static str),
    InsecurePermissions(String),
    LockTimeout(String),
    Entropy(String),
    Io(std::io::Error),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHomeDir => write!(f, "no se pudo resolver el directorio de usuario"),
            Self::InvalidPath(reason) => write!(f, "ruta inválida: {reason}"),
            Self::InsecurePermissions(msg) => write!(f, "permisos inseguros: {msg}"),
            Self::LockTimeout(msg) => write!(f, "timeout de lock: {msg}"),
            Self::Entropy(msg) => write!(f, "error de entropía CSPRNG: {msg}"),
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

/// Genera `N` bytes criptográficamente aleatorios (`getrandom`, 100% safe Rust).
pub fn random_bytes<const N: usize>() -> Result<[u8; N], PlatformError> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|e| PlatformError::Entropy(e.to_string()))?;
    Ok(buf)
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

/// Resuelve `candidate` dentro de `workspace_root` bloqueando *path traversal* y symlinks externos.
pub fn resolve_within_workspace(
    workspace_root: &Path,
    candidate: &Path,
    allow_missing_leaf: bool,
) -> Result<PathBuf, PlatformError> {
    if candidate.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath("ruta vacía"));
    }
    if candidate.to_string_lossy().contains('\0') {
        return Err(PlatformError::InvalidPath("byte nulo no permitido"));
    }
    let canon_root = fs::canonicalize(workspace_root)?;
    let rel: PathBuf = if candidate.is_absolute() {
        if let Ok(stripped) = candidate.strip_prefix(&canon_root) {
            stripped.to_path_buf()
        } else if let Ok(stripped) = candidate.strip_prefix(workspace_root) {
            stripped.to_path_buf()
        } else {
            return Err(PlatformError::InvalidPath(
                "ruta absoluta fuera del workspace",
            ));
        }
    } else {
        validate_relative_path(candidate)?;
        candidate.to_path_buf()
    };

    if rel.as_os_str().is_empty() {
        return Ok(canon_root);
    }

    let mut cur = canon_root.clone();
    let comps: Vec<_> = rel
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    for (idx, comp) in comps.iter().enumerate() {
        let is_last = idx + 1 == comps.len();
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(PlatformError::InvalidPath(
                                "symlink no permitido en ruta de workspace",
                            ));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if !allow_missing_leaf && is_last {
                            return Err(PlatformError::Io(e));
                        }
                        if !allow_missing_leaf && !is_last {
                            return Err(PlatformError::Io(e));
                        }
                    }
                    Err(e) => return Err(PlatformError::Io(e)),
                }
            }
            _ => {
                return Err(PlatformError::InvalidPath(
                    "componente de ruta no permitido",
                ));
            }
        }
    }

    if !cur.starts_with(&canon_root) {
        return Err(PlatformError::InvalidPath(
            "la ruta resuelta escapa del workspace",
        ));
    }
    Ok(cur)
}

/// Abre un archivo regular sin seguir symlinks (`O_NOFOLLOW` en Unix).
pub fn open_file_nofollow(path: &Path) -> Result<File, PlatformError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(PlatformError::InvalidPath(
            "symlink no permitido al abrir archivo",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o400000);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0100);
    }
    Ok(opts.open(path)?)
}

#[cfg(windows)]
fn apply_windows_private_dacl(path: &Path, is_dir: bool) -> Result<(), PlatformError> {
    use std::process::Command;
    let user = env::var("USERNAME")
        .or_else(|_| env::var("USER"))
        .map_err(|_| PlatformError::MissingHomeDir)?;
    let perm_spec = if is_dir {
        format!("{user}:(OI)(CI)F")
    } else {
        format!("{user}:F")
    };
    let mut cmd = Command::new("icacls");
    cmd.env_clear();
    if let Some(sys_root) = env::var_os("SystemRoot") {
        cmd.env("SystemRoot", sys_root);
    }
    let output = cmd
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(perm_spec)
        .output()?;
    if !output.status.success() {
        return Err(PlatformError::InsecurePermissions(format!(
            "icacls falló en {}",
            path.display()
        )));
    }
    Ok(())
}

/// Crea un directorio privado (`0700` en Unix; DACL NTFS exclusiva en Windows).
pub fn ensure_private_dir(path: &Path) -> Result<(), PlatformError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        // `mode(0700)` se aplica al crear el directorio, evitando la ventana en la que
        // otro hilo/proceso podría observar permisos por defecto antes del chmod.
        if let Err(err) = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
        {
            if err.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(err.into());
            }
        }
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Err(PlatformError::InsecurePermissions(format!(
                "{} es un symlink",
                path.display()
            )));
        }
        if !meta.file_type().is_dir() {
            return Err(PlatformError::InvalidPath(
                "directorio privado no es un directorio seguro",
            ));
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    {
        fs::create_dir_all(path)?;
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Err(PlatformError::InsecurePermissions(format!(
                "{} es un symlink",
                path.display()
            )));
        }
        if !meta.file_type().is_dir() {
            return Err(PlatformError::InvalidPath(
                "directorio privado no es un directorio seguro",
            ));
        }
        apply_windows_private_dacl(path, true)?;
    }
    Ok(())
}

/// Asegura permisos privados sobre un archivo existente (`0600` en Unix; DACL NTFS en Windows).
pub fn ensure_private_file(path: &Path) -> Result<(), PlatformError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    {
        apply_windows_private_dacl(path, false)?;
    }
    Ok(())
}

/// Verifica que un archivo o directorio no tenga permisos expuestos a grupo/otros (`DP-013`).
pub fn verify_private_permissions(path: &Path) -> Result<(), PlatformError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(PlatformError::InsecurePermissions(format!(
            "{} es un symlink",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(PlatformError::InsecurePermissions(format!(
                "{} tiene permisos {mode:04o} (esperado sin acceso de grupo/otros)",
                path.display()
            )));
        }
    }
    #[cfg(windows)]
    {
        use std::process::Command;
        let mut cmd = Command::new("icacls");
        cmd.env_clear();
        if let Some(sys_root) = env::var_os("SystemRoot") {
            cmd.env("SystemRoot", sys_root);
        }
        let output = cmd.arg(path).output()?;
        if !output.status.success() {
            return Err(PlatformError::InsecurePermissions(format!(
                "no se pudo inspeccionar DACL de {}",
                path.display()
            )));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        for forbidden in ["Everyone", "BUILTIN\\Users", "Authenticated Users"] {
            if stdout.contains(forbidden) {
                return Err(PlatformError::InsecurePermissions(format!(
                    "{} expone acceso a {forbidden}",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// Escribe atómicamente un archivo privado (`write-temp + sync_all + rename`) sin seguir symlinks.
pub fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    let parent = path
        .parent()
        .ok_or(PlatformError::InvalidPath("archivo sin directorio padre"))?;
    ensure_private_dir(parent)?;

    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(PlatformError::InvalidPath(
                "rechazada escritura sobre symlink",
            ));
        }
    }

    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("brisa");
    let tmp_path = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let write_res = (|| -> Result<(), PlatformError> {
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    #[cfg(windows)]
    {
        let _ = apply_windows_private_dacl(&tmp_path, false);
        if path.exists() {
            let _ = fs::remove_file(path);
        }
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(PlatformError::Io(err));
    }
    Ok(())
}

/// Lock inter-proceso atómico basado en `create_new` (100% safe Rust, MSRV 1.82).
pub struct FileLockGuard {
    lock_path: PathBuf,
}

impl FileLockGuard {
    pub fn acquire(lock_path: &Path, timeout: Duration) -> Result<Self, PlatformError> {
        if let Some(parent) = lock_path.parent() {
            ensure_private_dir(parent)?;
        }
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(lock_path) {
                Ok(mut f) => {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let _ = writeln!(f, "pid={} ts={ts}", std::process::id());
                    return Ok(Self {
                        lock_path: lock_path.to_path_buf(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if is_stale_lock(lock_path, Duration::from_secs(60)) {
                        let _ = fs::remove_file(lock_path);
                        continue;
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err(PlatformError::LockTimeout(format!(
                            "no se pudo adquirir {}",
                            lock_path.display()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(PlatformError::Io(e)),
            }
        }
    }
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

fn is_stale_lock(lock_path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = fs::symlink_metadata(lock_path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age > max_age)
        .unwrap_or(false)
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
        verify_private_permissions(&tmp).expect("private dir ok");

        let secret_file = tmp.join("secret.key");
        atomic_write_private(&secret_file, b"top-secret").expect("atomic write");
        verify_private_permissions(&secret_file).expect("private file ok");

        let lock = FileLockGuard::acquire(&tmp.join("idx.lock"), Duration::from_millis(200))
            .expect("acquire lock");
        assert!(tmp.join("idx.lock").exists());
        drop(lock);
        assert!(!tmp.join("idx.lock").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn random_bytes_are_non_zero_and_unique() {
        let a: [u8; 32] = random_bytes().expect("rng a");
        let b: [u8; 32] = random_bytes().expect("rng b");
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }
}
