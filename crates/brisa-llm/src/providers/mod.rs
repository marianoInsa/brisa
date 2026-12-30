//! Adaptadores nativos por familia de proveedor LLM (`ADR-002`, `DP-015`).

pub mod anthropic;
pub mod gemini;
pub mod openai;
pub mod openai_compat;

use crate::canonical::{CanonicalRequest, StreamEvent};
use crate::transport::{ApiKey, CancellationSignal};
use crate::{LlmError, ProviderFamily, ProviderQuotaSnapshot};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use tokio::sync::mpsc;

/// Futuro *boxed* para evitar `async-trait` y mantener dependencias mínimas (`OPT-001`).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Configuración declarativa de un adaptador de proveedor LLM.
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub provider_id: String,
    pub family: ProviderFamily,
    pub base_url: String,
    pub api_key: Option<ApiKey>,
    pub default_model: String,
    pub extra_headers: BTreeMap<String, String>,
    pub openai_use_responses_api: bool,
}

impl ProviderConfig {
    pub fn trimmed_base_url(&self) -> &str {
        self.base_url.trim_end_matches('/')
    }
}

/// Metadatos devueltos al concluir o cancelar un turno de streaming.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderTurnMeta {
    pub status: u16,
    pub quota: Option<ProviderQuotaSnapshot>,
    pub prefix_hash: String,
    pub attempts: u32,
    pub cancelled: bool,
}

/// Contrato uniforme para todos los adaptadores nativos de proveedores LLM (`ADR-002`).
pub trait LlmProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn family(&self) -> ProviderFamily;
    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError>;
    fn stream<'a>(
        &'a self,
        req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>>;
}

/// Envía un `StreamEvent` sin paniquear si el receptor cerró el canal.
pub(crate) fn send_stream_event(
    tx: &mpsc::Sender<Result<StreamEvent, LlmError>>,
    event: StreamEvent,
) {
    let _ = tx.try_send(Ok(event));
}

pub(crate) fn require_api_key(config: &ProviderConfig) -> Result<&str, LlmError> {
    match config.api_key.as_ref() {
        Some(key) if !key.is_empty() => Ok(key.expose()),
        _ => Err(LlmError::InvalidConfig(format!(
            "falta API key para proveedor '{}'",
            config.provider_id
        ))),
    }
}
