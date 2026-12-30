//! Capa multi-proveedor LLM, caching determinista y cuotas pasivas (`ADR-002`).

use serde::{Deserialize, Serialize};

/// Familias de proveedores LLM soportadas en v1.0 (`DP-015`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderFamily {
    Anthropic,
    OpenAi,
    Gemini,
    OpenAiCompatible,
}

/// Origen de los datos de cuota del proveedor (`DP-012`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaSource {
    HttpHeaders,
    LocalBudget,
    Combined,
}

/// Instantánea normalizada de uso de cuota por proveedor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderQuotaSnapshot {
    pub provider_id: String,
    pub rpm_pct: Option<f32>,
    pub tpm_pct: Option<f32>,
    pub reset_at: Option<u64>,
    pub source: QuotaSource,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn deterministic_json_key_order() {
        let mut map = BTreeMap::new();
        map.insert("z_key", 1);
        map.insert("a_key", 2);
        let serialized = serde_json::to_string(&map).expect("serialize");
        assert_eq!(serialized, r#"{"a_key":2,"z_key":1}"#);
    }

    #[test]
    fn serializes_quota_snapshot() {
        let snap = ProviderQuotaSnapshot {
            provider_id: "anthropic".to_string(),
            rpm_pct: Some(38.0),
            tpm_pct: Some(20.0),
            reset_at: Some(1_735_520_000),
            source: QuotaSource::HttpHeaders,
        };
        let json = serde_json::to_string(&snap).expect("serialize");
        assert!(json.contains("\"provider_id\":\"anthropic\""));
        assert!(json.contains("\"source\":\"http_headers\""));
    }
}
