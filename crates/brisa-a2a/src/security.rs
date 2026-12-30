//! Seguridad A2A: auth en tiempo constante, call_chain HMAC-SHA256 y anti-SSRF/anti-rebinding (`ADR-007`, `RNF-015`).

use crate::card::AgentCard;
use crate::error::A2aError;
use crate::MAX_A2A_DEPTH;
use brisa_core::platform::{
    atomic_write_private, ensure_private_dir, open_file_nofollow, random_bytes,
    verify_private_permissions,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;

/// Máximo de redirecciones HTTP permitidas al consultar Agent Cards (`ADR-007`).
pub const MAX_REDIRECTS: usize = 2;

/// Comparación en tiempo constante para tokens y firmas HMAC (`RNF-015`).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff: u8 = if a.len() == b.len() { 0 } else { 1 };
    for i in 0..max_len {
        let ba = a.get(i).copied().unwrap_or(0);
        let bb = b.get(i).copied().unwrap_or(0);
        diff |= ba ^ bb;
    }
    diff == 0
}

/// Token Bearer local cuyo `Debug` nunca expone el secreto (`RNF-008`).
#[derive(Clone, PartialEq, Eq)]
pub struct A2aAuthToken(String);

impl fmt::Debug for A2aAuthToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("A2aAuthToken([REDACTED])")
    }
}

impl A2aAuthToken {
    pub fn from_raw(token: impl Into<String>) -> Result<Self, A2aError> {
        let t = token.into();
        if t.trim().is_empty() {
            return Err(A2aError::Unauthorized("token A2A vacío".into()));
        }
        Ok(Self(t))
    }

    pub fn generate() -> Result<Self, A2aError> {
        let bytes: [u8; 32] = random_bytes()?;
        Ok(Self(hex_encode(&bytes)))
    }

    pub fn load_or_create(brisa_data_dir: &Path) -> Result<Self, A2aError> {
        let dir = brisa_data_dir.join("a2a");
        ensure_private_dir(&dir)?;
        let path = dir.join("local.token");
        if path.exists() {
            verify_private_permissions(&path)?;
            let mut f = open_file_nofollow(&path)?;
            let mut raw = String::new();
            f.read_to_string(&mut raw)?;
            return Self::from_raw(raw.trim().to_string());
        }
        let tok = Self::generate()?;
        atomic_write_private(&path, tok.0.as_bytes())?;
        Ok(tok)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn verify_bearer_header(&self, header_val: &str) -> bool {
        let Some(provided) = header_val
            .strip_prefix("Bearer ")
            .or_else(|| header_val.strip_prefix("bearer "))
        else {
            return false;
        };
        constant_time_eq(provided.trim().as_bytes(), self.0.as_bytes())
    }
}

/// RFC 2104 HMAC-SHA256 sobre `sha2::Sha256` sin dependencias externas.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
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

/// Clave HMAC local para firmar `X-Brisa-Call-Chain` (`ADR-007`).
#[derive(Clone, PartialEq, Eq)]
pub struct CallChainKey([u8; 32]);

impl fmt::Debug for CallChainKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CallChainKey([REDACTED])")
    }
}

