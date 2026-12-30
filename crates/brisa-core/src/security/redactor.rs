//! Redactor determinista con HMAC-SHA256 truncado (`DP-013`, `PRIVACIDAD_Y_CONTRATO_DATOS.md` §4.1).

use crate::platform::{
    atomic_write_private, random_bytes, verify_private_permissions, PlatformError,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Clave local única por instalación para correlación HMAC-SHA256 sin fuga entre máquinas.
#[derive(Clone)]
pub struct Redactor {
    key: [u8; 32],
    session_secrets: BTreeSet<String>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redactor")
            .field("key", &"[REDACTED]")
            .field("session_secrets_count", &self.session_secrets.len())
            .finish()
    }
}

impl Redactor {
    /// Crea un `Redactor` en memoria con clave aleatoria CSPRNG (para pruebas o sesiones efímeras).
    pub fn ephemeral() -> Result<Self, PlatformError> {
        Ok(Self {
            key: random_bytes::<32>()?,
            session_secrets: BTreeSet::new(),
        })
    }

    /// Crea un `Redactor` determinista a partir de una clave explícita de 32 bytes.
    pub fn from_key(key: [u8; 32]) -> Self {
        Self {
            key,
            session_secrets: BTreeSet::new(),
        }
    }

    /// Carga `<brisa_data_dir>/redact.key` validando permisos `0600`/DACL, o la genera con CSPRNG.
    pub fn load_or_create(brisa_data_dir: &Path) -> Result<Self, PlatformError> {
        let key_path = brisa_data_dir.join("redact.key");
        if key_path.exists() {
            verify_private_permissions(&key_path)?;
            let bytes = fs::read(&key_path)?;
            if bytes.len() != 32 {
                return Err(PlatformError::InsecurePermissions(format!(
                    "longitud inválida en {} (esperados 32 bytes)",
                    key_path.display()
                )));
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(Self::from_key(key));
        }
        let key = random_bytes::<32>()?;
        atomic_write_private(&key_path, &key)?;
        verify_private_permissions(&key_path)?;
        Ok(Self::from_key(key))
    }

    /// Registra un secreto conocido de la sesión para sustitución exacta (Capa 1).
    pub fn register_session_secret(&mut self, secret: impl Into<String>) {
        let s = secret.into();
        if s.len() >= 6 {
            self.session_secrets.insert(s);
        }
    }

    /// Redacta secretos en 3 capas devolviendo marcadores `[REDACTED:<tipo>:<hash4>]`.
    pub fn redact(&self, input: &str) -> String {
        let mut out = input.to_string();

        // Capa 1: coincidencia exacta de secretos de sesión (de mayor a menor longitud).
        let mut sorted: Vec<&String> = self.session_secrets.iter().collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.len()));
        for secret in sorted {
            if out.contains(secret.as_str()) {
                let marker = self.format_marker("session_secret", secret);
                out = out.replace(secret.as_str(), &marker);
            }
        }

        // Capa 2a: bloques PEM privados.
        out = redact_pem_blocks(self, &out);

        // Capa 2b: credenciales embebidas en URLs `scheme://user:pass@host`.
        out = redact_url_credentials(self, &out);

        // Capa 2c: prefijos estructurados de API keys / tokens / JWT.
        out = redact_structured_tokens(self, &out);

        // Capa 2d + 3: asignaciones sensibles (`*_KEY`, `*_TOKEN`, etc.) y entropía acotada por contexto.
        out = redact_contextual_assignments(self, &out);

        out
    }

    fn format_marker(&self, kind: &str, secret: &str) -> String {
        let mac = hmac_sha256(&self.key, secret.trim().as_bytes());
        let mut hash4 = String::with_capacity(4);
        let _ = write!(&mut hash4, "{:02x}{:02x}", mac[0], mac[1]);
        format!("[REDACTED:{kind}:{hash4}]")
    }
}

/// RFC 2104 HMAC-SHA256 sobre `sha2::Sha256` (0 dependencias externas).
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn redact_pem_blocks(redactor: &Redactor, input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start..];
        if let Some(end_tag) = after_start.find("-----END ") {
            let tail = &after_start[end_tag..];
            let block_end = tail.find("-----").map(|n| {
                let after = &tail[n + 5..];
                end_tag + n + 5 + after.find("-----").map(|m| m + 5).unwrap_or(0)
            });
            if let Some(len) = block_end {
                let pem = &after_start[..len];
                out.push_str(&redactor.format_marker("private_key", pem));
                rest = &after_start[len..];
                continue;
            }
        }
        out.push_str("-----BEGIN ");
        rest = &rest[start + 11..];
    }
    out.push_str(rest);
    out
}

fn redact_url_credentials(redactor: &Redactor, input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let head = &rest[..scheme_pos + 3];
        out.push_str(head);
        let after = &rest[scheme_pos + 3..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>' | ']'))
            .unwrap_or(after.len());
        let auth_and_host = &after[..end];
        if let Some(at_pos) = auth_and_host.find('@') {
            let userinfo = &auth_and_host[..at_pos];
            if let Some(colon_pos) = userinfo.find(':') {
                let user = &userinfo[..colon_pos];
                let pass = &userinfo[colon_pos + 1..];
                if !pass.is_empty() && !pass.starts_with("[REDACTED:") {
                    out.push_str(user);
                    out.push(':');
                    out.push_str(&redactor.format_marker("url_password", pass));
                    out.push_str(&auth_and_host[at_pos..]);
                    rest = &after[end..];
                    continue;
                }
            }
        }
        out.push_str(auth_and_host);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '=')
}

