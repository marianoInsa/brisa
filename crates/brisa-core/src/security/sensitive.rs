//! Detector determinista de rutas sensibles excluidas (`PRIVACIDAD_Y_CONTRATO_DATOS.md` §4.2).

use crate::tdd::glob::{glob_match, normalize_rel_path};
use std::path::Path;

const SENSITIVE_REL_PATTERNS: &[&str] = &[
    ".env",
    ".env.*",
    "**/.env",
    "**/.env.*",
    "*.envrc",
    "**/*.envrc",
    "*.pem",
    "**/*.pem",
    "*.key",
    "**/*.key",
    "*.p12",
    "**/*.p12",
    "*.pfx",
    "**/*.pfx",
    "id_rsa*",
    "**/id_rsa*",
    "id_ed25519*",
    "**/id_ed25519*",
    ".git/hooks/**",
    ".git/config",
    ".netrc",
    "**/.netrc",
    ".npmrc",
    "**/.npmrc",
    ".pypirc",
    "**/.pypirc",
];

const HOME_SENSITIVE_SUFFIXES: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube/config",
    ".docker/config.json",
    ".azure",
    ".config/gcloud",
    ".netrc",
    ".npmrc",
    ".pypirc",
];

/// Evalúa si una ruta relativa o absoluta apunta a un archivo/directorio sensible.
pub fn is_sensitive_path(path: &Path, brisa_data_dir: Option<&Path>) -> bool {
    let raw = path.to_string_lossy();
    let norm = normalize_rel_path(path).to_ascii_lowercase();

    if SENSITIVE_REL_PATTERNS
        .iter()
        .any(|pat| glob_match(pat, &norm))
    {
        return true;
    }

    if let Some(data_dir) = brisa_data_dir {
        if path.starts_with(data_dir) {
            return true;
        }
        let data_norm = normalize_rel_path(data_dir).to_ascii_lowercase();
        if !data_norm.is_empty() && norm.starts_with(&data_norm) {
            return true;
        }
    }

    let unix_raw = raw.replace('\\', "/").to_ascii_lowercase();
    for suffix in HOME_SENSITIVE_SUFFIXES {
        let home_tilde = format!("~/{suffix}");
        if unix_raw == home_tilde
            || unix_raw.starts_with(&format!("{home_tilde}/"))
            || unix_raw.contains(&format!("/{suffix}/"))
            || unix_raw.ends_with(&format!("/{suffix}"))
        {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_env_keys_git_and_home_secrets() {
        assert!(is_sensitive_path(Path::new(".env"), None));
        assert!(is_sensitive_path(Path::new("config/.env.production"), None));
        assert!(is_sensitive_path(Path::new("certs/server.pem"), None));
        assert!(is_sensitive_path(Path::new(".git/hooks/pre-commit"), None));
        assert!(is_sensitive_path(Path::new(".git/config"), None));
        assert!(is_sensitive_path(Path::new("/home/user/.ssh/id_rsa"), None));
        assert!(is_sensitive_path(Path::new("~/.aws/credentials"), None));
        assert!(!is_sensitive_path(Path::new("src/main.rs"), None));
        assert!(!is_sensitive_path(Path::new("tests/env_test.rs"), None));
    }
}
