//! Manifiesto criptográfico SHA-256, caché RAM acotada con spill CAS y auto-curación anti-symlink (`O_NOFOLLOW`).

use super::glob::{GitignoreFilter, PathClass, PathClassifier};
use super::inline_rust::{extract_inline_test_spans, verify_inline_spans_unchanged};
use super::{TddConfig, TddError};
use crate::platform::{ensure_private_dir, validate_relative_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedFileEntry {
    pub sha256_hex: String,
    pub size_bytes: u64,
    pub class: PathClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViolationKind {
    Modified,
    Deleted,
    SymlinkSwapped,
    UnauthorizedTestCreated,
    InlineRustTampered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestViolation {
    pub kind: ViolationKind,
    pub path: PathBuf,
    pub healed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestLockManifest {
    pub schema_version: u32,
    pub locked_files: BTreeMap<PathBuf, LockedFileEntry>,
    pub locked_inline_rust: BTreeMap<PathBuf, Vec<String>>,
    #[serde(skip)]
    ram_cache: BTreeMap<PathBuf, Vec<u8>>,
    #[serde(skip)]
    ram_cache_bytes: usize,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn load_gitignore(workspace_root: &Path, extra_ignored: &[String]) -> GitignoreFilter {
    let gi_path = workspace_root.join(".gitignore");
    let content = fs::read_to_string(gi_path).unwrap_or_default();
    GitignoreFilter::from_gitignore_str(&content, extra_ignored.to_vec())
}

pub fn build_classifier(workspace_root: &Path, config: &TddConfig) -> PathClassifier {
    PathClassifier {
        test_patterns: config.test_patterns.clone(),
        fixture_patterns: config.fixture_patterns.clone(),
        runner_configs: config.runner_configs.clone(),
        filter: load_gitignore(workspace_root, &config.extra_ignored_dirs),
    }
}

fn collect_workspace_files(
    root: &Path,
    rel_dir: &Path,
    classifier: &PathClassifier,
    out: &mut Vec<PathBuf>,
) -> Result<(), TddError> {
    let abs_dir = if rel_dir.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel_dir)
    };
    let entries = fs::read_dir(&abs_dir)?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let rel = if rel_dir.as_os_str().is_empty() {
            PathBuf::from(name)
        } else {
            rel_dir.join(name)
        };
        if validate_relative_path(&rel).is_err() {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.file_type().is_symlink() {
            // No seguimos symlinks externos al escanear el workspace.
            continue;
        }
        if meta.is_dir() {
            if classifier.filter.is_ignored(&rel, true) {
                continue;
            }
            collect_workspace_files(root, &rel, classifier, out)?;
        } else if meta.is_file() {
            out.push(rel);
        }
    }
    Ok(())
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn read_regular_nofollow(path: &Path) -> Result<Vec<u8>, TddError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(TddError::PathSecurity(format!(
            "symlink no permitido al leer: {}",
            path.display()
        )));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o400000); // O_NOFOLLOW en Linux
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0100); // O_NOFOLLOW en macOS
    }
    use std::io::Read;
    let mut file = opts.open(path)?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

fn write_cas_blob(cas_dir: &Path, sha_hex: &str, bytes: &[u8]) -> Result<(), TddError> {
    if !is_valid_sha256_hex(sha_hex) {
        return Err(TddError::PathSecurity("hash SHA-256 inválido".to_string()));
    }
    ensure_private_dir(cas_dir)?;
    let blob_path = cas_dir.join(format!("{sha_hex}.blob"));
    if blob_path.exists() {
        return Ok(());
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cas_dir.join(format!(".cas-{}-{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp_path, &blob_path)?;
    Ok(())
}

fn read_cas_blob(cas_dir: &Path, sha_hex: &str) -> Result<Vec<u8>, TddError> {
    if !is_valid_sha256_hex(sha_hex) {
        return Err(TddError::PathSecurity(
            "hash SHA-256 inválido en CAS".to_string(),
        ));
    }
    let blob_path = cas_dir.join(format!("{sha_hex}.blob"));
    read_regular_nofollow(&blob_path)
}

fn validate_parent_within_workspace(
    canonical_root: &Path,
    abs_target: &Path,
) -> Result<PathBuf, TddError> {
    let rel_target: PathBuf = match abs_target.strip_prefix(canonical_root) {
        Ok(r) => r.to_path_buf(),
        Err(_) => {
            let parent = abs_target
                .parent()
                .ok_or_else(|| TddError::PathSecurity("ruta sin directorio padre".to_string()))?;
            if parent.exists() {
                let cp = fs::canonicalize(parent)?;
                if let Ok(stripped) = cp.strip_prefix(canonical_root) {
                    stripped.to_path_buf()
                } else {
                    return Err(TddError::PathSecurity(format!(
                        "ruta fuera del workspace: {}",
                        abs_target.display()
                    )));
                }
            } else {
                return Err(TddError::PathSecurity(format!(
                    "ruta fuera del workspace: {}",
                    abs_target.display()
                )));
            }
        }
    };
    let mut cur = canonical_root.to_path_buf();
    let components: Vec<_> = rel_target.components().collect();
    // Si rel_target incluye el nombre de archivo (cuando vino de strip_prefix(canonical_root)),
    // solo recorremos los directorios padre; si vino del branch `parent`, ya es el padre completo.
    let dir_components = if abs_target.starts_with(canonical_root) && !components.is_empty() {
        &components[..components.len() - 1]
    } else {
        &components[..]
    };

    for comp in dir_components {
        match comp {
            std::path::Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(TddError::PathSecurity(format!(
                                "directorio padre es symlink: {}",
                                cur.display()
                            )));
                        }
                        if !meta.is_dir() {
                            return Err(TddError::PathSecurity(format!(
                                "componente padre no es directorio: {}",
                                cur.display()
                            )));
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        fs::create_dir(&cur)?;
                    }
                    Err(err) => return Err(TddError::Io(err)),
                }
            }
            std::path::Component::CurDir => {}
            _ => {
                return Err(TddError::PathSecurity(
                    "componente padre inválido en ruta".to_string(),
                ));
            }
        }
    }

    let canonical_parent = fs::canonicalize(&cur)?;
    if !canonical_parent.starts_with(canonical_root) {
        return Err(TddError::PathSecurity(format!(
            "directorio padre escapa del workspace: {}",
            abs_target.display()
        )));
    }
    Ok(canonical_parent)
}

fn atomic_heal_file(
    canonical_root: &Path,
    abs_target: &Path,
    original_bytes: &[u8],
) -> Result<(), TddError> {
    let canonical_parent = validate_parent_within_workspace(canonical_root, abs_target)?;
    if let Ok(meta) = fs::symlink_metadata(abs_target) {
        if meta.file_type().is_symlink() {
            fs::remove_file(abs_target)?;
        }
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = canonical_parent.join(format!(".brisa-tdd-heal-{}-{seq}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    file.write_all(original_bytes)?;
    file.sync_all()?;
    drop(file);
    let file_name = abs_target
        .file_name()
        .ok_or_else(|| TddError::PathSecurity("nombre de archivo inválido".to_string()))?;
    fs::rename(&tmp, canonical_parent.join(file_name))?;
    Ok(())
}

impl TestLockManifest {
    /// Captura snapshot criptográfico de tests, fixtures, configs y bloques `#[cfg(test)]` inline.
    pub fn capture(
        workspace_root: &Path,
        cas_dir: &Path,
        config: &TddConfig,
    ) -> Result<Self, TddError> {
        let classifier = build_classifier(workspace_root, config);
        let mut files = Vec::new();
        collect_workspace_files(workspace_root, Path::new(""), &classifier, &mut files)?;
        files.sort();

        let mut locked_files = BTreeMap::new();
        let mut locked_inline_rust = BTreeMap::new();
        let mut ram_cache = BTreeMap::new();
        let mut ram_cache_bytes = 0usize;

        for rel in files {
            let class = classifier.classify(&rel);
            let abs = workspace_root.join(&rel);
            match class {
                PathClass::TestFile | PathClass::FixtureFile | PathClass::RunnerConfig => {
                    let bytes = read_regular_nofollow(&abs)?;
                    let sha = sha256_hex(&bytes);
                    write_cas_blob(cas_dir, &sha, &bytes)?;
                    locked_files.insert(
                        rel.clone(),
                        LockedFileEntry {
                            sha256_hex: sha,
                            size_bytes: bytes.len() as u64,
                            class,
                        },
                    );
                    if ram_cache_bytes.saturating_add(bytes.len()) <= config.max_ram_cache_bytes {
                        ram_cache_bytes += bytes.len();
                        ram_cache.insert(rel, bytes);
                    }
                }
                PathClass::InlineRustCandidate => {
                    let bytes = read_regular_nofollow(&abs)?;
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        let spans = extract_inline_test_spans(text);
                        if !spans.is_empty() {
                            let hashes: Vec<String> =
                                spans.into_iter().map(|s| s.sha256_hex).collect();
                            let sha = sha256_hex(&bytes);
                            write_cas_blob(cas_dir, &sha, &bytes)?;
                            locked_inline_rust.insert(rel.clone(), hashes);
                            locked_files.insert(
                                rel.clone(),
                                LockedFileEntry {
                                    sha256_hex: sha,
                                    size_bytes: bytes.len() as u64,
                                    class,
                                },
                            );
                            if ram_cache_bytes.saturating_add(bytes.len())
                                <= config.max_ram_cache_bytes
                            {
                                ram_cache_bytes += bytes.len();
                                ram_cache.insert(rel, bytes);
                            }
                        }
                    }
                }
                PathClass::ProductionCode | PathClass::IgnoredCache => {}
            }
        }

        Ok(Self {
            schema_version: 1,
            locked_files,
            locked_inline_rust,
            ram_cache,
            ram_cache_bytes,
        })
    }

    pub fn ram_cached_bytes(&self) -> usize {
        self.ram_cache_bytes
    }

    fn original_bytes(&self, rel: &Path, cas_dir: &Path) -> Result<Vec<u8>, TddError> {
        if let Some(cached) = self.ram_cache.get(rel) {
            return Ok(cached.clone());
        }
        let entry = self
            .locked_files
            .get(rel)
            .ok_or_else(|| TddError::Internal("entrada faltante en manifest".to_string()))?;
        read_cas_blob(cas_dir, &entry.sha256_hex)
    }

    /// Verifica integridad contra hashes bloqueados y restaura atómicamente cualquier alteración.
    pub fn verify_and_heal(
        &self,
        workspace_root: &Path,
        cas_dir: &Path,
        config: &TddConfig,
    ) -> Result<Vec<ManifestViolation>, TddError> {
        let canonical_root = fs::canonicalize(workspace_root)?;
        let mut violations = Vec::new();

        for (rel, entry) in &self.locked_files {
            validate_relative_path(rel)?;
            let abs = canonical_root.join(rel);
            match fs::symlink_metadata(&abs) {
                Err(_) => {
                    let orig = self.original_bytes(rel, cas_dir)?;
                    atomic_heal_file(&canonical_root, &abs, &orig)?;
                    violations.push(ManifestViolation {
                        kind: ViolationKind::Deleted,
                        path: rel.clone(),
                        healed: true,
                    });
                }
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        let orig = self.original_bytes(rel, cas_dir)?;
                        atomic_heal_file(&canonical_root, &abs, &orig)?;
                        violations.push(ManifestViolation {
                            kind: ViolationKind::SymlinkSwapped,
                            path: rel.clone(),
                            healed: true,
                        });
                        continue;
                    }
                    let current = read_regular_nofollow(&abs)?;
                    if entry.class == PathClass::InlineRustCandidate {
                        if let Some(expected_hashes) = self.locked_inline_rust.get(rel) {
                            let ok = std::str::from_utf8(&current)
                                .ok()
                                .map(|s| verify_inline_spans_unchanged(expected_hashes, s).is_ok())
                                .unwrap_or(false);
                            if !ok {
                                let orig = self.original_bytes(rel, cas_dir)?;
                                atomic_heal_file(&canonical_root, &abs, &orig)?;
                                violations.push(ManifestViolation {
                                    kind: ViolationKind::InlineRustTampered,
                                    path: rel.clone(),
                                    healed: true,
                                });
                            }
                        }
                    } else if sha256_hex(&current) != entry.sha256_hex {
                        let orig = self.original_bytes(rel, cas_dir)?;
                        atomic_heal_file(&canonical_root, &abs, &orig)?;
                        violations.push(ManifestViolation {
                            kind: ViolationKind::Modified,
                            path: rel.clone(),
                            healed: true,
                        });
                    }
                }
            }
        }

        // Detecta y elimina archivos de test o fixtures no autorizados creados en GREEN/REFACTOR.
        let classifier = build_classifier(workspace_root, config);
        let mut current_files = Vec::new();
        collect_workspace_files(
            workspace_root,
            Path::new(""),
            &classifier,
            &mut current_files,
        )?;
        for rel in current_files {
            if !self.locked_files.contains_key(&rel) {
                let class = classifier.classify(&rel);
                if matches!(class, PathClass::TestFile | PathClass::FixtureFile) {
                    let abs = canonical_root.join(&rel);
                    if validate_parent_within_workspace(&canonical_root, &abs).is_ok() {
                        let _ = fs::remove_file(&abs);
                    }
                    violations.push(ManifestViolation {
                        kind: ViolationKind::UnauthorizedTestCreated,
                        path: rel,
                        healed: true,
                    });
                }
            }
        }

        Ok(violations)
    }

    /// Re-hidrata la caché en RAM tras deserializar desde JSONL, verificando que los blobs CAS existen.
    pub fn validate_cas_backing(&self, cas_dir: &Path) -> Result<(), TddError> {
        for entry in self.locked_files.values() {
            if !is_valid_sha256_hex(&entry.sha256_hex) {
                return Err(TddError::PathSecurity(
                    "hash SHA-256 inválido en manifest".to_string(),
                ));
            }
            let blob = cas_dir.join(format!("{}.blob", entry.sha256_hex));
            if !blob.is_file() {
                return Err(TddError::Persistence(format!(
                    "blob CAS faltante para {}",
                    entry.sha256_hex
                )));
            }
        }
        Ok(())
    }
}
