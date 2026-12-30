//! Codecs JSON-RPC 2.0 y mensajes A2A v1.0+ con presupuestos estrictos (`KB-020`, `OPT-017`, `RNF-015`).

use crate::card::EvidenceArtifact;
use crate::error::A2aError;
use crate::TaskState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Tamaño máximo de payload JSON-RPC A2A (`1 MiB`, `ADR-007`).
pub const MAX_A2A_PAYLOAD_BYTES: usize = 1024 * 1024;

/// Tamaño máximo de un `A2aArtifact` compacto (`64 KiB`, `OPT-017`).
pub const MAX_ARTIFACT_BYTES: usize = 64 * 1024;

pub const METHOD_MESSAGE_SEND: &str = "message/send";
pub const METHOD_MESSAGE_STREAM: &str = "message/stream";
pub const METHOD_TASKS_GET: &str = "tasks/get";
pub const METHOD_TASKS_CANCEL: &str = "tasks/cancel";
pub const METHOD_TASKS_RESUBSCRIBE: &str = "tasks/resubscribe";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A2aMethod {
    MessageSend,
    MessageStream,
    TasksGet,
    TasksCancel,
    TasksResubscribe,
}

impl A2aMethod {
    pub fn parse(raw: &str) -> Result<Self, A2aError> {
        match raw {
            METHOD_MESSAGE_SEND => Ok(Self::MessageSend),
            METHOD_MESSAGE_STREAM => Ok(Self::MessageStream),
            METHOD_TASKS_GET => Ok(Self::TasksGet),
            METHOD_TASKS_CANCEL => Ok(Self::TasksCancel),
            METHOD_TASKS_RESUBSCRIBE => Ok(Self::TasksResubscribe),
            other => Err(A2aError::InvalidRequest(format!(
                "método JSON-RPC A2A desconocido: {other}"
            ))),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MessageSend => METHOD_MESSAGE_SEND,
            Self::MessageStream => METHOD_MESSAGE_STREAM,
            Self::TasksGet => METHOD_TASKS_GET,
            Self::TasksCancel => METHOD_TASKS_CANCEL,
            Self::TasksResubscribe => METHOD_TASKS_RESUBSCRIBE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum A2aRole {
    User,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum A2aPart {
    Text {
        text: String,
    },
    Data {
        data: Value,
    },
    FileRef {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A2aMessage {
    pub role: A2aRole,
    pub parts: Vec<A2aPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

impl A2aMessage {
    pub fn user_text(text: impl Into<String>) -> Self {
        Self {
            role: A2aRole::User,
            parts: vec![A2aPart::Text { text: text.into() }],
            message_id: None,
        }
    }

    pub fn agent_text(text: impl Into<String>) -> Self {
        Self {
            role: A2aRole::Agent,
            parts: vec![A2aPart::Text { text: text.into() }],
            message_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A2aArtifact {
    pub artifact_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub parts: Vec<A2aPart>,
}

impl A2aArtifact {
    pub fn enforce_budget(&self) -> Result<(), A2aError> {
        let size = serde_json::to_vec(self)?.len();
        if size > MAX_ARTIFACT_BYTES {
            return Err(A2aError::PayloadTooLarge(format!(
                "A2aArtifact '{}' excede {} bytes ({size})",
                self.artifact_id, MAX_ARTIFACT_BYTES
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SendMessageParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_id: Option<String>,
    pub message: A2aMessage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_role: Option<crate::card::FactoryRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskIdParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_event_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskStatusView {
    pub id: String,
    pub context_id: String,
    pub state: TaskState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_message: Option<String>,
    #[serde(default)]
    pub artifacts: Vec<A2aArtifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceArtifact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskStreamEvent {
    StatusUpdate {
        task_id: String,
        context_id: String,
        state: TaskState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default)]
        r#final: bool,
    },
    ArtifactUpdate {
        task_id: String,
        artifact: A2aArtifact,
    },
    EvidenceUpdate {
        task_id: String,
        evidence: EvidenceArtifact,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl JsonRpcRequest {
    pub fn new(id: Value, method: &str, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    pub const UNAUTHORIZED: i32 = -32001;
    pub const TASK_NOT_FOUND: i32 = -32002;
    pub const DEPTH_OR_CYCLE: i32 = -32003;
    pub const PAYLOAD_TOO_LARGE: i32 = -32004;

    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

pub fn parse_jsonrpc_request(bytes: &[u8]) -> Result<JsonRpcRequest, A2aError> {
    if bytes.len() > MAX_A2A_PAYLOAD_BYTES {
        return Err(A2aError::PayloadTooLarge(format!(
            "payload JSON-RPC excede {} bytes ({})",
            MAX_A2A_PAYLOAD_BYTES,
            bytes.len()
        )));
    }
    let req: JsonRpcRequest = serde_json::from_slice(bytes)
        .map_err(|e| A2aError::InvalidRequest(format!("JSON-RPC malformado: {e}")))?;
    if req.jsonrpc != "2.0" {
        return Err(A2aError::InvalidRequest(
            "versión JSON-RPC debe ser \"2.0\"".into(),
        ));
    }
    if req.id.is_null() {
        return Err(A2aError::InvalidRequest(
            "id JSON-RPC obligatorio y no nulo".into(),
        ));
    }
    Ok(req)
}
