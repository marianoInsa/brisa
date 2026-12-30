//! Orquestador multi-agente concurrente vía A2A con roles de fábrica, admisión y anti-bucles (`KB-022`, `ADR-006`, `RNF-015`).

use crate::card::{AgentCard, FactoryRole};
use crate::client::A2aClient;
use crate::error::A2aError;
use crate::jsonrpc::{A2aMessage, SendMessageParams, TaskStatusView};
use crate::security::{validate_card_interfaces, CallChain, CallChainKey, SsrfPolicy};
use crate::{TaskState, MAX_A2A_DEPTH};
use brisa_core::isolation::{AdmissionDecision, AdmissionRequest, PreWriteAdmissionGate};
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub struct OrchestratorConfig {
    pub max_concurrent_tasks: usize,
    pub max_depth: u8,
    pub ssrf_policy: SsrfPolicy,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            max_concurrent_tasks: 4,
            max_depth: MAX_A2A_DEPTH,
            ssrf_policy: SsrfPolicy::strict(),
        }
    }
}

/// Modo adaptativo del rol `Explorer` (`ADR-006` adenda `ADR-010`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerMode {
    ExplainSingle,
    ExplainFanOut { angles: Vec<String> },
    Critique { critic_models: Vec<String> },
}

pub fn select_explorer_mode(
    file_count: usize,
    subsystems: usize,
    critic_models: Vec<String>,
) -> ExplorerMode {
    if !critic_models.is_empty() {
        return ExplorerMode::Critique { critic_models };
    }
    if file_count <= 5 && subsystems <= 1 {
        return ExplorerMode::ExplainSingle;
    }
    let mut angles = vec![
        "arquitectura y flujo de datos".to_string(),
        "invariantes y límites de seguridad".to_string(),
    ];
    if subsystems >= 2 {
        angles.push("acoplamiento entre subsistemas".to_string());
    }
    if file_count >= 15 {
        angles.push("riesgos operativos y gotchas".to_string());
    }
    ExplorerMode::ExplainFanOut { angles }
}

/// Síntesis fija obligatoria para `Explorer` en modo `Explain` (`ADR-006`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplainReport {
    pub overview: String,
    pub key_concepts: String,
    pub how_it_works: String,
    pub where_things_live: String,
    pub gotchas: String,
}