impl CallChainKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn generate() -> Result<Self, A2aError> {
        Ok(Self(random_bytes::<32>()?))
    }

    pub fn load_or_create(brisa_data_dir: &Path) -> Result<Self, A2aError> {
        let dir = brisa_data_dir.join("a2a");
        ensure_private_dir(&dir)?;
        let path = dir.join("callchain.key");
        if path.exists() {
            verify_private_permissions(&path)?;
            let mut f = open_file_nofollow(&path)?;
            let mut raw = Vec::new();
            f.read_to_end(&mut raw)?;
            if raw.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&raw);
                return Ok(Self(key));
            }
            return Err(A2aError::Unauthorized(
                "callchain.key corrupta (longitud inesperada)".into(),
            ));
        }
        let key = Self::generate()?;
        atomic_write_private(&path, &key.0)?;
        Ok(key)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Cadena de delegación firmada para impedir bucles y escalación de profundidad (`MAX_A2A_DEPTH = 4`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallChain {
    pub depth: u8,
    pub origin_id: String,
    pub hops: Vec<String>,
    pub hmac_hex: String,
}

impl CallChain {
    pub fn new_root(origin_id: impl Into<String>, key: &CallChainKey) -> Result<Self, A2aError> {
        let origin = origin_id.into();
        if origin.trim().is_empty() || origin.contains(['|', ',']) {
            return Err(A2aError::DepthOrCycle("origin_id A2A inválido".into()));
        }
        let hops = vec![origin.clone()];
        let hmac_hex = Self::compute_mac(0, &origin, &hops, key);
        Ok(Self {
            depth: 0,
            origin_id: origin,
            hops,
            hmac_hex,
        })
    }

    pub fn advance(
        &self,
        next_agent_id: impl Into<String>,
        key: &CallChainKey,
    ) -> Result<Self, A2aError> {
        self.verify(key)?;
        let next = next_agent_id.into();
        if next.trim().is_empty() || next.contains(['|', ',']) {
            return Err(A2aError::DepthOrCycle("agent_id A2A inválido".into()));
        }
        let next_depth = self.depth.saturating_add(1);
        if next_depth > MAX_A2A_DEPTH {
            return Err(A2aError::DepthOrCycle(format!(
                "profundidad máxima A2A ({MAX_A2A_DEPTH}) excedida"
            )));
        }
        if self.hops.iter().any(|h| h == &next) {
            return Err(A2aError::DepthOrCycle(format!(
                "ciclo de delegación A2A detectado hacia '{next}'"
            )));
        }
        let mut hops = self.hops.clone();
        hops.push(next);
        let hmac_hex = Self::compute_mac(next_depth, &self.origin_id, &hops, key);
        Ok(Self {
            depth: next_depth,
            origin_id: self.origin_id.clone(),
            hops,
            hmac_hex,
        })
    }

    pub fn verify(&self, key: &CallChainKey) -> Result<(), A2aError> {
        if self.depth > MAX_A2A_DEPTH {
            return Err(A2aError::DepthOrCycle(
                "profundidad de call_chain excede MAX_A2A_DEPTH".into(),
            ));
        }
        if self.hops.len() != (self.depth as usize).saturating_add(1) {
            return Err(A2aError::DepthOrCycle(
                "longitud de hops inconsistente con depth".into(),
            ));
        }
        for (idx, hop) in self.hops.iter().enumerate() {
            if hop.trim().is_empty() || hop.contains(['|', ',']) {
                return Err(A2aError::DepthOrCycle("hop inválido en call_chain".into()));
            }
            if self.hops[..idx].iter().any(|prev| prev == hop) {
                return Err(A2aError::DepthOrCycle(format!(
                    "ciclo detectado en call_chain para '{hop}'"
                )));
            }
        }
        let expected = Self::compute_mac(self.depth, &self.origin_id, &self.hops, key);
        if !constant_time_eq(self.hmac_hex.as_bytes(), expected.as_bytes()) {
            return Err(A2aError::DepthOrCycle(
                "firma HMAC de call_chain inválida".into(),
            ));
        }
        Ok(())
    }

    pub fn to_header_value(&self) -> Result<String, A2aError> {
        let json = serde_json::to_string(self)?;
        if json.contains('\n') || json.contains('\r') {
            return Err(A2aError::InvalidRequest(
                "call_chain contiene saltos de línea".into(),
            ));
        }
        Ok(json)
    }

    pub fn from_header_value(raw: &str) -> Result<Self, A2aError> {
        if raw.len() > 4096 {
            return Err(A2aError::PayloadTooLarge(
                "cabecera X-Brisa-Call-Chain excede 4 KiB".into(),
            ));
        }
        serde_json::from_str(raw)
            .map_err(|e| A2aError::DepthOrCycle(format!("call_chain malformada: {e}")))
    }

    fn compute_mac(depth: u8, origin: &str, hops: &[String], key: &CallChainKey) -> String {
        let canonical = format!("{depth}|{origin}|{}", hops.join(","));
        let mac = hmac_sha256(key.as_bytes(), canonical.as_bytes());
        hex_encode(&mac)
    }
}

/// Política anti-SSRF (`ADR-007`). Por defecto estricta (`https://` obligatorio, sin IPs privadas ni IPC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SsrfPolicy {
    pub allow_loopback_http_for_local: bool,
    pub allow_local_ipc: bool,
}

