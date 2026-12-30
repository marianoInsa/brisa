//! Capa multi-proveedor LLM, caching determinista, cuotas pasivas y `/handoff` (`ADR-002`).

pub mod caching;
pub mod canonical;
pub mod deterministic;
pub mod handoff;
pub mod providers;
pub mod quota;
pub mod routing;
pub mod sse;
pub mod transport;

use serde::{Deserialize, Serialize};
use std::fmt;

pub use caching::{should_warm_cache, CacheCatalog, CachePricing, CacheStrategy};
pub use canonical::{
    synthesize_steering_tool_results, CanonicalMessage, CanonicalRequest, ContentBlock,
    ReasoningEffort, Role, SteeringDisposition, StopReason, StreamEvent, TokenUsage, ToolSpec,
};
pub use deterministic::{canonicalize_json, prefix_sha256_hex, to_deterministic_json};
pub use handoff::{build_handoff_package, HandoffPackage, HANDOFF_MAX_BYTES};
pub use providers::{
    anthropic::AnthropicProvider,
    gemini::GeminiProvider,
    openai::OpenAiProvider,
    openai_compat::{CompatProfile, OpenAiCompatibleProvider},
    BoxFuture, LlmProvider, ProviderConfig, ProviderTurnMeta,
};
pub use quota::{extract_quota_snapshot, parse_retry_after_secs, QuotaAlertLevel};
pub use routing::{
    AgentRole, CrossModelSelector, FailureTracker, ModelSlot, RoleModelRouting, RoleRoutePolicy,
};
pub use sse::{SseEvent, SseParser, MAX_SSE_EVENT_BYTES};
pub use transport::{ApiKey, CancellationController, CancellationSignal, HttpPool, RetryPolicy};

/// Familias de proveedores LLM soportadas en v1.0 (`DP-015`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

/// Errores tipados de la capa LLM sin exponer credenciales (`RNF-010`).
#[derive(Debug, Clone, PartialEq)]
pub enum LlmError {
    InvalidConfig(String),
    Serialization(String),
    Transport(String),
    Stream(String),
    HttpStatus {
        status: u16,
        quota: Option<ProviderQuotaSnapshot>,
        message: String,
    },
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "configuración LLM inválida: {msg}"),
            Self::Serialization(msg) => write!(f, "error de serialización JSON: {msg}"),
            Self::Transport(msg) => write!(f, "error de transporte HTTP/TLS: {msg}"),
            Self::Stream(msg) => write!(f, "error en stream SSE: {msg}"),
            Self::HttpStatus {
                status, message, ..
            } => write!(f, "respuesta HTTP {status}: {message}"),
        }
    }
}

impl std::error::Error for LlmError {}
