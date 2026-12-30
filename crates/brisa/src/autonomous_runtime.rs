//! Runtime del Panel Autónomo: servidor A2A embebido perezoso, fábrica de 5 etapas, Pre-Flight y servidor headless (`KB-024`, `CA-008`, `CA-014`).

use brisa_a2a::{
    start_a2a_server, A2aArtifact, A2aAuthToken, A2aBindTarget, A2aClient, A2aEndpoint, A2aError,
    A2aMessage, A2aPart, A2aServerConfig, A2aServerHandle, AgentCard, BoxFuture, CallChain,
    CallChainKey, FactoryRole, SendMessageParams, SsrfPolicy, SupportedInterface, TaskContext,
    TaskHandler, TaskState,
};
use brisa_core::factory::{
    route_playbook, stage_and_promote_orders, AutoLandMode, BacklogItem, EvidenceArtifact,
    FactoryCircuitBreaker, FactoryOrder, FactoryStage, MiseSnapshot, PlannedOrder, PreFlightGate,
    PreFlightInput, ProtectedZonesPolicy, ScheduledSkillDecl,
};
use brisa_core::isolation::PreWriteAdmissionGate;
use brisa_core::platform::{canonical_repo_hash, data_dir, ensure_private_dir};
use brisa_tui::{AlertSeverity, CoreEvent, EvidenceCardView, FactoryAlert, FlowRow, ProgressView};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

static DISPATCH_SEQ: AtomicU64 = AtomicU64::new(1);

struct EmbeddedFactoryHandler;

impl TaskHandler for EmbeddedFactoryHandler {
    fn handle<'a>(
        &'a self,
        ctx: TaskContext,
        params: SendMessageParams,
    ) -> BoxFuture<'a, Result<(), A2aError>> {
        Box::pin(async move {
            let input_text = params
                .message
                .parts
                .iter()
                .find_map(|p| match p {
                    A2aPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();

            let was_input_required = ctx
                .store
                .get(&ctx.task_id)
                .await
                .map(|r| r.state == TaskState::InputRequired)
                .unwrap_or(false);

            ctx.set_state(TaskState::Working, Some("procesando orden A2A".into()))
                .await?;

            if !was_input_required
                && (input_text.contains("needs_human:")
                    || input_text.contains("[confirm]")
                    || input_text.contains("input_required"))
            {
                ctx.set_state(
                    TaskState::InputRequired,
                    Some(format!("intervención humana requerida: {input_text}")),
                )
                .await?;
                return Ok(());
            }

            ctx.add_artifact(A2aArtifact {
                artifact_id: format!("art-{}", ctx.task_id),
                name: Some("resumen_orden".into()),
                parts: vec![A2aPart::Text {
                    text: format!("completado: {input_text}"),
                }],
            })
            .await?;
            ctx.set_state(TaskState::Completed, Some("orden completada".into()))
                .await?;
            Ok(())
        })
    }
}

#[derive(Debug, Clone)]
pub struct AutonomousFlowRecord {
    pub order: FactoryOrder,
    pub task_id: String,
    pub context_id: String,
    pub worker: String,
    pub task_state: TaskState,
    pub progress_pct: u8,
    pub evidence_view: Option<EvidenceCardView>,
    pub preflight_verify_configured: bool,
    pub preflight_proof_bar_green: bool,
    pub preflight_ratchet_active: bool,
}

/// Runtime autónomo en proceso con arranque perezoso del servidor A2A (`OPT-002`, `OPT-003`).
pub struct AutonomousRuntime {
    pub workspace_root: PathBuf,
    pub brisa_data_dir: PathBuf,
    pub factory_dir: PathBuf,
    pub admission: PreWriteAdmissionGate,
    pub zones: ProtectedZonesPolicy,
    pub circuit_breaker: FactoryCircuitBreaker,
    pub flows: BTreeMap<String, AutonomousFlowRecord>,
    pub max_quota_pct: u8,
    pub has_429: bool,
    pub ratchet_rules_active: bool,
    server: Option<A2aServerHandle>,
    client: Option<A2aClient>,
    endpoint: Option<A2aEndpoint>,
    call_chain_key: Option<CallChainKey>,
}