impl SsrfPolicy {
    pub const fn strict() -> Self {
        Self {
            allow_loopback_http_for_local: false,
            allow_local_ipc: false,
        }
    }

    pub const fn local_ipc() -> Self {
        Self {
            allow_loopback_http_for_local: false,
            allow_local_ipc: true,
        }
    }

    pub const fn local_loopback_only() -> Self {
        Self {
            allow_loopback_http_for_local: true,
            allow_local_ipc: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

/// Clasifica si una IP pertenece a rangos no enrutables, privados, loopback, link-local, CGNAT o mapeados.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_ipv4(mapped);
            }
            if let Some(compat) = v6.to_ipv4() {
                return is_forbidden_ipv4(compat);
            }
            is_forbidden_ipv6(v6)
        }
    }
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback() // 127.0.0.0/8
        || v4.is_private() // 10/8, 172.16/12, 192.168/16
        || v4.is_link_local() // 169.254.0.0/16
        || v4.is_broadcast() // 255.255.255.255
        || v4.is_unspecified() // 0.0.0.0
        || v4.is_multicast() // 224.0.0.0/4
        || o[0] == 0 // 0.0.0.0/8
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // TEST-NET-1
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // 198.18.0.0/15 benchmarking
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // TEST-NET-3
        || o[0] >= 240 // 240.0.0.0/4 reservado
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    let segs = v6.segments();
    v6.is_loopback() // ::1
        || v6.is_unspecified() // ::
        || v6.is_multicast() // ff00::/8
        || (segs[0] & 0xfe00) == 0xfc00 // fc00::/7 ULA
        || (segs[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (segs[0] & 0xffc0) == 0xfec0 // fec0::/10 site-local (deprecado)
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // 2001:db8::/32 documentación
        || (segs[0] == 0x2001 && segs[1] == 0x0000) // 2001::/32 Teredo
        || segs[0] == 0x2002 // 2002::/16 6to4
        || (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0000 && segs[3] == 0x0000 && segs[4] == 0x0000 && segs[5] == 0x0000) // 64:ff9b::/96 NAT64
        || (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001) // 64:ff9b:1::/48 NAT64 local
        || (segs[0] == 0x0100 && segs[1] == 0x0000 && segs[2] == 0x0000 && segs[3] == 0x0000)
    // 100::/64 discard
}

pub fn parse_and_validate_remote_url(
    raw: &str,
    policy: &SsrfPolicy,
) -> Result<ParsedUrl, A2aError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n', '\0']) {
        return Err(A2aError::ForbiddenSsrf(
            "URL vacía o con caracteres de control".into(),
        ));
    }
    let Some((scheme_raw, rest)) = trimmed.split_once("://") else {
        return Err(A2aError::ForbiddenSsrf("URL sin esquema".into()));
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    match scheme.as_str() {
        "https" => {}
        "http" if policy.allow_loopback_http_for_local => {}
        other => {
            return Err(A2aError::ForbiddenSsrf(format!(
                "esquema '{other}' no permitido"
            )));
        }
    }

    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(A2aError::ForbiddenSsrf(
            "autoridad vacía o credenciales embebidas prohibidas".into(),
        ));
    }

    let (host, port) = parse_host_port(authority, if scheme == "https" { 443 } else { 80 })?;
    if host.eq_ignore_ascii_case("localhost") && !policy.allow_loopback_http_for_local {
        return Err(A2aError::ForbiddenSsrf(
            "localhost prohibido por anti-SSRF".into(),
        ));
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        validate_resolved_ip(ip, &scheme, policy)?;
    } else if scheme == "http" && !host.eq_ignore_ascii_case("localhost") {
        return Err(A2aError::ForbiddenSsrf(
            "HTTP sin TLS solo permitido para loopback local".into(),
        ));
    }

    let pq = if path_and_query.starts_with('/') {
        path_and_query.to_string()
    } else {
        format!("/{path_and_query}")
    };

    Ok(ParsedUrl {
        scheme,
        host,
        port,
        path_and_query: pq,
    })
}

