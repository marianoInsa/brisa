//! Protocolo A2A v1.0+, Agent Cards y coordinación multi-agente (`ADR-006`, `ADR-007`).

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