fn redact_structured_tokens(redactor: &Redactor, input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let slice = &input[i..];
        if let Some((kind, tok_len)) = match_structured_prefix(slice) {
            let token = &slice[..tok_len];
            out.push_str(&redactor.format_marker(kind, token));
            i += tok_len;
            continue;
        }

        if let Some(bearer_len) = match_bearer_header(slice) {
            let prefix_len = "Bearer ".len();
            out.push_str(&slice[..prefix_len]);
            let tok = &slice[prefix_len..bearer_len];
            let kind = match_structured_prefix(tok)
                .map(|(k, _)| k)
                .unwrap_or("bearer");
            out.push_str(&redactor.format_marker(kind, tok));
            i += bearer_len;
            continue;
        }

        let ch = slice.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn match_structured_prefix(s: &str) -> Option<(&'static str, usize)> {
    let kind = if s.starts_with("sk-ant-") || s.starts_with("sk-") || s.starts_with("AIza") {
        "api_key"
    } else if s.starts_with("ghp_") || s.starts_with("gho_") || s.starts_with("github_pat_") {
        "token"
    } else if s.starts_with("AKIA") {
        "aws_key"
    } else if s.starts_with("eyJ") && is_jwt_prefix(s) {
        "jwt"
    } else {
        return None;
    };

    let len = s
        .chars()
        .take_while(|&c| is_token_char(c))
        .map(char::len_utf8)
        .sum();
    if len >= 12 {
        Some((kind, len))
    } else {
        None
    }
}

fn is_jwt_prefix(s: &str) -> bool {
    let tok: String = s.chars().take_while(|&c| is_token_char(c)).collect();
    let mut parts = tok.split('.');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c), None) if a.len() >= 8 && b.len() >= 8 && c.len() >= 8
    )
}

fn match_bearer_header(s: &str) -> Option<usize> {
    if !s.starts_with("Bearer ") && !s.starts_with("bearer ") {
        return None;
    }
    let after = &s["Bearer ".len()..];
    if after.starts_with("[REDACTED:") {
        return None;
    }
    let tok_len: usize = after
        .chars()
        .take_while(|&c| is_token_char(c))
        .map(char::len_utf8)
        .sum();
    if tok_len >= 12 {
        Some("Bearer ".len() + tok_len)
    } else {
        None
    }
}

fn redact_contextual_assignments(redactor: &Redactor, input: &str) -> String {
    const MARKERS: &[&str] = &[
        "_key",
        "_token",
        "_secret",
        "_password",
        "password",
        "secret",
        "api_key",
        "authorization",
    ];
    let mut out = Vec::new();
    for line in input.split_inclusive('\n') {
        let lower = line.to_ascii_lowercase();
        let marker_pos = MARKERS.iter().filter_map(|m| lower.find(m)).min();
        if let Some(pos) = marker_pos {
            out.push(redact_assignment_values_in_line(redactor, line, pos));
        } else {
            out.push(line.to_string());
        }
    }
    out.concat()
}

fn redact_assignment_values_in_line(redactor: &Redactor, line: &str, marker_pos: usize) -> String {
    let tail = &line[marker_pos..];
    let rel_sep = tail.find('=').or_else(|| tail.find(':'));
    let Some(rel_pos) = rel_sep else {
        return line.to_string();
    };
    let pos = marker_pos + rel_pos;
    let (lhs, rhs_with_sep) = line.split_at(pos + 1);
    let trimmed = rhs_with_sep.trim();
    if trimmed.is_empty() || trimmed.contains("[REDACTED:") {
        return line.to_string();
    }
    let candidate = trimmed
        .trim_start_matches(['"', '\'', ' '])
        .split(['"', '\'', ',', '}', ' ', '\t', '\r', '\n'])
        .next()
        .unwrap_or("");
    if candidate.len() >= 8
        && (shannon_entropy(candidate) >= 3.2 || lhs.to_ascii_lowercase().contains("password"))
    {
        let marker = redactor.format_marker("secret", candidate);
        return line.replacen(candidate, &marker, 1);
    }
    line.to_string()
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    let bytes = s.as_bytes();
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut entropy = 0.0;
    for &count in &counts {
        if count > 0 {
            let p = (count as f64) / len;
            entropy -= p * p.log2();
        }
    }
    entropy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_deterministically_per_key_without_hash_false_positives() {
        let mut r1 = Redactor::from_key([1u8; 32]);
        let r2 = Redactor::from_key([2u8; 32]);
        r1.register_session_secret("my-live-session-secret");

        let fake_jwt_header = ["eyJ", "hbGciOiJIUzI1NiJ9"].concat();
        let fake_jwt = format!(
            "{fake_jwt_header}.{}.sig1234567890",
            ["eyJ", "zdWIiOiIxMjM0NTY3OCJ9"].concat()
        );
        let sample = format!(
            "commit 8f3a1b2c9d0e4f5a6b7c8d9e0f1a2b3c4d5e6f7a\n\
             Authorization: Bearer {fake_jwt}\n\
             ANTHROPIC_API_KEY=sk-ant-api03-abcdef1234567890\n\
             tok=my-live-session-secret"
        );
        let out1 = r1.redact(&sample);
        let out2 = r2.redact(&sample);

        assert!(out1.contains("8f3a1b2c9d0e4f5a6b7c8d9e0f1a2b3c4d5e6f7a"));
        assert!(!out1.contains("sk-ant-api03-abcdef1234567890"));
        assert!(!out1.contains("my-live-session-secret"));
        assert!(!out1.contains(&fake_jwt_header));
        assert!(out1.contains("[REDACTED:api_key:"));
        assert!(out1.contains("[REDACTED:jwt:"));
        assert!(out1.contains("[REDACTED:session_secret:"));
        // Claves distintas producen hashes distintos (sin correlación cruzada).
        assert_ne!(out1, out2);
    }
}