fn parse_host_port(authority: &str, default_port: u16) -> Result<(String, u16), A2aError> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some((v6_host, tail)) = after_open.split_once(']') else {
            return Err(A2aError::ForbiddenSsrf("IPv6 malformada en URL".into()));
        };
        let port = if tail.is_empty() {
            default_port
        } else if let Some(p_str) = tail.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| A2aError::ForbiddenSsrf("puerto inválido en URL".into()))?
        } else {
            return Err(A2aError::ForbiddenSsrf("autoridad IPv6 inválida".into()));
        };
        return Ok((v6_host.to_string(), port));
    }

    if let Some((h, p_str)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err(A2aError::ForbiddenSsrf(
                "IPv6 debe ir entre corchetes".into(),
            ));
        }
        let port = p_str
            .parse::<u16>()
            .map_err(|_| A2aError::ForbiddenSsrf("puerto inválido en URL".into()))?;
        return Ok((h.to_string(), port));
    }

    Ok((authority.to_string(), default_port))
}

fn validate_resolved_ip(ip: IpAddr, scheme: &str, policy: &SsrfPolicy) -> Result<(), A2aError> {
    if policy.allow_loopback_http_for_local && ip.is_loopback() && scheme == "http" {
        return Ok(());
    }
    if is_forbidden_ip(ip) {
        return Err(A2aError::ForbiddenSsrf(format!(
            "IP prohibida resuelta: {ip}"
        )));
    }
    if scheme == "http" {
        return Err(A2aError::ForbiddenSsrf(
            "HTTP sin TLS prohibido para IPs no loopback".into(),
        ));
    }
    Ok(())
}

/// Resuelve DNS y verifica todas las IPs devueltas antes de abrir socket (`anti-rebinding`).
pub async fn resolve_and_validate_dns(
    parsed: &ParsedUrl,
    policy: &SsrfPolicy,
) -> Result<Vec<SocketAddr>, A2aError> {
    if let Ok(ip) = parsed.host.parse::<IpAddr>() {
        validate_resolved_ip(ip, &parsed.scheme, policy)?;
        return Ok(vec![SocketAddr::new(ip, parsed.port)]);
    }

    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((parsed.host.as_str(), parsed.port))
        .await
        .map_err(|e| A2aError::Transport(format!("error DNS para {}: {e}", parsed.host)))?
        .collect();
    if addrs.is_empty() {
        return Err(A2aError::ForbiddenSsrf(
            "DNS no devolvió direcciones".into(),
        ));
    }
    for addr in &addrs {
        validate_resolved_ip(addr.ip(), &parsed.scheme, policy)?;
    }
    Ok(addrs)
}

/// Valida toda URL anunciada en `supportedInterfaces` de una `AgentCard` (`ADR-007`).
pub fn validate_card_interfaces(card: &AgentCard, policy: &SsrfPolicy) -> Result<(), A2aError> {
    card.validate()?;
    for iface in &card.supported_interfaces {
        if iface.url.starts_with("unix://") || iface.url.starts_with("pipe://") {
            if !policy.allow_local_ipc {
                return Err(A2aError::ForbiddenSsrf(
                    "esquema IPC local (unix:// o pipe://) prohibido por política estricta".into(),
                ));
            }
            continue;
        }
        parse_and_validate_remote_url(&iface.url, policy)?;
    }
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
