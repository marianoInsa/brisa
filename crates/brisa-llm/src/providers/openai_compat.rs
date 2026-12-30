//! Adaptador OpenAI-Compatible con perfiles declarativos (`DP-015`).

use crate::canonical::{CanonicalRequest, StreamEvent};
use crate::providers::openai::OpenAiProvider;
use crate::providers::{BoxFuture, LlmProvider, ProviderConfig, ProviderTurnMeta};
use crate::transport::{ApiKey, CancellationSignal, HttpPool};
use crate::{LlmError, ProviderFamily};
use std::collections::BTreeMap;
use tokio::sync::mpsc;

/// Perfiles declarativos predefinidos para endpoints locales o remotos compatibles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatProfile {
    Ollama,
    Vllm,
    LlamaCpp,
    LmStudio,
    DeepSeek,
    OpenRouter,
    Groq,
    Custom,
}

impl CompatProfile {
    pub const fn default_base_url(self) -> &'static str {
        match self {
            Self::Ollama => "http://127.0.0.1:11434",
            Self::Vllm => "http://127.0.0.1:8000",
            Self::LlamaCpp => "http://127.0.0.1:8080",
            Self::LmStudio => "http://127.0.0.1:1234",
            Self::DeepSeek => "https://api.deepseek.com",
            Self::OpenRouter => "https://openrouter.ai/api",
            Self::Groq => "https://api.groq.com/openai",
            Self::Custom => "http://127.0.0.1:8000",
        }
    }

    pub const fn requires_auth(self) -> bool {
        matches!(self, Self::DeepSeek | Self::OpenRouter | Self::Groq)
    }

    pub const fn default_id(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Vllm => "vllm",
            Self::LlamaCpp => "llama_cpp",
            Self::LmStudio => "lm_studio",
            Self::DeepSeek => "deepseek",
            Self::OpenRouter => "openrouter",
            Self::Groq => "groq",
            Self::Custom => "openai_compatible",
        }
    }
}

/// Adaptador OpenAI-Compatible que reutiliza Chat Completions preservando prefijo KV-cache (`OPT-005`).
#[derive(Clone)]
pub struct OpenAiCompatibleProvider {
    inner: OpenAiProvider,
}

impl OpenAiCompatibleProvider {
    pub fn from_profile(
        profile: CompatProfile,
        base_url: Option<String>,
        api_key: Option<ApiKey>,
        default_model: impl Into<String>,
        pool: HttpPool,
    ) -> Self {
        let cfg = ProviderConfig {
            provider_id: profile.default_id().to_string(),
            family: ProviderFamily::OpenAiCompatible,
            base_url: base_url.unwrap_or_else(|| profile.default_base_url().to_string()),
            api_key,
            default_model: default_model.into(),
            extra_headers: BTreeMap::new(),
            openai_use_responses_api: false,
        };
        Self {
            inner: OpenAiProvider::new_with_optional_auth(cfg, pool, profile.requires_auth()),
        }
    }
}

impl LlmProvider for OpenAiCompatibleProvider {
    fn provider_id(&self) -> &str {
        self.inner.provider_id()
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::OpenAiCompatible
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        self.inner.build_chat_completions_body(req)
    }

    fn stream<'a>(
        &'a self,
        req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        self.inner.stream(req, tx, cancel)
    }
}