impl ExplainReport {
    pub fn render_markdown(&self) -> String {
        format!(
            "## Overview\n{}\n\n## Key Concepts\n{}\n\n## How It Works\n{}\n\n## Where Things Live\n{}\n\n## Gotchas\n{}\n",
            self.overview,
            self.key_concepts,
            self.how_it_works,
            self.where_things_live,
            self.gotchas
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationRequest {
    pub order_id: String,
    pub target_agent_id: String,
    pub role: FactoryRole,
    pub read_only: bool,
    pub target_paths: Vec<String>,
    pub prompt: String,
    pub context_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscalationNotice {
    pub task_id: String,
    pub context_id: String,
    pub state: TaskState,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DelegationOutcome {
    Dispatched(TaskStatusView),
    Deferred {
        blocked_by: Vec<String>,
        reason: String,
    },
    Escalated(EscalationNotice),
}

/// Orquestador multi-agente concurrente con admisión pre-escritura y límites anti-bucles (`KB-022`).
pub struct MultiAgentOrchestrator {
    config: OrchestratorConfig,
    admission: PreWriteAdmissionGate,
    active_tasks: BTreeSet<String>,
}

impl MultiAgentOrchestrator {
    pub fn new(config: OrchestratorConfig) -> Self {
        let mut cfg = config;
        cfg.max_concurrent_tasks = cfg.max_concurrent_tasks.clamp(1, 16);
        cfg.max_depth = cfg.max_depth.min(MAX_A2A_DEPTH);
        Self {
            config: cfg,
            admission: PreWriteAdmissionGate::default(),
            active_tasks: BTreeSet::new(),
        }
    }

    pub fn active_count(&self) -> usize {
        self.active_tasks.len()
    }

    pub fn release_order(&mut self, order_id: &str) {
        self.active_tasks.remove(order_id);
        self.admission.release(order_id);
    }

    pub async fn delegate(
        &mut self,
        client: &A2aClient,
        card: &AgentCard,
        req: DelegationRequest,
        parent_chain: &CallChain,
        chain_key: &CallChainKey,
    ) -> Result<DelegationOutcome, A2aError> {
        // 1. Bloqueo de rol: Coordinator y roles read-only nunca reciben tareas con escritura en código,
        //    ni tampoco AgentCards marcadas como read_only o con rol sin permiso de escritura.
        if !req.read_only {
            if !req.role.can_write_source() {
                return Err(A2aError::Unauthorized(format!(
                    "rol {:?} no tiene permiso de escritura sobre código fuente",
                    req.role
                )));
            }
            if card.read_only
                || card
                    .brisa_role
                    .map(|r| !r.can_write_source())
                    .unwrap_or(false)
            {
                return Err(A2aError::Unauthorized(
                    "AgentCard destino es read_only o tiene rol sin escritura".into(),
                ));
            }
        }

        // 2. Evitar colisión de order_id activo y respetar límite global de concurrencia.
        if self.active_tasks.contains(&req.order_id) {
            return Err(A2aError::InvalidRequest(format!(
                "order_id '{}' ya está activo en el orquestador",
                req.order_id
            )));
        }
        if self.active_tasks.len() >= self.config.max_concurrent_tasks {
            return Err(A2aError::DepthOrCycle(format!(
                "límite de concurrencia A2A ({}) alcanzado",
                self.config.max_concurrent_tasks
            )));
        }

        // 3. Profundidad y anti-ciclos HMAC en CallChain.
        let next_chain = parent_chain.advance(&req.target_agent_id, chain_key)?;
        if next_chain.depth > self.config.max_depth {
            return Err(A2aError::DepthOrCycle(format!(
                "profundidad {} excede max_depth {}",
                next_chain.depth, self.config.max_depth
            )));
        }

        // 4. Validación anti-SSRF sobre la AgentCard y resolución de endpoint.
        validate_card_interfaces(card, &self.config.ssrf_policy)?;
        let endpoint = client.resolve_card_endpoint(card)?;

        // 5. PreWriteAdmissionGate antes de despachar tareas con escritura.
        match self.admission.try_admit(AdmissionRequest {
            order_id: req.order_id.clone(),
            target_paths: req.target_paths.clone(),
            read_only: req.read_only,
        }) {
            AdmissionDecision::Admitted => {}
            AdmissionDecision::Serialized { blocked_by, reason } => {
                return Ok(DelegationOutcome::Deferred { blocked_by, reason });
            }
        }

        self.active_tasks.insert(req.order_id.clone());

        let send_res = client
            .send_message(
                &endpoint,
                SendMessageParams {
                    task_id: Some(req.order_id.clone()),
                    context_id: req.context_id,
                    message: A2aMessage::user_text(req.prompt),
                    target_role: Some(req.role),
                },
                Some(&next_chain),
            )
            .await;

        let status = match send_res {
            Ok(st) => st,
            Err(e) => {
                self.release_order(&req.order_id);
                return Err(e);
            }
        };

        if status.state.is_terminal() {
            self.release_order(&req.order_id);
        }

        if status.state.requires_human_alert() {
            return Ok(DelegationOutcome::Escalated(EscalationNotice {
                task_id: status.id.clone(),
                context_id: status.context_id.clone(),
                state: status.state,
                reason: status
                    .status_message
                    .unwrap_or_else(|| format!("estado A2A {:?}", status.state)),
            }));
        }

        Ok(DelegationOutcome::Dispatched(status))
    }
}
