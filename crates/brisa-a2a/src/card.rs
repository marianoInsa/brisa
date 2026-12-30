//! Esquema Agent Card A2A v1.0+, roles de fábrica, evidencia compacta y registro local (`KB-020`, `ADR-006`, `ADR-010`).

use crate::error::A2aError;
use crate::AgentCardSummary;
use brisa_core::platform::{atomic_write_private, ensure_private_dir, open_file_nofollow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub use brisa_core::factory::{EvidenceArtifact, FactoryRole, MAX_EVIDENCE_ARTIFACT_BYTES};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupportedInterface {
    pub url: String,
    #[serde(default = "default_binding")]
    pub protocol_binding: String,
}

fn default_binding() -> String {
    "JSONRPC".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    #[serde(default = "default_true")]
    pub streaming: bool,
    #[serde(default)]
    pub push_notifications: bool,
    #[serde(default = "default_true")]
    pub state_transition_history: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for AgentCapabilities {
    fn default() -> Self {
        Self {
            streaming: true,
            push_notifications: false,
            state_transition_history: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSkillDecl {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityScheme {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_format: Option<String>,
}

impl SecurityScheme {
    pub fn bearer() -> Self {
        Self {
            kind: "http".into(),
            scheme: Some("bearer".into()),
            bearer_format: Some("opaque".into()),
        }
    }
}

/// Agent Card compatible con A2A v1.0+ (`/.well-known/agent-card.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCard {
    #[serde(default = "default_protocol_version")]
    pub protocol_version: String,
    pub name: String,
    pub description: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub supported_interfaces: Vec<SupportedInterface>,
    #[serde(default)]
    pub capabilities: AgentCapabilities,
    #[serde(default)]
    pub skills: Vec<AgentSkillDecl>,
    #[serde(default)]
    pub security_schemes: BTreeMap<String, SecurityScheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brisa_role: Option<FactoryRole>,
    #[serde(default)]
    pub read_only: bool,
}

fn default_protocol_version() -> String {
    "1.0".to_string()
}

fn default_version() -> String {
    "0.1.0".to_string()
}

impl AgentCard {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        interfaces: Vec<SupportedInterface>,
        role: Option<FactoryRole>,
    ) -> Self {
        let mut schemes = BTreeMap::new();
        schemes.insert("bearerAuth".into(), SecurityScheme::bearer());
        let read_only = role.map(FactoryRole::is_read_only).unwrap_or(false);
        Self {
            protocol_version: default_protocol_version(),
            name: name.into(),
            description: description.into(),
            version: default_version(),
            supported_interfaces: interfaces,
            capabilities: AgentCapabilities::default(),
            skills: Vec::new(),
            security_schemes: schemes,
            brisa_role: role,
            read_only,
        }
    }

    pub fn summary(&self) -> AgentCardSummary {
        AgentCardSummary {
            name: self.name.clone(),
            description: self.description.clone(),
            streaming: self.capabilities.streaming,
        }
    }

    pub fn validate(&self) -> Result<(), A2aError> {
        if self.name.trim().is_empty() {
            return Err(A2aError::InvalidRequest("AgentCard sin nombre".into()));
        }
        if !self.protocol_version.starts_with("1.") {
            return Err(A2aError::InvalidRequest(format!(
                "protocol_version no soportada: {}",
                self.protocol_version
            )));
        }
        if self.supported_interfaces.is_empty() {
            return Err(A2aError::InvalidRequest(
                "AgentCard sin supported_interfaces".into(),
            ));
        }
        if let Some(role) = self.brisa_role {
            if !role.can_write_source() && !self.read_only && role.is_read_only() {
                return Err(A2aError::InvalidRequest(
                    "rol de solo lectura debe declarar read_only = true".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Registro local de Agent Cards en `<brisa_data_dir>/a2a/agents.json` (`DP-006`).
#[derive(Debug, Clone)]
pub struct AgentRegistry {
    path: PathBuf,
}

impl AgentRegistry {
    pub fn new(brisa_data_dir: &Path) -> Result<Self, A2aError> {
        let dir = brisa_data_dir.join("a2a");
        ensure_private_dir(&dir)?;
        Ok(Self {
            path: dir.join("agents.json"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn list(&self) -> Result<Vec<AgentCard>, A2aError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let mut f = open_file_nofollow(&self.path)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        if buf.is_empty() {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_slice(&buf)?)
    }

    pub fn upsert(&self, card: AgentCard) -> Result<(), A2aError> {
        card.validate()?;
        let mut cards = self.list()?;
        if let Some(slot) = cards.iter_mut().find(|c| c.name == card.name) {
            *slot = card;
        } else {
            cards.push(card);
        }
        let bytes = serde_json::to_vec_pretty(&cards)?;
        atomic_write_private(&self.path, &bytes)?;
        Ok(())
    }
}
