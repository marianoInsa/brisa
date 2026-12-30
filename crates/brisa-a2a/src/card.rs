//! Esquema Agent Card A2A v1.0+, roles de fábrica, evidencia compacta y registro local (`KB-020`, `ADR-006`, `ADR-010`).

use crate::error::A2aError;
use crate::AgentCardSummary;
use brisa_core::platform::{atomic_write_private, ensure_private_dir, open_file_nofollow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Presupuesto máximo para `EvidenceArtifact` serializado (`OPT-017`).
pub const MAX_EVIDENCE_ARTIFACT_BYTES: usize = 16 * 1024;

/// Roles declarativos de la Fábrica Autónoma (`ADR-006` adenda `ADR-010`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryRole {
    Coordinator,
    Intake,
    Scout,
    Explorer,
    Implementer,
    TestAuthor,
    Verifier,
    AdversarialReviewer,
    Cleanup,
}

impl FactoryRole {
    /// Indica si el rol tiene permiso de escritura sobre código fuente del proyecto.
    /// `Coordinator`, `Intake`, `Scout`, `Explorer`, `Verifier` y `AdversarialReviewer` nunca escriben código.
    pub const fn can_write_source(self) -> bool {
        matches!(self, Self::Implementer | Self::TestAuthor | Self::Cleanup)
    }

    /// Indica si el rol es estrictamente de solo lectura sobre el workspace.
    pub const fn is_read_only(self) -> bool {
        matches!(
            self,
            Self::Scout | Self::Explorer | Self::Verifier | Self::AdversarialReviewer
        )
    }
}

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

/// Artefacto de evidencia compacto vinculado al `HEAD` exacto (`OPT-017`, `ADR-006`, `ADR-010`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceArtifact {
    pub order_id: String,
    pub head_sha: String,
    pub files_changed: usize,
    pub lines_added: usize,
    pub lines_removed: usize,
    pub risk_zone: String,
    pub e2e_passed: bool,
    pub invariants_passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holdout_passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_survived: Option<u32>,
    pub cross_model_verdict: String,
    #[serde(default)]
    pub trace_paths: Vec<String>,
    pub created_at_unix: u64,
}

impl EvidenceArtifact {
    pub fn validate_budget(&self) -> Result<(), A2aError> {
        if self.head_sha.trim().is_empty() {
            return Err(A2aError::InvalidRequest(
                "EvidenceArtifact requiere head_sha no vacío".into(),
            ));
        }
        let encoded = serde_json::to_vec(self)?;
        if encoded.len() > MAX_EVIDENCE_ARTIFACT_BYTES {
            return Err(A2aError::PayloadTooLarge(format!(
                "EvidenceArtifact excede {} bytes ({})",
                MAX_EVIDENCE_ARTIFACT_BYTES,
                encoded.len()
            )));
        }
        Ok(())
    }

    pub fn matches_head(&self, sha: &str) -> bool {
        !self.head_sha.is_empty() && self.head_sha == sha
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