impl AutonomousRuntime {
    pub fn new(workspace_root: PathBuf, brisa_data_dir: PathBuf) -> Result<Self, String> {
        let repo_hash = canonical_repo_hash(&workspace_root).map_err(|e| e.to_string())?;
        let factory_dir = brisa_data_dir
            .join("projects")
            .join(repo_hash)
            .join("factory");
        Ok(Self {
            workspace_root,
            brisa_data_dir,
            factory_dir,
            admission: PreWriteAdmissionGate::default(),
            zones: ProtectedZonesPolicy::default(),
            circuit_breaker: FactoryCircuitBreaker::default(),
            flows: BTreeMap::new(),
            max_quota_pct: 0,
            has_429: false,
            ratchet_rules_active: false,
            server: None,
            client: None,
            endpoint: None,
            call_chain_key: None,
        })
    }

    pub fn is_server_running(&self) -> bool {
        self.server.is_some()
    }

    pub fn update_quota_telemetry(&mut self, max_quota_pct: u8, has_429: bool) {
        self.max_quota_pct = max_quota_pct;
        self.has_429 = has_429;
    }

    pub fn set_ratchet_rules_active(&mut self, active: bool) {
        self.ratchet_rules_active = active;
    }

    /// Arranque perezoso del servidor A2A local (IPC privado por defecto; cero impacto en Modo Copiloto).
    pub async fn ensure_server_started(&mut self) -> Result<String, String> {
        if let Some(ref srv) = self.server {
            return Ok(srv.endpoint_url.clone());
        }

        let token =
            A2aAuthToken::load_or_create(&self.brisa_data_dir).map_err(|e| e.to_string())?;
        let cc_key =
            CallChainKey::load_or_create(&self.brisa_data_dir).map_err(|e| e.to_string())?;
        let seq = DISPATCH_SEQ.fetch_add(1, Ordering::Relaxed);

        #[cfg(unix)]
        let bind = A2aBindTarget::UnixSocket(
            self.brisa_data_dir
                .join("a2a")
                .join(format!("brisa-{}-{seq}.sock", std::process::id())),
        );
        #[cfg(windows)]
        let bind = A2aBindTarget::NamedPipe(format!("brisa-a2a-{}-{seq}", std::process::id()));

        let card = AgentCard::new(
            "brisa-factory-local",
            "Coordinador y workers embebidos de Brisa",
            vec![SupportedInterface {
                url: "https://localhost.invalid/a2a".into(),
                protocol_binding: "JSONRPC".into(),
            }],
            Some(FactoryRole::Coordinator),
        );

        let srv = start_a2a_server(
            A2aServerConfig {
                card,
                auth_token: token.clone(),
                call_chain_key: cc_key.clone(),
                bind,
            },
            Arc::new(EmbeddedFactoryHandler),
        )
        .await
        .map_err(|e| e.to_string())?;

        let endpoint_url = srv.endpoint_url.clone();
        let endpoint = A2aEndpoint::from_interface_url(&endpoint_url, &SsrfPolicy::local_ipc())
            .map_err(|e| e.to_string())?;
        let client = A2aClient::new(token, SsrfPolicy::local_ipc());

        self.server = Some(srv);
        self.client = Some(client);
        self.endpoint = Some(endpoint);
        self.call_chain_key = Some(cc_key);
        Ok(endpoint_url)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn dispatch_plan(
        &mut self,
        title: &str,
        spec_hash: Option<&str>,
        target_paths: Vec<String>,
        prompt: &str,
        progress: &ProgressView,
        core_tx: &mpsc::Sender<CoreEvent>,
    ) -> Result<String, String> {
        self.ensure_server_started().await?;
        let seq = DISPATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let order_id = format!("ORD-{seq}");
        let branch_name = format!("auto/ord-{seq}");
        let playbook = route_playbook(title, &[], false);
        let head_sha = spec_hash.unwrap_or("workspace-head").to_string();

        let mise = MiseSnapshot {
            generated_at_unix: now_unix(),
            backlog_items: vec![BacklogItem {
                id: order_id.clone(),
                title: title.to_string(),
                done: false,
                labels: Vec::new(),
            }],
            active_workers: vec!["worker-local".into()],
            active_worktrees: Vec::new(),
            provider_quotas: Vec::new(),
            recent_failures: self.circuit_breaker.consecutive_failures,
            registered_skills: vec![ScheduledSkillDecl {
                id: "default-flow".into(),
                schedule: Some("backlog_ready".into()),
            }],
        };
        let planned = PlannedOrder {
            order_id: order_id.clone(),
            title: title.to_string(),
            skill_id: "default-flow".into(),
            branch_name: branch_name.clone(),
            playbook,
            assigned_role: FactoryRole::Implementer,
            target_paths: target_paths.clone(),
            serialized_after: Vec::new(),
        };
        stage_and_promote_orders(&self.factory_dir, &mise, &[planned], &mut self.admission)?;

        let client = self.client.as_ref().ok_or("A2aClient no inicializado")?;
        let endpoint = self
            .endpoint
            .as_ref()
            .ok_or("A2aEndpoint no inicializado")?;
        let cc_key = self
            .call_chain_key
            .as_ref()
            .ok_or("CallChainKey no inicializada")?;
        let chain = CallChain::new_root("copilot", cc_key).map_err(|e| e.to_string())?;

        let status = client
            .send_message(
                endpoint,
                SendMessageParams {
                    task_id: Some(format!("task-{seq}")),
                    context_id: Some(format!("ctx-{seq}")),
                    message: A2aMessage::user_text(prompt),
                    target_role: Some(FactoryRole::Implementer),
                },
                Some(&chain),
            )
            .await
            .map_err(|e| e.to_string())?;

        let mut order = FactoryOrder::new(
            order_id.clone(),
            title.to_string(),
            branch_name,
            playbook,
            head_sha,
            target_paths,
        );
        order.start_dev(order.current_head_sha.clone())?;

        let alert_tag = if status.state.requires_human_alert() {
            Some(format!("{:?}", status.state).to_ascii_lowercase())
        } else {
            None
        };

        let record = AutonomousFlowRecord {
            order,
            task_id: status.id.clone(),
            context_id: status.context_id.clone(),
            worker: "worker-local".into(),
            task_state: status.state,
            progress_pct: progress.progress_pct,
            evidence_view: None,
            preflight_verify_configured: false,
            preflight_proof_bar_green: false,
            preflight_ratchet_active: self.ratchet_rules_active,
        };
        self.flows.insert(order_id.clone(), record);

        let _ = core_tx
            .send(CoreEvent::FlowUpdate(FlowRow {
                id: order_id.clone(),
                worker: "worker-local".into(),
                stage: "Dev".into(),
                progress_pct: progress.progress_pct,
                ctx_pct: 0,
                alert: alert_tag,
            }))
            .await;
        let _ = core_tx
            .send(CoreEvent::StepsUpdated {
                flow_id: Some(order_id.clone()),
                progress: progress.clone(),
            })
            .await;
        let _ = core_tx
            .send(CoreEvent::AgentActivity(brisa_tui::ActivityItem {
                worker: "worker-local".into(),
                kind: "a2a_dispatch".into(),
                summary: format!("{order_id} -> task={} ({:?})", status.id, status.state),
            }))
            .await;

        if status.state.requires_human_alert() {
            let _ = core_tx
                .send(CoreEvent::AlertRaised(FactoryAlert {
                    flow_id: order_id.clone(),
                    task_id: Some(status.id.clone()),
                    kind: "input_required".into(),
                    severity: AlertSeverity::Critical,
                    message: status
                        .status_message
                        .unwrap_or_else(|| "Se requiere respuesta humana".into()),
                }))
                .await;
        }

        self.emit_stage_counts(core_tx).await;
        Ok(order_id)
    }

    pub async fn resume_flow_from_copilot(
        &mut self,
        flow_id: &str,
        human_reply: &str,
        core_tx: &mpsc::Sender<CoreEvent>,
    ) -> Result<TaskState, String> {
        self.ensure_server_started().await?;
        let (task_id, context_id) = {
            let flow = self
                .flows
                .get(flow_id)
                .ok_or_else(|| format!("flujo '{flow_id}' no encontrado"))?;
            (flow.task_id.clone(), flow.context_id.clone())
        };

        let client = self.client.as_ref().ok_or("A2aClient no inicializado")?;
        let endpoint = self
            .endpoint
            .as_ref()
            .ok_or("A2aEndpoint no inicializado")?;
        let cc_key = self
            .call_chain_key
            .as_ref()
            .ok_or("CallChainKey no inicializada")?;
        let chain = CallChain::new_root("copilot-resume", cc_key).map_err(|e| e.to_string())?;

        let status = client
            .send_message(
                endpoint,
                SendMessageParams {
                    task_id: Some(task_id.clone()),
                    context_id: Some(context_id),
                    message: A2aMessage::user_text(human_reply),
                    target_role: Some(FactoryRole::Implementer),
                },
                Some(&chain),
            )
            .await
            .map_err(|e| e.to_string())?;

        let (worker, progress_pct, stage_label) = {
            let flow = self
                .flows
                .get_mut(flow_id)
                .ok_or_else(|| format!("flujo '{flow_id}' no encontrado"))?;
            flow.task_state = status.state;
            if status.state == TaskState::Completed && flow.progress_pct < 100 {
                flow.progress_pct = 100;
            }
            (
                flow.worker.clone(),
                flow.progress_pct,
                short_stage_label(flow.order.stage).to_string(),
            )
        };

        if !status.state.requires_human_alert() {
            let _ = core_tx
                .send(CoreEvent::AlertCleared {
                    flow_id: flow_id.to_string(),
                })
                .await;
        }
        let _ = core_tx
            .send(CoreEvent::FlowUpdate(FlowRow {
                id: flow_id.to_string(),
                worker: worker.clone(),
                stage: stage_label,
                progress_pct,
                ctx_pct: 0,
                alert: if status.state.requires_human_alert() {
                    Some("input_required".into())
                } else {
                    None
                },
            }))
            .await;
        let _ = core_tx
            .send(CoreEvent::AgentActivity(brisa_tui::ActivityItem {
                worker,
                kind: "a2a_resume".into(),
                summary: format!("{flow_id} reanudado -> {:?}", status.state),
            }))
            .await;
        let _ = core_tx
            .send(CoreEvent::StatusNotice {
                message: format!(
                    "Respuesta enviada a {flow_id} ({task_id}) -> {:?}",
                    status.state
                ),
            })
            .await;
        Ok(status.state)
    }

    pub async fn attach_verified_evidence(
        &mut self,
        flow_id: &str,
        touched_paths: Vec<String>,
        ev: EvidenceArtifact,
        core_tx: &mpsc::Sender<CoreEvent>,
    ) -> Result<(), String> {
        let (worker, progress_pct, card_view) = {
            let flow = self
                .flows
                .get_mut(flow_id)
                .ok_or_else(|| format!("flujo '{flow_id}' no encontrado"))?;
            flow.order
                .submit_for_verification(ev.head_sha.clone(), touched_paths)?;
            flow.order.attach_evidence(ev.clone())?;
            flow.order.advance_to_decision(&self.zones)?;
            flow.preflight_verify_configured = true;
            flow.preflight_proof_bar_green = ev.is_verification_green();

            let card = EvidenceCardView {
                order_id: ev.order_id.clone(),
                head_sha_short: ev.head_sha.chars().take(8).collect(),
                files_changed: ev.files_changed,
                lines_added: ev.lines_added,
                lines_removed: ev.lines_removed,
                risk_zone: ev.risk_zone.clone(),
                e2e_passed: ev.e2e_passed,
                invariants_passed: ev.invariants_passed,
                holdout_passed: ev.holdout_passed,
                mutation_survived: ev.mutation_survived,
                cross_model_verdict: ev.cross_model_verdict.clone(),
                trace_paths: ev.trace_paths.clone(),
                protected_zones: flow.order.protected_zone_hits.clone(),
            };
            flow.evidence_view = Some(card.clone());
            (flow.worker.clone(), flow.progress_pct, card)
        };

        let _ = core_tx
            .send(CoreEvent::EvidenceCardUpdated {
                flow_id: flow_id.to_string(),
                card: card_view,
            })
            .await;
        let _ = core_tx
            .send(CoreEvent::FlowUpdate(FlowRow {
                id: flow_id.to_string(),
                worker,
                stage: "Decision".into(),
                progress_pct,
                ctx_pct: 0,
                alert: None,
            }))
            .await;
        self.emit_stage_counts(core_tx).await;
        Ok(())
    }

    pub async fn decide_flow(
        &mut self,
        flow_id: &str,
        approve: bool,
        core_tx: &mpsc::Sender<CoreEvent>,
    ) -> Result<(), String> {
        let Some(flow) = self.flows.get_mut(flow_id) else {
            let msg = format!("flujo '{flow_id}' no encontrado");
            let _ = core_tx
                .send(CoreEvent::StatusNotice {
                    message: msg.clone(),
                })
                .await;
            return Err(msg);
        };

        if approve {
            let auto_land_ok = self.circuit_breaker.mode == AutoLandMode::AutoLand;
            if let Err(err) = flow.order.merge(true, auto_land_ok, &self.zones) {
                let _ = core_tx
                    .send(CoreEvent::StatusNotice {
                        message: format!("Merge bloqueado en {flow_id}: {err}"),
                    })
                    .await;
                return Err(err);
            }
            self.admission.release(flow_id);
            let worker = flow.worker.clone();
            let _ = core_tx
                .send(CoreEvent::AlertCleared {
                    flow_id: flow_id.to_string(),
                })
                .await;
            let _ = core_tx
                .send(CoreEvent::FlowUpdate(FlowRow {
                    id: flow_id.to_string(),
                    worker,
                    stage: "Merged".into(),
                    progress_pct: 100,
                    ctx_pct: 0,
                    alert: None,
                }))
                .await;
            let _ = core_tx
                .send(CoreEvent::StatusNotice {
                    message: format!("Orden {flow_id} integrada (Merged) tras verificación."),
                })
                .await;
        } else {
            let next_sha = format!("{}-rework", flow.order.current_head_sha);
            flow.order.on_patch_mutated(next_sha);
            flow.evidence_view = None;
            flow.preflight_verify_configured = false;
            flow.preflight_proof_bar_green = false;
            let worker = flow.worker.clone();
            let pct = flow.progress_pct;
            let _ = core_tx
                .send(CoreEvent::FlowUpdate(FlowRow {
                    id: flow_id.to_string(),
                    worker,
                    stage: "Dev".into(),
                    progress_pct: pct,
                    ctx_pct: 0,
                    alert: Some("rechazado".into()),
                }))
                .await;
            let _ = core_tx
                .send(CoreEvent::StatusNotice {
                    message: format!("Orden {flow_id} devuelta a Dev (evidencia invalidada)."),
                })
                .await;
        }

        self.emit_stage_counts(core_tx).await;
        Ok(())
    }

    pub async fn toggle_auto_land(&mut self, core_tx: &mpsc::Sender<CoreEvent>) {
        if self.circuit_breaker.mode == AutoLandMode::AutoLand {
            self.circuit_breaker.mode = AutoLandMode::Supervised;
            let _ = core_tx
                .send(CoreEvent::AutoLandStatusChanged {
                    enabled: false,
                    reason: Some("Modo cambiado a SUPERVISED.".into()),
                })
                .await;
            return;
        }

        let has_flows = !self.flows.is_empty();
        let all_verify_ok = has_flows
            && self.flows.values().all(|f| {
                f.preflight_verify_configured
                    && f.preflight_proof_bar_green
                    && f.order
                        .evidence
                        .as_ref()
                        .map(|e| e.matches_head(&f.order.current_head_sha))
                        .unwrap_or(false)
            });
        let touches_protected = self
            .flows
            .values()
            .any(|f| !f.order.protected_zone_hits.is_empty());

        let verdict = PreFlightGate::evaluate(&PreFlightInput {
            verify_skill_configured: has_flows
                && self.flows.values().all(|f| f.preflight_verify_configured),
            proof_bar_green: all_verify_ok,
            head_evidence_valid: all_verify_ok,
            protected_zones_active: true,
            touches_protected_zone: touches_protected,
            ratchet_rules_active: self.ratchet_rules_active
                && has_flows
                && self.flows.values().all(|f| f.preflight_ratchet_active),
            diff_lines: self
                .flows
                .values()
                .filter_map(|f| f.order.evidence.as_ref())
                .map(|e| e.lines_added + e.lines_removed)
                .sum(),
            max_diff_lines: 1000,
            max_quota_pct: self.max_quota_pct,
            has_429: self.has_429,
            circuit_breaker_open: self.circuit_breaker.open,
        });

        if verdict.allowed {
            self.circuit_breaker.mode = AutoLandMode::AutoLand;
            let _ = core_tx
                .send(CoreEvent::AutoLandStatusChanged {
                    enabled: true,
                    reason: Some("Compuerta Pre-Flight aprobada: AUTO-LAND activo.".into()),
                })
                .await;
        } else {
            self.circuit_breaker.mode = AutoLandMode::Supervised;
            let _ = core_tx
                .send(CoreEvent::AutoLandStatusChanged {
                    enabled: false,
                    reason: Some(format!(
                        "Pre-Flight bloqueó auto-land: {}",
                        verdict.blocking_reasons.join(" | ")
                    )),
                })
                .await;
        }
    }

    pub async fn emit_stage_counts(&self, core_tx: &mpsc::Sender<CoreEvent>) {
        let mut counts = [0usize; 5];
        for f in self.flows.values() {
            counts[f.order.stage.index()] += 1;
        }
        let _ = core_tx.send(CoreEvent::StageCountsUpdated(counts)).await;
    }

    pub async fn shutdown(&mut self) {
        if let Some(srv) = self.server.take() {
            srv.shutdown().await;
        }
    }
}

const fn short_stage_label(stage: FactoryStage) -> &'static str {
    match stage {
        FactoryStage::ToPlan => "Plan",
        FactoryStage::InDev => "Dev",
        FactoryStage::InVerification => "Verify",
        FactoryStage::AwaitingDecision => "Decision",
        FactoryStage::Merged => "Merged",
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Servidor A2A headless (`brisa a2a serve [--listen 127.0.0.1:<puerto> | --socket <ruta>]`).
pub fn run_headless_a2a_server(listen: Option<SocketAddr>, socket: Option<PathBuf>) -> ExitCode {
    if let Some(addr) = listen {
        if !addr.ip().is_loopback() {
            eprintln!("error: --listen solo permite direcciones loopback (RNF-015)");
            return ExitCode::from(2);
        }
    }

    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        eprintln!("error: no se pudo inicializar runtime async");
        return ExitCode::FAILURE;
    };

    rt.block_on(async move {
        let Ok(brisa_data) = data_dir() else {
            eprintln!("error: no se pudo resolver brisa_data_dir");
            return ExitCode::FAILURE;
        };
        if let Err(e) = ensure_private_dir(&brisa_data) {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
        let Ok(token) = A2aAuthToken::load_or_create(&brisa_data) else {
            eprintln!("error: no se pudo inicializar token A2A");
            return ExitCode::FAILURE;
        };
        let Ok(cc_key) = CallChainKey::load_or_create(&brisa_data) else {
            eprintln!("error: no se pudo inicializar clave call_chain");
            return ExitCode::FAILURE;
        };

        let bind = if let Some(addr) = listen {
            A2aBindTarget::LoopbackTcp(addr)
        } else {
            #[cfg(unix)]
            {
                let sock = socket.unwrap_or_else(|| {
                    brisa_data
                        .join("a2a")
                        .join(format!("brisa-serve-{}.sock", std::process::id()))
                });
                if let Some(parent) = sock.parent() {
                    if let Err(e) = ensure_private_dir(parent) {
                        eprintln!("error en directorio de socket: {e}");
                        return ExitCode::FAILURE;
                    }
                }
                A2aBindTarget::UnixSocket(sock)
            }
            #[cfg(windows)]
            {
                let _ = socket;
                A2aBindTarget::NamedPipe(format!("brisa-serve-{}", std::process::id()))
            }
        };

        let card = AgentCard::new(
            "brisa-a2a-headless",
            "Servidor A2A local de Brisa",
            vec![SupportedInterface {
                url: "https://localhost.invalid/a2a".into(),
                protocol_binding: "JSONRPC".into(),
            }],
            Some(FactoryRole::Coordinator),
        );

        match start_a2a_server(
            A2aServerConfig {
                card,
                auth_token: token,
                call_chain_key: cc_key,
                bind,
            },
            Arc::new(EmbeddedFactoryHandler),
        )
        .await
        {
            Ok(srv) => {
                // Nunca imprimir tokens ni API keys (RNF-008).
                println!("brisa a2a serve listo en {}", srv.endpoint_url);
                let _ = tokio::signal::ctrl_c().await;
                srv.shutdown().await;
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error iniciando servidor A2A: {e}");
                ExitCode::FAILURE
            }
        }
    })
}
