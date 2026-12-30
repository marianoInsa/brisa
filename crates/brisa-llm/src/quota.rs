//! Extracción pasiva de cuotas desde headers HTTP sin requests adicionales (`DP-012`, `DP-015`).

use crate::{ProviderFamily, ProviderQuotaSnapshot, QuotaSource};
use http::HeaderMap;
use serde::{Deserialize, Serialize};

/// Nivel de alerta preventiva de cuota según `DP-012`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaAlertLevel {
    Normal,
    Warning80,
    Critical95,
    Exhausted429,
}

impl ProviderQuotaSnapshot {
    /// Clasifica el estado de cuota aplicando los umbrales `80%` / `95%` / `429` (`DP-012`).
    pub fn alert_level(&self, http_status: Option<u16>) -> QuotaAlertLevel {
        if http_status == Some(429) {
            return QuotaAlertLevel::Exhausted429;
        }
        let max_pct = match (self.rpm_pct, self.tpm_pct) {
            (Some(r), Some(t)) => r.max(t),
            (Some(r), None) => r,
            (None, Some(t)) => t,
            (None, None) => return QuotaAlertLevel::Normal,
        };
        if max_pct >= 95.0 {
            QuotaAlertLevel::Critical95
        } else if max_pct >= 80.0 {
            QuotaAlertLevel::Warning80
        } else {
            QuotaAlertLevel::Normal
        }
    }
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

fn header_f32(headers: &HeaderMap, name: &str) -> Option<f32> {
    header_str(headers, name)?.parse::<f32>().ok()
}

fn used_pct(limit: Option<f32>, remaining: Option<f32>) -> Option<f32> {
    let (limit, remaining) = (limit?, remaining?);
    if limit <= 0.0 {
        return None;
    }
    let used = (limit - remaining).clamp(0.0, limit);
    Some(((used / limit) * 100.0).clamp(0.0, 100.0))
}

fn parse_duration_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Ok(secs) = s.parse::<u64>() {
        return Some(secs);
    }
    if let Some(ms) = s.strip_suffix("ms") {
        let v = ms.parse::<f64>().ok()?;
        return Some((v / 1000.0).ceil().max(0.0) as u64);
    }
    if let Some(sec) = s.strip_suffix('s') {
        let v = sec.parse::<f64>().ok()?;
        return Some(v.ceil().max(0.0) as u64);
    }
    if let Some(min) = s.strip_suffix('m') {
        let v = min.parse::<f64>().ok()?;
        return Some((v * 60.0).ceil().max(0.0) as u64);
    }
    if let Some(hr) = s.strip_suffix('h') {
        let v = hr.parse::<f64>().ok()?;
        return Some((v * 3600.0).ceil().max(0.0) as u64);
    }
    None
}

/// Extrae `retry-after` en segundos acotado por `max_cap_secs`.
pub fn parse_retry_after_secs(headers: &HeaderMap, max_cap_secs: u64) -> Option<u64> {
    let raw = header_str(headers, "retry-after")?;
    let secs = raw.parse::<u64>().ok()?;
    Some(secs.min(max_cap_secs))
}

/// Extrae la instantánea de cuota desde headers HTTP de respuesta según familia de proveedor.
pub fn extract_quota_snapshot(
    family: ProviderFamily,
    provider_id: &str,
    headers: &HeaderMap,
    now_unix: u64,
) -> Option<ProviderQuotaSnapshot> {
    let (rpm_pct, tpm_pct, reset_delta) = match family {
        ProviderFamily::Anthropic => {
            let rpm = used_pct(
                header_f32(headers, "anthropic-ratelimit-requests-limit"),
                header_f32(headers, "anthropic-ratelimit-requests-remaining"),
            );
            let tpm = used_pct(
                header_f32(headers, "anthropic-ratelimit-tokens-limit"),
                header_f32(headers, "anthropic-ratelimit-tokens-remaining"),
            );
            let reset = header_str(headers, "anthropic-ratelimit-requests-reset")
                .or_else(|| header_str(headers, "anthropic-ratelimit-tokens-reset"))
                .and_then(parse_duration_secs);
            (rpm, tpm, reset)
        }
        ProviderFamily::OpenAi | ProviderFamily::OpenAiCompatible | ProviderFamily::Gemini => {
            let rpm = used_pct(
                header_f32(headers, "x-ratelimit-limit-requests"),
                header_f32(headers, "x-ratelimit-remaining-requests"),
            );
            let tpm = used_pct(
                header_f32(headers, "x-ratelimit-limit-tokens"),
                header_f32(headers, "x-ratelimit-remaining-tokens"),
            );
            let reset = header_str(headers, "x-ratelimit-reset-requests")
                .or_else(|| header_str(headers, "x-ratelimit-reset-tokens"))
                .and_then(parse_duration_secs);
            (rpm, tpm, reset)
        }
    };

    let retry_after = parse_retry_after_secs(headers, 3600);
    if rpm_pct.is_none() && tpm_pct.is_none() && reset_delta.is_none() && retry_after.is_none() {
        return None;
    }

    let reset_at = reset_delta
        .or(retry_after)
        .map(|delta| now_unix.saturating_add(delta));

    Some(ProviderQuotaSnapshot {
        provider_id: provider_id.to_string(),
        rpm_pct,
        tpm_pct,
        reset_at,
        source: QuotaSource::HttpHeaders,
    })
}
