//! Modelo canónico de conversación, eventos de streaming e integridad en *steering* (`ADR-002`, `DP-010`).

use crate::{ProviderFamily, ProviderQuotaSnapshot};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Rol de un mensaje dentro del historial canónico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// Bloque de contenido tipado dentro de un mensaje canónico.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Thinking {
        text: String,
        signature: Option<String>,
        family: ProviderFamily,
    },
    ToolUse {
        id: String,
        name: String,
        input: BTreeMap<String, serde_json::Value>,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
}

/// Mensaje canónico compuesto por uno o más bloques de contenido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalMessage {
    pub role: Role,
    pub blocks: Vec<ContentBlock>,
}

impl CanonicalMessage {
    pub fn user_text(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            blocks: vec![ContentBlock::Text { text: text.into() }],
        }
    }

    pub fn assistant_text(text: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            blocks: vec![ContentBlock::Text { text: text.into() }],
        }
    }
}

/// Especificación declarativa de una herramienta expuesta al modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

/// Esfuerzo de razonamiento por fase (*Reasoning Sandwich*, `ADR-009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Fast,
    #[default]
    Medium,
    High,
}

/// Petición canónica separando prefijo estable (*append-only*) y cola efímera (`OPT-005`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalRequest {
    pub model: String,
    pub system_prompt: String,
    pub tools: Vec<ToolSpec>,
    pub stable_messages: Vec<CanonicalMessage>,
    pub ephemeral_tail: Vec<CanonicalMessage>,
    pub max_tokens: u32,
    pub temperature: Option<f32>,
    pub reasoning: ReasoningEffort,
    pub prompt_cache_key: Option<String>,
    pub cache_warming_allowed: bool,
}

impl CanonicalRequest {
    pub fn new(model: impl Into<String>, system_prompt: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            system_prompt: system_prompt.into(),
            tools: Vec::new(),
            stable_messages: Vec::new(),
            ephemeral_tail: Vec::new(),
            max_tokens: 4096,
            temperature: None,
            reasoning: ReasoningEffort::Medium,
            prompt_cache_key: None,
            cache_warming_allowed: false,
        }
    }

    /// Devuelve todos los mensajes en orden de envío (`stable_messages` seguido de `ephemeral_tail`).
    pub fn all_messages(&self) -> impl Iterator<Item = &CanonicalMessage> {
        self.stable_messages
            .iter()
            .chain(self.ephemeral_tail.iter())
    }
}

/// Contadores de uso de tokens normalizados por turno (`RF-003`, `OPT-016`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

/// Motivo de cierre de un turno del modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Cancelled,
    Other(String),
}

/// Eventos normalizados emitidos durante el streaming SSE de cualquier proveedor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta {
        text: String,
        signature: Option<String>,
    },
    ToolUseStart {
        id: String,
        name: String,
    },
    ToolUseInputDelta {
        id: String,
        partial_json: String,
    },
    ToolUseDone {
        id: String,
    },
    Usage(TokenUsage),
    Quota(ProviderQuotaSnapshot),
    Done(StopReason),
}

/// Disposición de una llamada a herramienta interrumpida durante *steering* (`DP-010`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SteeringDisposition {
    Skipped,
    MovedToBackground { job_id: String },
}

/// Sintetiza `ToolResult` compactos válidos para cada `tool_use_id` interrumpido por *steering* (`DP-010`).
pub fn synthesize_steering_tool_results(
    interrupted: &[(String, SteeringDisposition)],
) -> CanonicalMessage {
    let blocks = interrupted
        .iter()
        .map(|(tool_use_id, disposition)| {
            let content = match disposition {
                SteeringDisposition::Skipped => "[skipped: user steering]".to_string(),
                SteeringDisposition::MovedToBackground { job_id } => {
                    format!("[moved to bg: job_id={job_id}]")
                }
            };
            ContentBlock::ToolResult {
                tool_use_id: tool_use_id.clone(),
                content,
                is_error: false,
            }
        })
        .collect();

    CanonicalMessage {
        role: Role::Tool,
        blocks,
    }
}
