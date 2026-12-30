//! Protocolo A2A v1.0+, Agent Cards y coordinación multi-agente (`ADR-006`, `ADR-007`, `KB-020`, `KB-021`).

pub mod card;
pub mod client;
pub mod error;
pub mod jsonrpc;
pub mod orchestrator;
pub mod security;
pub mod server;
pub mod sse;
pub mod task;
pub mod transport;

pub use card::{
    AgentCapabilities, AgentCard, AgentRegistry, AgentSkillDecl, EvidenceArtifact, FactoryRole,
    SecurityScheme, SupportedInterface, MAX_EVIDENCE_ARTIFACT_BYTES,
};
pub use client::A2aClient;
pub use error::A2aError;
pub use jsonrpc::{
    parse_jsonrpc_request, A2aArtifact, A2aMessage, A2aMethod, A2aPart, A2aRole, JsonRpcError,
    JsonRpcRequest, JsonRpcResponse, SendMessageParams, TaskIdParams, TaskStatusView,
    TaskStreamEvent, MAX_A2A_PAYLOAD_BYTES, MAX_ARTIFACT_BYTES,
};
pub use orchestrator::{
    select_explorer_mode, DelegationOutcome, DelegationRequest, EscalationNotice, ExplainReport,
    ExplorerMode, MultiAgentOrchestrator, OrchestratorConfig,
};
pub use security::{
    constant_time_eq, hmac_sha256, is_forbidden_ip, parse_and_validate_remote_url,
    resolve_and_validate_dns, validate_card_interfaces, A2aAuthToken, CallChain, CallChainKey,
    ParsedUrl, SsrfPolicy, MAX_REDIRECTS,
};
pub use server::{
    start_a2a_server, A2aBindTarget, A2aServerConfig, A2aServerHandle, BoxFuture, TaskContext,
    TaskHandler,
};
pub use sse::{format_sse_frame, A2aSseEvent, A2aSseParser, SseLimits};
pub use task::{SequencedTaskEvent, TaskRecord, TaskStore};
pub use transport::A2aEndpoint;

use serde::{Deserialize, Serialize};

/// Profundidad máxima de delegación A2A para prevenir bucles (`RNF-015`).
pub const MAX_A2A_DEPTH: u8 = 4;

/// Ciclo de vida estándar de una tarea A2A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Submitted,
    Working,
    InputRequired,
    AuthRequired,
    Completed,
    Failed,
    Canceled,
}

impl TaskState {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Canceled)
    }

    pub const fn requires_human_alert(self) -> bool {
        matches!(
            self,
            Self::InputRequired | Self::AuthRequired | Self::Failed
        )
    }
}

/// Resumen ligero de una Agent Card para registro y UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCardSummary {
    pub name: String,
    pub description: String,
    pub streaming: bool,
}

/// Verifica que la profundidad de delegación no exceda `MAX_A2A_DEPTH`.
pub const fn validate_delegation_depth(depth: u8) -> Result<(), &'static str> {
    if depth > MAX_A2A_DEPTH {
        return Err("profundidad máxima A2A excedida");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_depth_and_terminal_states() {
        assert!(validate_delegation_depth(0).is_ok());
        assert!(validate_delegation_depth(MAX_A2A_DEPTH).is_ok());
        assert!(validate_delegation_depth(MAX_A2A_DEPTH + 1).is_err());

        assert!(TaskState::Completed.is_terminal());
        assert!(!TaskState::InputRequired.is_terminal());
        assert!(TaskState::InputRequired.requires_human_alert());
    }
}
