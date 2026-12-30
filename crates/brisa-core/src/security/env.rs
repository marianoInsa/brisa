//! Aislamiento de credenciales frente a subprocesos (`RNF-008`, `ADR-007`).

use std::process::Command;

const SAFE_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    // Windows Tier 1
    "SystemRoot",
    "ComSpec",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "PATHEXT",
];

const FORBIDDEN_CREDENTIAL_MARKERS: &[&str] = &[
    "API_KEY",
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "ANTHROPIC_",
    "OPENAI_",
    "GEMINI_",
    "GOOGLE_API",
    "AWS_",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "BRISA_A2A",
    "AUTHORIZATION",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "NODE_OPTIONS",
    "PYTHONPATH",
    "RUBYOPT",
    "PERL5OPT",
];

/// Construye un entorno limpio `env_clear()` + allowlist mínima segura para subprocesos.
#[derive(Debug, Clone, Default)]
pub struct SubprocessEnv {
    extra_safe: Vec<(String, String)>,
}

impl SubprocessEnv {
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade una variable explícita solo si no coincide con nombres de credenciales.
    pub fn try_add_var(&mut self, key: impl Into<String>, val: impl Into<String>) -> bool {
        let key = key.into();
        if is_forbidden_env_name(&key) {
            return false;
        }
        self.extra_safe.push((key, val.into()));
        true
    }

    /// Aplica `env_clear()` y reinyecta solo la allowlist segura al `std::process::Command`.
    pub fn apply_std(&self, cmd: &mut Command) {
        cmd.env_clear();
        for key in SAFE_ENV_ALLOWLIST {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        for (k, v) in &self.extra_safe {
            if !is_forbidden_env_name(k) {
                cmd.env(k, v);
            }
        }
    }

    /// Aplica `env_clear()` y reinyecta solo la allowlist segura al `tokio::process::Command`.
    pub fn apply_tokio(&self, cmd: &mut tokio::process::Command) {
        cmd.env_clear();
        for key in SAFE_ENV_ALLOWLIST {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        for (k, v) in &self.extra_safe {
            if !is_forbidden_env_name(k) {
                cmd.env(k, v);
            }
        }
    }
}

pub fn is_forbidden_env_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    FORBIDDEN_CREDENTIAL_MARKERS
        .iter()
        .any(|marker| upper.contains(marker))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_credential_vars_from_allowlist() {
        let mut env = SubprocessEnv::new();
        assert!(!env.try_add_var("OPENAI_API_KEY", "sk-123"));
        assert!(!env.try_add_var("BRISA_A2A_TOKEN", "tok"));
        assert!(env.try_add_var("RUST_BACKTRACE", "1"));
    }
}
